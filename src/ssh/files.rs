//! Directory browsing and transfers on a second channel of the authenticated SSH connection.
use std::{sync::Arc, time::Duration};

use async_channel::{Receiver, Sender};
use russh::{ChannelMsg, client};
use russh_sftp::{
    client::{RawSftpSession, error::Error},
    protocol::{StatusCode, VERSION},
};
use tokio::{task::JoinSet, time::timeout};

use super::{Batch, HostCheck, TransferError, TransferEvent, transfer};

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
    pub regular: bool,
    pub symlink: bool,
    pub size: Option<u64>,
    pub modified: Option<u32>,
    pub permissions: Option<u32>,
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

pub(super) struct Transfer {
    pub batch: Batch,
    pub events: Sender<TransferEvent>,
    pub cancelled: Receiver<()>,
}

struct Session {
    client: RawSftpSession,
    posix_rename: bool,
}

// The shell owns the lifetime of this loop and of the active batch. SFTP
// request IDs let a directory refresh share its channel with a file copy.
pub(super) async fn serve(
    connection: &client::Handle<HostCheck>,
    requests: &Receiver<Request>,
    transfers: &Receiver<Transfer>,
) {
    let mut cached: Option<Arc<Session>> = None;
    let mut active = JoinSet::new();
    let mut closing = false;
    loop {
        let request = tokio::select! {
            // Discard an abandoned scan's channel before another listing
            // gets a chance to reuse it.
            biased;
            result = active.join_next(), if !active.is_empty() => {
                if closing || !matches!(result, Some(Ok(true))) { cached = None; }
                continue;
            }
            received = transfers.recv(), if active.is_empty() => {
                let Ok(transfer) = received else { return };
                let Transfer {batch, events, cancelled} = transfer;
                if events.is_closed() { continue; }
                if cached.is_none() {
                    match open(connection, &events).await {
                        Ok(client) => cached = Some(Arc::new(client)),
                        Err(error) => {
                            let reason = match error {
                                _ if batch.verify.is_some() => TransferError::Uncertain,
                                FileError::Timeout => TransferError::Timeout,
                                FileError::PermissionDenied => TransferError::PermissionDenied,
                                _ => TransferError::Disconnected,
                            };
                            for index in 0..batch.names.len() {
                                if events.send(TransferEvent::Finished { index, result: Err(reason) })
                                    .await.is_err() { break; }
                            }
                            continue;
                        }
                    }
                }
                let session = cached.as_ref().unwrap().clone();
                active.spawn(async move {
                    transfer::run(&session.client, session.posix_rename, batch, &events, &cancelled).await
                });
                continue;
            }
            received = requests.recv() => {
                let Ok(request) = received else { return };
                request
            }
        };
        let Request::List { path, reply } = request else {
            closing = true;
            // A narrow overlay closes immediately after queuing its batch.
            // Close and Transfer can be observed in either order.
            if active.is_empty() && transfers.is_empty() {
                cached = None;
            }
            continue;
        };
        if reply.is_closed() {
            continue;
        }
        closing = false;
        let session = match cached.take() {
            Some(client) => client,
            None => match open(connection, &reply).await {
                Ok(client) => Arc::new(client),
                Err(err) => {
                    let _ = reply.try_send(Err(err));
                    continue;
                }
            },
        };
        let result = tokio::select! {
            biased;
            // Cancelling a listing must not discard the shared transfer channel.
            _ = reply.closed(), if active.is_empty() => continue,
            result = timeout(Duration::from_secs(30), list(&session.client, path)) => {
                result.unwrap_or(Err(FileError::Timeout))
            }
        };
        if matches!(
            result,
            Ok(_)
                | Err(FileError::PermissionDenied | FileError::NotFound | FileError::NotDirectory)
        ) {
            cached = Some(session);
        }
        let _ = reply.try_send(result);
    }
}

async fn open<T>(
    connection: &client::Handle<HostCheck>,
    reply: &Sender<T>,
) -> Result<Session, FileError> {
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
    let posix_rename = version
        .extensions
        .get(russh_sftp::extensions::POSIX_RENAME)
        .is_some_and(|version| version == "1");
    Ok(Session {
        client,
        posix_rename,
    })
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
    let mut listing = read_directory(client, path).await?;
    // A large sort must not monopolize the task pumping shell I/O.
    tokio::task::spawn_blocking(move || {
        listing.entries.sort_unstable_by(|a, b| {
            b.directory
                .cmp(&a.directory)
                .then_with(|| a.name.cmp(&b.name))
        });
        listing
    })
    .await
    .map_err(|_| FileError::Other)
}

// Recursive transfers walk already checked components without following
// REALPATH redirects. Interactive browsing still canonicalizes its input.
pub(super) async fn read_directory(
    client: &RawSftpSession,
    path: String,
) -> Result<RemoteListing, FileError> {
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
            // SFTP v3 permits READDIR to omit the type bits. Only probe
            // validated single components, and never follow a link to infer it.
            let mut attrs = file.attrs;
            if attrs.permissions.unwrap_or(0) & 0o170000 == 0 && transfer::valid_name(&name) {
                let child = format!("{}/{name}", path.trim_end_matches('/'));
                match client.lstat(child).await {
                    Ok(stat) => attrs = stat.attrs,
                    Err(Error::Status(_)) => {
                        skipped += 1;
                        continue;
                    }
                    Err(error) => {
                        let _ = client.close(handle).await;
                        return Err(error.into());
                    }
                }
            }
            entries.push(RemoteEntry {
                name,
                directory: attrs.is_dir(),
                regular: attrs.is_regular(),
                symlink: attrs.is_symlink(),
                size: attrs.size,
                modified: attrs.mtime,
                permissions: attrs.permissions,
            });
        }
        tokio::task::yield_now().await;
    }
    client.close(handle).await?;
    Ok(RemoteListing {
        path,
        entries,
        skipped,
    })
}
