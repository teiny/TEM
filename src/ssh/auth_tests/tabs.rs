//! A real SSH server per tab, with its own host key, account and SFTP tree.
use super::*;
use crate::bookmarks::{
    Bookmark,
    vault::{CredentialsVault, Scope},
};
use crate::host_dialog::LoginTarget;

pub(crate) const EARLY_SHELL_BANNER: &str = "EARLY-SHELL-BANNER";

pub(crate) struct SavedHost {
    pub dir: tempfile::TempDir,
    pub bookmark: Bookmark,
    pub vault: Option<CredentialsVault>,
    pub stopped: Receiver<()>,
}

// Exercise both connections through the real UI. The first is only the host
// key probe, and only the second may receive an authentication request.
pub(crate) async fn saved_host(use_key: bool) -> SavedHost {
    saved_host_with_shell(use_key, Terminal::Echo(3)).await
}

pub(crate) async fn shell_refusing_host() -> SavedHost {
    saved_host_with_shell(true, Terminal::DenyShell).await
}

pub(crate) async fn early_banner_host() -> SavedHost {
    saved_host_with_shell(true, Terminal::EchoWithEarlyBanner(3)).await
}

async fn saved_host_with_shell(use_key: bool, shell: Terminal) -> SavedHost {
    let (send, ready) = bounded(1);
    spawn_worker(async move {
        let dir = tempfile::tempdir().unwrap();
        let identity = key();
        let mut fixture = Fixture::new(&dir, &identity).await;
        fixture.store = HostStore::new(dir.path().join("host-keys"));
        fixture.trust();
        let mut bookmark = Bookmark {
            group: "研发/测试".into(),
            name: "QA".into(),
            address: fixture.endpoint.to_string(),
            username: USER.into(),
            ..Default::default()
        };
        let vault = if use_key {
            let path = dir.path().join("local-key");
            identity.write_openssh_file(&path, LineEnding::LF).unwrap();
            bookmark.key_path = Some(path);
            None
        } else {
            let vault =
                CredentialsVault::create(dir.path().join("credentials.temvault"), &secret())
                    .unwrap();
            let slot = Scope::Direct.slot(&bookmark.address, USER, None).unwrap();
            vault.set(&slot, USER, &fixture.account.password).unwrap();
            Some(vault)
        };
        let (done, stopped) = bounded(1);
        assert!(
            send.send(SavedHost {
                dir,
                bookmark,
                vault,
                stopped
            })
            .await
            .is_ok()
        );
        let config = Arc::new(server::Config {
            keys: vec![fixture.host],
            ..Default::default()
        });
        let serve = async {
            for (terminal, authenticated) in [(Terminal::Disabled, false), (shell, true)] {
                let (stream, peer) = fixture.listener.accept().await.unwrap();
                assert!(peer.ip().is_loopback());
                let handler = fixture
                    .account
                    .connection(terminal, Service::with_pauses(None, None));
                let (_, session) = server::start_stream(config.clone(), stream, handler)
                    .await
                    .unwrap();
                let _ = session.await;
                assert_eq!(
                    fixture.account.contacted.load(Ordering::SeqCst),
                    authenticated
                );
            }
        };
        timeout(Duration::from_secs(20), serve)
            .await
            .expect("saved host connection still open");
        drop(fixture.listener);
        let _ = done.try_send(());
    })
    .unwrap();
    ready.recv().await.expect("saved host fixture failed")
}

pub(crate) struct Host {
    pub target: LoginTarget,
    pub shell: RemoteShell,
    pub events: Receiver<ShellEvent>,
    pub stopped: Receiver<()>,
}

pub(crate) async fn connect(number: u8, pause: Option<sftp::Pause>) -> Host {
    let (send, ready) = bounded(1);
    spawn_worker(async move {
        let serve = async {
            let dir = tempfile::tempdir().unwrap();
            let server = Fixture::new(&dir, &key()).await;
            server.trust();
            let (shell, events, session) = server
                .shell(Terminal::Echo(number), Service::with_pauses(None, pause))
                .await;
            let target = LoginTarget {
                bookmarked: false,
                bookmark_name: String::new(),
                bookmark_group: String::new(),
                terminal: Default::default(),
                directory: String::new(),
                address: server.endpoint.to_string(),
                username: USER.into(),
                store: server.store.clone(),
                key_path: None,
                via: None,
            };
            let (done, stopped) = bounded(1);
            let host = Host {
                target,
                shell,
                events,
                stopped,
            };
            assert!(send.send(host).await.is_ok());
            let _ = session.await;
            drop(server);
            dir.close().unwrap();
            let _ = done.try_send(());
        };
        timeout(Duration::from_secs(30), serve)
            .await
            .expect("tab connection still open");
    })
    .unwrap();
    ready.recv().await.expect("tab SSH login failed")
}
