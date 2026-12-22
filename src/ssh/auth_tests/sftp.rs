//! A read-only, in-memory directory tree on the same SSH connection as the echo shell.
use super::*;
use russh_sftp::protocol::{
    Attrs, File, FileAttributes, Handle, Name, SftpHandle, SftpString, Status, StatusCode,
};

type Pause = (oneshot::Sender<()>, oneshot::Receiver<()>);

pub(super) enum Service {
    Browse(Option<Pause>),
    Disabled,
    SingleChannel,
}

impl Service {
    pub(super) async fn serve(&mut self, channel: Channel<server::Msg>) {
        let Self::Browse(pause) = self else {
            unreachable!("SFTP request should have been rejected")
        };
        let tree = Tree {
            page: 0,
            pause: pause.take(),
        };
        russh_sftp::server::run(channel.into_stream(), tree).await;
    }
}

struct Tree {
    page: usize,
    pause: Option<Pause>,
}

fn file(name: &str, mode: u32, size: u64) -> File {
    File::new(
        name,
        FileAttributes {
            permissions: Some(mode),
            size: Some(size),
            ..Default::default()
        },
    )
}

impl russh_sftp::server::Handler for Tree {
    type Error = StatusCode;

    fn unimplemented(&self) -> StatusCode {
        StatusCode::OpUnsupported
    }

    async fn realpath(&mut self, id: u32, path: SftpString) -> Result<Name, StatusCode> {
        let path = match path.to_str().unwrap() {
            "." | "/中文 目录/.." => "/",
            path => path,
        };
        Ok(Name {
            id,
            files: vec![File::dummy(path)],
        })
    }

    async fn stat(&mut self, id: u32, path: SftpString) -> Result<Attrs, StatusCode> {
        if path != "/read me.txt" {
            return Err(StatusCode::NoSuchFile);
        }
        Ok(Attrs {
            id,
            attrs: file("read me.txt", 0o100644, 13).attrs,
        })
    }

    async fn opendir(&mut self, id: u32, path: SftpString) -> Result<Handle, StatusCode> {
        match path.to_str().unwrap() {
            "/" | "/中文 目录" => {}
            "/受限" => return Err(StatusCode::PermissionDenied),
            "/read me.txt" => return Err(StatusCode::Failure),
            _ => return Err(StatusCode::NoSuchFile),
        }
        self.page = 0;
        Ok(Handle {
            id,
            handle: path.into(),
        })
    }

    async fn readdir(&mut self, id: u32, handle: SftpHandle) -> Result<Name, StatusCode> {
        if let Some((started, resume)) = self.pause.take() {
            started.send(()).unwrap();
            resume.await.unwrap();
        }
        self.page += 1;
        let files = match (std::str::from_utf8(handle.as_bytes()).unwrap(), self.page) {
            ("/", 1) => vec![
                File::dummy("."),
                File::dummy(".."),
                file("read me.txt", 0o100644, 13),
                file("受限", 0o040000, 0),
            ],
            ("/", 2) => vec![
                file("shortcut", 0o120777, 11),
                file("中文 目录", 0o040755, 0),
                File::dummy("a/b"),
                File::dummy("bad\nname"),
                File::dummy(b"invalid-\xff"),
            ],
            ("/中文 目录", 1) => vec![file("测试 文件.txt", 0o100644, 42)],
            _ => return Err(StatusCode::Eof),
        };
        Ok(Name { id, files })
    }

    async fn close(&mut self, id: u32, _: SftpHandle) -> Result<Status, StatusCode> {
        Ok(Status {
            id,
            status_code: StatusCode::Ok,
            error_message: String::new(),
            language_tag: String::new(),
        })
    }
}

async fn list(shell: &RemoteShell, path: &str) -> Result<RemoteListing, FileError> {
    shell.list(path.into())?.recv().await.unwrap()
}

