//! A real SSH server per tab, with its own host key, account and SFTP tree.
use super::*;
use crate::host_dialog::LoginTarget;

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
