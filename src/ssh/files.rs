//! Read-only browsing on a second channel of the authenticated SSH connection.
use std::time::Duration;

use async_channel::{Receiver, Sender};
use russh::{ChannelMsg, client};
use russh_sftp::{
    client::{RawSftpSession, error::Error},
    protocol::{StatusCode, VERSION},
};
use tokio::time::timeout;

use super::HostCheck;

const MAX_LISTING_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug)]
pub(crate) struct RemoteListing {
    pub path: String,
    pub entries: Vec<RemoteEntry>,
    pub skipped: usize,
}

#[derive(Debug)]
pub(crate) struct RemoteEntry {
    pub name: String,
    pub directory: bool,
    pub symlink: bool,
    pub size: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FileError {
    ChannelDenied,
    Unsupported,
    PermissionDenied,
    NotFound,
    NotDirectory,
    TooLarge,
    Disconnected,
    Timeout,
    Other,
}

impl From<Error> for FileError {
    fn from(error: Error) -> Self {
        match error {
            Error::Status(status) => match status.status_code {
                StatusCode::PermissionDenied => Self::PermissionDenied,
                StatusCode::NoSuchFile => Self::NotFound,
                StatusCode::OpUnsupported => Self::Unsupported,
                StatusCode::NoConnection | StatusCode::ConnectionLost => Self::Disconnected,
                _ => Self::Other,
            },
            Error::Timeout => Self::Timeout,
            Error::IO(_) | Error::UnexpectedBehavior(_) => Self::Disconnected,
            _ => Self::Other,
        }
    }
}

pub(super) enum Request {
    List {
        path: String,
        reply: Sender<Result<RemoteListing, FileError>>,
    },
    Close,
}

// This future lives inside the shell's I/O loop. Only dropping RemoteShell
// closes the queue. Neither failed requests nor closing the panel end it.
pub(super) async fn serve(connection: &client::Handle<HostCheck>, requests: &Receiver<Request>) {
    let mut cached = None;
    while let Ok(request) = requests.recv().await {
        let Request::List { path, reply } = request else {
            cached = None;
            continue;
        };
        if reply.is_closed() {
            continue;
        }
        // Finish the SSH channel-open handshake even if the panel closes:
        // we need its channel id to release a late acceptance.
        let client = match cached.take() {
            Some(client) => client,
            None => match open(connection, &reply).await {
                Ok(client) => client,
                Err(err) => {
                    let _ = reply.try_send(Err(err));
                    continue;
                }
            },
        };
        // The UI drops the reply receiver when navigating away. Dropping
        // RawSftpSession requests shutdown of its stream, including any
        // open directory handle. Keep only healthy sessions for reuse.
        let result = tokio::select! {
            biased;
            _ = reply.closed() => continue,
            result = timeout(Duration::from_secs(30), list(&client, path)) => {
                result.unwrap_or(Err(FileError::Timeout))
            }
        };
        if matches!(
            result,
            Ok(_)
                | Err(FileError::PermissionDenied | FileError::NotFound | FileError::NotDirectory)
        ) {
            cached = Some(client);
        }
        let _ = reply.try_send(result);
    }
}

async fn open(
    connection: &client::Handle<HostCheck>,
    reply: &Sender<Result<RemoteListing, FileError>>,
) -> Result<RawSftpSession, FileError> {
    let limit = Duration::from_secs(10);
    let mut channel = timeout(limit, connection.channel_open_session())
        .await
        .map_err(|_| FileError::Timeout)?
        .map_err(|err| match err {
            russh::Error::ChannelOpenFailure(_) => FileError::ChannelDenied,
            _ => FileError::Disconnected,
        })?;
    let subsystem = async {
        channel
            .request_subsystem(true, "sftp")
            .await
            .map_err(|_| FileError::Disconnected)?;
        while let Some(message) = channel.wait().await {
            match message {
                ChannelMsg::Success => return Ok(()),
                ChannelMsg::Failure => return Err(FileError::Unsupported),
                ChannelMsg::Eof | ChannelMsg::Close => break,
                _ => {}
            }
        }
        Err(FileError::Disconnected)
    };
    let confirmed = tokio::select! {
        _ = reply.closed() => Err(FileError::Disconnected),
        result = timeout(limit, subsystem) => result.unwrap_or(Err(FileError::Timeout)),
    };
    // ChannelStream sends CHANNEL_CLOSE on drop, including on rejection.
    let stream = channel.into_stream();
    confirmed?;
    let client = RawSftpSession::new(stream);
    let version = tokio::select! {
        _ = reply.closed() => return Err(FileError::Disconnected),
        result = client.init() => result?,
    };
    if version.version != VERSION {
        return Err(FileError::Unsupported);
    }
    Ok(client)
}

fn unsafe_char(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

async fn list(client: &RawSftpSession, path: String) -> Result<RemoteListing, FileError> {
    if path.is_empty() || path.contains(unsafe_char) {
        return Err(FileError::Other);
    }
    let path = client
        .realpath(path)
        .await?
        .files
        .into_iter()
        .next()
        .and_then(|file| file.filename.into_string().ok())
        .filter(|path| path.starts_with('/') && !path.contains(unsafe_char))
        .ok_or(FileError::Other)?;
    let handle = match client.opendir(&path).await {
        Ok(dir) => dir.handle,
        Err(Error::Status(status))
            if matches!(
                status.status_code,
                StatusCode::Failure | StatusCode::NoSuchFile
            ) =>
        {
            // SFTP v3 has no "not a directory" status. Only probe after failure.
            if client.stat(&path).await.is_ok_and(|s| s.attrs.is_regular()) {
                return Err(FileError::NotDirectory);
            }
            return Err(Error::Status(status).into());
        }
        Err(error) => return Err(error.into()),
    };
    let mut entries = Vec::new();
    let mut remaining = MAX_LISTING_BYTES;
    let mut skipped = 0;
    loop {
        let page = match client.readdir(handle.clone()).await {
            Ok(page) if !page.files.is_empty() => page,
            Ok(_) => break,
            Err(Error::Status(status)) if status.status_code == StatusCode::Eof => break,
            Err(error) => {
                let _ = client.close(handle).await;
                return Err(error.into());
            }
        };
        for file in page.files {
            if file.filename == "." || file.filename == ".." {
                continue;
            }
            // Never navigate to a lossy substitute or a server-provided path.
            let Ok(name) = file.filename.into_string() else {
                skipped += 1;
                continue;
            };
            if name.is_empty() || name.contains('/') || name.contains(unsafe_char) {
                skipped += 1;
                continue;
            }
            // A hostile peer can keep returning pages until the deadline.
            // Fail the listing instead of presenting a partial directory.
            let bytes = size_of::<RemoteEntry>() + name.capacity();
            if bytes > remaining {
                let _ = client.close(handle).await;
                return Err(FileError::TooLarge);
            }
            remaining -= bytes;
            entries.push(RemoteEntry {
                name,
                directory: file.attrs.is_dir(),
                symlink: file.attrs.is_symlink(),
                size: file.attrs.size,
            });
        }
        tokio::task::yield_now().await;
    }
    client.close(handle).await?;
    // A large sort must not monopolize the task pumping shell I/O.
    tokio::task::spawn_blocking(move || {
        entries.sort_unstable_by(|a, b| {
            b.directory
                .cmp(&a.directory)
                .then_with(|| a.name.cmp(&b.name))
        });
        RemoteListing {
            path,
            entries,
            skipped,
        }
    })
    .await
    .map_err(|_| FileError::Other)
}