#[tokio::test]
async fn shell_responds_during_directory_read_and_after_browsing_errors() {
    timeout(Duration::from_secs(20), async {
        let dir = tempfile::tempdir().unwrap();
        let server = Fixture::new(&dir, &key()).await;
        server.trust();
        let (started, reading) = oneshot::channel();
        let (resume, paused) = oneshot::channel();
        let service = Service::Browse(Some((started, paused)));
        let (shell, events, session) = server.shell(Terminal::Echo(1), service).await;
        assert!(matches!(events.recv().await.unwrap(), ShellEvent::Ready));
        expect_output(&events, "SESSION-1\r\nSIZE-80x25\r\n").await;

        // No READDIR reply can reach the client before echo succeeds.
        let pending = shell.list(".".into()).unwrap();
        reading.await.unwrap();
        shell.write("正在读取".as_bytes());
        expect_output(&events, "正在读取").await;
        resume.send(()).unwrap();
        let root = pending.recv().await.unwrap().unwrap();
        assert_eq!(root.path, "/");
        assert_eq!(root.skipped, 3);
        assert_eq!(root.entries.len(), 4);
        assert!(root.entries[..2].iter().all(|entry| entry.directory));
        assert!(
            root.entries
                .iter()
                .any(|e| e.name == "中文 目录" && e.directory)
        );
        assert!(root.entries.iter().any(|e| e.name == "受限" && e.directory));
        assert!(
            root.entries
                .iter()
                .any(|e| e.name == "shortcut" && e.symlink)
        );
        assert!(
            root.entries
                .iter()
                .any(|e| e.name == "read me.txt" && e.size == Some(13))
        );

        for (path, expected) in [
            ("/受限", FileError::PermissionDenied),
            ("/不存在", FileError::NotFound),
            ("/read me.txt", FileError::NotDirectory),
        ] {
            assert_eq!(list(&shell, path).await.err(), Some(expected));
        }
        let child = list(&shell, "/中文 目录").await.unwrap();
        assert_eq!(child.path, "/中文 目录");
        assert_eq!(child.entries.len(), 1);
        let entry = &child.entries[0];
        assert_eq!(entry.name, "测试 文件.txt");
        assert_eq!(entry.size, Some(42));
        assert!(!entry.directory && !entry.symlink);
        assert_eq!(list(&shell, "/").await.unwrap().entries.len(), 4);
        shell.write(b"still connected");
        expect_output(&events, "still connected").await;
        drop(shell);
        let _ = session.await;
    })
    .await
    .expect("directory listing or echo stalled");
}

#[tokio::test]
async fn closing_a_stalled_listing_allows_reopening_on_the_same_connection() {
    timeout(Duration::from_secs(10), async {
        let dir = tempfile::tempdir().unwrap();
        let server = Fixture::new(&dir, &key()).await;
        server.trust();
        let (started, reading) = oneshot::channel();
        let (resume, paused) = oneshot::channel();
        let service = Service::Browse(Some((started, paused)));
        let (shell, events, session) = server.shell(Terminal::Echo(1), service).await;
        assert!(matches!(events.recv().await.unwrap(), ShellEvent::Ready));
        expect_output(&events, "SESSION-1\r\nSIZE-80x25\r\n").await;
        let pending = shell.list(".".into()).unwrap();
        reading.await.unwrap();
        drop(pending);
        shell.close_files();
        let child = list(&shell, "/中文 目录").await.unwrap();
        assert_eq!(child.entries[0].name, "测试 文件.txt");
        let _ = resume.send(());
        shell.write(b"reopened");
        expect_output(&events, "reopened").await;
        drop(shell);
        let _ = session.await;
    })
    .await
    .expect("a cancelled directory read blocked the next request");
}

#[tokio::test]
async fn denied_channel_or_subsystem_preserves_original_shell() {
    let dir = tempfile::tempdir().unwrap();
    let server = Fixture::new(&dir, &key()).await;
    server.trust();
    for (service, expected) in [
        (Service::SingleChannel, FileError::ChannelDenied),
        (Service::Disabled, FileError::Unsupported),
    ] {
        timeout(Duration::from_secs(10), async {
            let (shell, events, session) = server.shell(Terminal::Echo(1), service).await;
            assert!(matches!(events.recv().await.unwrap(), ShellEvent::Ready));
            expect_output(&events, "SESSION-1\r\nSIZE-80x25\r\n").await;
            assert_eq!(list(&shell, ".").await.err(), Some(expected));
            shell.write(b"echo after rejection");
            expect_output(&events, "echo after rejection").await;
            drop(shell);
            let _ = session.await;
        })
        .await
        .expect("denied SFTP request stalled the shell");
    }
}
