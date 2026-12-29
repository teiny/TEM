//! An in-memory filesystem shared by the SFTP channels of one SSH connection.
mod folders;
mod transfers;

use super::*;
use russh_sftp::{
    extensions::{POSIX_RENAME, PosixRenameExtension},
    protocol::{
        Attrs, Data, File, FileAttributes, Handle, Name, OpenFlags, Packet, SftpHandle, SftpString,
        Status, StatusCode, Version,
    },
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::Mutex,
};

pub(crate) type Pause = (oneshot::Sender<()>, oneshot::Receiver<()>);

pub(super) enum Service {
    Browse(Tree),
    Disabled,
    SingleChannel,
}

impl Service {
    pub(super) fn with_pauses(pause: Option<Pause>, write_pause: Option<Pause>) -> Self {
        Self::Browse(Tree {
            pause,
            write_pause,
            ..Tree::new()
        })
    }

    pub(super) async fn serve(&mut self, channel: Channel<server::Msg>) {
        let Self::Browse(state) = self else {
            unreachable!("SFTP request should have been rejected")
        };
        let tree = Tree {
            cursors: HashMap::new(),
            nodes: state.nodes.clone(),
            pause: state.pause.take(),
            write_pause: state.write_pause.take(),
            read_pause: state.read_pause.take(),
            rename: state.rename,
            files: state.files.clone(),
        };
        russh_sftp::server::run(channel.into_stream(), tree).await;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Rename {
    Normal,
    NoExtension,
    LostReply,
    LostReplyAndChanged,
}

struct Nodes {
    directories: BTreeSet<String>,
    links: BTreeSet<String>,
    failed_once: BTreeSet<String>,
}

impl Nodes {
    fn writable(&self, path: &str) -> bool {
        let Some((parent, name)) = path.rsplit_once('/') else {
            return false;
        };
        let parent = if parent.is_empty() { "/" } else { parent };
        !matches!(name, "" | "." | "..")
            && parent != "/受限"
            && self.directories.contains(parent)
            && !self.directories.contains(path)
            && !self.links.contains(path)
    }

    // Per-path faults survive reopening the file channel, but never a new SSH fixture.
    fn deny_once(&mut self, path: &str, leaf: &str) -> bool {
        path.rsplit('/').next() == Some(leaf) && self.failed_once.insert(path.to_owned())
    }
}

pub(super) struct Tree {
    cursors: HashMap<String, std::vec::IntoIter<File>>,
    nodes: Arc<Mutex<Nodes>>,
    pause: Option<Pause>,
    write_pause: Option<Pause>,
    read_pause: Option<Pause>,
    rename: Rename,
    files: Arc<Mutex<BTreeMap<String, Vec<u8>>>>,
}

impl Tree {
    fn new() -> Self {
        let files = BTreeMap::from([
            ("/read me.txt".into(), b"hello, world!".to_vec()),
            ("/中文 目录/测试 文件.txt".into(), vec![b'x'; 42]),
        ]);
        Self {
            cursors: HashMap::new(),
            nodes: Arc::new(Mutex::new(Nodes {
                directories: BTreeSet::from(["/".into(), "/中文 目录".into(), "/受限".into()]),
                links: BTreeSet::from(["/shortcut".into()]),
                failed_once: BTreeSet::new(),
            })),
            pause: None,
            write_pause: None,
            read_pause: None,
            rename: Rename::Normal,
            files: Arc::new(Mutex::new(files)),
        }
    }

    fn commit(
        &self,
        id: u32,
        from: SftpString,
        to: SftpString,
        replace: bool,
    ) -> Result<Status, StatusCode> {
        let name = to.into_string().unwrap();
        let mut nodes = self.nodes.lock().unwrap();
        if !nodes.writable(&name) || nodes.deny_once(&name, "retry-upload.bin") {
            return Err(StatusCode::PermissionDenied);
        }
        let mut files = self.files.lock().unwrap();
        if !replace && files.contains_key(&name) {
            return Err(StatusCode::Failure);
        }
        let data = files
            .remove(from.to_str().unwrap())
            .ok_or(StatusCode::NoSuchFile)?;
        files.insert(name.clone(), data);
        // The rename already happened. A later writer can leave different
        // bytes with the same length before the client reads the target back.
        if self.rename == Rename::LostReplyAndChanged {
            files.get_mut(&name).unwrap()[0] ^= 1;
        }
        if matches!(self.rename, Rename::LostReply | Rename::LostReplyAndChanged) {
            return Err(StatusCode::ConnectionLost);
        }
        Ok(ok(id))
    }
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

fn ok(id: u32) -> Status {
    Status {
        id,
        status_code: StatusCode::Ok,
        error_message: String::new(),
        language_tag: String::new(),
    }
}

fn handle_path(handle: &SftpHandle) -> &str {
    std::str::from_utf8(handle.as_bytes()).unwrap()
}

impl russh_sftp::server::Handler for Tree {
    type Error = StatusCode;

    fn unimplemented(&self) -> StatusCode {
        StatusCode::OpUnsupported
    }

    async fn init(&mut self, _: u32, _: HashMap<String, String>) -> Result<Version, StatusCode> {
        let mut version = Version::new();
        if self.rename != Rename::NoExtension {
            version.extensions.insert(POSIX_RENAME.into(), "1".into());
        }
        Ok(version)
    }

    async fn realpath(&mut self, id: u32, path: SftpString) -> Result<Name, StatusCode> {
        let path = path.to_str().unwrap();
        let path = match path.strip_suffix("/..") {
            Some(parent) => parent.rsplit_once('/').map_or("/", |(base, _)| base),
            None => path,
        };
        let path = if matches!(path, "" | ".") { "/" } else { path };
        Ok(Name {
            id,
            files: vec![File::dummy(path)],
        })
    }

    async fn stat(&mut self, id: u32, path: SftpString) -> Result<Attrs, StatusCode> {
        let path = path.to_str().unwrap();
        let nodes = self.nodes.lock().unwrap();
        let files = self.files.lock().unwrap();
        let attrs = match path {
            _ if nodes.directories.contains(path) => file(path, 0o040755, 0),
            _ if nodes.links.contains(path) => file(path, 0o120777, 11),
            _ => file(
                path,
                0o100644,
                files.get(path).ok_or(StatusCode::NoSuchFile)?.len() as u64,
            ),
        }
        .attrs;
        Ok(Attrs { id, attrs })
    }

    async fn lstat(&mut self, id: u32, path: SftpString) -> Result<Attrs, StatusCode> {
        self.stat(id, path).await
    }

    async fn fstat(&mut self, id: u32, handle: SftpHandle) -> Result<Attrs, StatusCode> {
        if self.cursors.contains_key(handle_path(&handle)) {
            return Ok(Attrs {
                id,
                attrs: file(".", 0o040755, 0).attrs,
            });
        }
        self.stat(id, handle.as_bytes().into()).await
    }

    async fn open(
        &mut self,
        id: u32,
        path: SftpString,
        flags: OpenFlags,
        _: FileAttributes,
    ) -> Result<Handle, StatusCode> {
        let name = path.to_str().unwrap();
        let mut nodes = self.nodes.lock().unwrap();
        let mut files = self.files.lock().unwrap();
        if flags.contains(OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::EXCLUDE) {
            if !nodes.writable(name) {
                return Err(StatusCode::PermissionDenied);
            }
            if files.contains_key(name) {
                return Err(StatusCode::Failure);
            }
            files.insert(name.to_owned(), Vec::new());
        } else if !flags.contains(OpenFlags::READ) || !files.contains_key(name) {
            return Err(StatusCode::NoSuchFile);
        } else if nodes.deny_once(name, "retry-download.bin") {
            return Err(StatusCode::PermissionDenied);
        }
        Ok(Handle {
            id,
            handle: path.into(),
        })
    }

    async fn read(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        len: u32,
    ) -> Result<Data, StatusCode> {
        if offset != 0
            && let Some((started, resume)) = self.read_pause.take()
        {
            started.send(()).unwrap();
            resume.await.unwrap();
        }
        let files = self.files.lock().unwrap();
        let file = files
            .get(handle_path(&handle))
            .ok_or(StatusCode::NoSuchFile)?;
        let start = offset as usize;
        if start >= file.len() {
            return Err(StatusCode::Eof);
        }
        // Short reads before EOF must not truncate downloads.
        let end = file.len().min(start + len.min(8191) as usize);
        Ok(Data {
            id,
            data: file[start..end].to_vec(),
        })
    }

    async fn write(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        data: Vec<u8>,
    ) -> Result<Status, StatusCode> {
        if offset != 0
            && let Some((started, resume)) = self.write_pause.take()
        {
            started.send(()).unwrap();
            resume.await.unwrap();
        }
        let mut files = self.files.lock().unwrap();
        let file = files
            .get_mut(handle_path(&handle))
            .ok_or(StatusCode::NoSuchFile)?;
        assert_eq!(offset, file.len() as u64);
        file.extend(data);
        Ok(ok(id))
    }

    async fn rename(
        &mut self,
        id: u32,
        from: SftpString,
        to: SftpString,
    ) -> Result<Status, StatusCode> {
        self.commit(id, from, to, false)
    }

    async fn extended(
        &mut self,
        id: u32,
        request: String,
        data: Vec<u8>,
    ) -> Result<Packet, StatusCode> {
        if request != POSIX_RENAME || self.rename == Rename::NoExtension {
            return Err(StatusCode::OpUnsupported);
        }
        let paths = russh_sftp::de::from_bytes::<PosixRenameExtension>(&mut data.into())
            .map_err(|_| StatusCode::BadMessage)?;
        self.commit(id, paths.oldpath, paths.newpath, true)
            .map(Packet::Status)
    }

    async fn remove(&mut self, id: u32, path: SftpString) -> Result<Status, StatusCode> {
        assert!(
            path.to_str().unwrap().ends_with(".part"),
            "only staging files may be removed"
        );
        self.files
            .lock()
            .unwrap()
            .remove(path.to_str().unwrap())
            .ok_or(StatusCode::NoSuchFile)?;
        Ok(ok(id))
    }

    async fn mkdir(
        &mut self,
        id: u32,
        path: SftpString,
        _: FileAttributes,
    ) -> Result<Status, StatusCode> {
        let path = path.into_string().unwrap();
        let mut nodes = self.nodes.lock().unwrap();
        if !nodes.writable(&path) || self.files.lock().unwrap().contains_key(&path) {
            return Err(StatusCode::Failure);
        }
        nodes.directories.insert(path);
        Ok(ok(id))
    }

    async fn opendir(&mut self, id: u32, path: SftpString) -> Result<Handle, StatusCode> {
        let path = path.to_str().unwrap();
        let nodes = self.nodes.lock().unwrap();
        let files = self.files.lock().unwrap();
        if path == "/受限" {
            return Err(StatusCode::PermissionDenied);
        }
        if files.contains_key(path) {
            return Err(StatusCode::Failure);
        }
        if !nodes.directories.contains(path) {
            return Err(StatusCode::NoSuchFile);
        }

        // Each OPENDIR gets an independent snapshot, even when the browser and
        // transfer are paging through the same directory on the same channel.
        let mut entries = vec![File::dummy("."), File::dummy("..")];
        let mut add = |key: &str, mode, size| {
            let (parent, name) = key.rsplit_once('/').unwrap();
            if !name.is_empty() && parent == path.trim_end_matches('/') {
                let mut entry = file(name, mode, size);
                if name == "no-mode" {
                    // READDIR omits the directory mode and reports only permission
                    // bits for regular files. LSTAT still returns the true type.
                    entry.longname.clear();
                    entry.attrs.permissions = if entry.attrs.is_dir() {
                        None
                    } else {
                        Some(mode & 0o777)
                    };
                }
                entries.push(entry);
            }
        };
        for key in &nodes.directories {
            add(key, 0o040755, 0);
        }
        for key in &nodes.links {
            add(key, 0o120777, 11);
        }
        for (key, data) in files.iter() {
            add(key, 0o100644, data.len() as u64);
        }
        if path == "/" {
            entries.extend([
                File::dummy("a/b"),
                File::dummy("bad\nname"),
                File::dummy(b"invalid-\xff"),
            ]);
        }
        let handle = format!("directory-{id}");
        self.cursors.insert(handle.clone(), entries.into_iter());
        Ok(Handle {
            id,
            handle: handle.into(),
        })
    }

    async fn readdir(&mut self, id: u32, handle: SftpHandle) -> Result<Name, StatusCode> {
        if let Some((started, resume)) = self.pause.take() {
            started.send(()).unwrap();
            resume.await.unwrap();
        }
        let cursor = self
            .cursors
            .get_mut(handle_path(&handle))
            .ok_or(StatusCode::Failure)?;
        let files: Vec<_> = cursor.take(3).collect();
        if files.is_empty() {
            return Err(StatusCode::Eof);
        }
        Ok(Name { id, files })
    }

    async fn close(&mut self, id: u32, handle: SftpHandle) -> Result<Status, StatusCode> {
        self.cursors.remove(handle_path(&handle));
        Ok(ok(id))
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
        let service = Service::with_pauses(Some((started, paused)), None);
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
        let service = Service::with_pauses(Some((started, paused)), None);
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
