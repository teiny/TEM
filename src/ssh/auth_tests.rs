//! Loopback-only SSH authentication, echo, and synthetic SFTP directories.
#[cfg(windows)]
mod installed;
pub(crate) mod routing;
mod sftp;
#[cfg(windows)]
pub(crate) mod tabs;

use super::*;
use russh::{
    Channel, ChannelId, ChannelOpenFailure, Pty,
    keys::{Algorithm, PrivateKey, ssh_key::LineEnding},
    server::{self, Auth, PublicKeyOffer, VerifiedPublicKey},
};
use sftp::Service;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::net::TcpListener;
use zeroize::Zeroizing;

const USER: &str = "tem-test";

fn key() -> PrivateKey {
    PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap()
}

fn secret() -> Zeroizing<String> {
    Zeroizing::new(format!(" 测试-{} ", rand::random::<u128>()))
}

#[derive(Clone, Copy)]
enum Terminal {
    Disabled,
    DenyPty,
    DenyShell,
    Echo(u8),
    #[cfg(windows)]
    EchoWithEarlyBanner(u8),
}

#[derive(Clone)]
struct Account {
    password: Zeroizing<String>,
    public_key: PublicKey,
    contacted: Arc<AtomicBool>,
}

struct Connection {
    account: Account,
    terminal: Terminal,
    size: Option<(u32, u32)>,
    shell: Option<ChannelId>,
    pending: Option<Channel<server::Msg>>,
    files: Service,
    echoes: routing::Echoes,
}

impl Account {
    fn connection(&self, terminal: Terminal, files: Service) -> Connection {
        Connection {
            account: self.clone(),
            terminal,
            size: None,
            shell: None,
            pending: None,
            files,
            echoes: Default::default(),
        }
    }
}

impl server::Handler for Connection {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        self.account.contacted.store(true, Ordering::SeqCst);
        Ok(
            if user == USER && password == self.account.password.as_str() {
                Auth::Accept
            } else {
                Auth::reject()
            },
        )
    }

    async fn auth_publickey_offered(
        &mut self,
        _: &str,
        _: PublicKeyOffer<'_>,
    ) -> Result<Auth, Self::Error> {
        self.account.contacted.store(true, Ordering::SeqCst);
        Ok(Auth::Accept)
    }

    async fn auth_publickey(
        &mut self,
        user: &str,
        key: VerifiedPublicKey<'_>,
    ) -> Result<Auth, Self::Error> {
        self.account.contacted.store(true, Ordering::SeqCst);
        Ok(
            if user == USER && key.public_key.key_data() == self.account.public_key.key_data() {
                Auth::Accept
            } else {
                Auth::reject()
            },
        )
    }

    async fn channel_open_direct_tcpip(
        &mut self,
        channel: Channel<server::Msg>,
        host: &str,
        port: u32,
        _: &str,
        _: u32,
        reply: server::ChannelOpenHandle,
        _: &mut server::Session,
    ) -> Result<(), Self::Error> {
        routing::echo(&mut self.echoes, channel, host, port, reply).await;
        Ok(())
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<server::Msg>,
        reply: server::ChannelOpenHandle,
        _: &mut server::Session,
    ) -> Result<(), Self::Error> {
        if self.shell.is_some() && matches!(self.files, Service::SingleChannel) {
            reply.reject(ChannelOpenFailure::ResourceShortage).await;
        } else if !matches!(self.terminal, Terminal::Disabled) {
            if self.shell.is_some() {
                self.pending = Some(channel);
            }
            reply.accept().await;
        }
        Ok(())
    }

    async fn pty_request(
        &mut self,
        id: ChannelId,
        term: &str,
        cols: u32,
        rows: u32,
        _: u32,
        _: u32,
        _: &[(Pty, u32)],
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        if matches!(self.terminal, Terminal::DenyPty)
            || term != "xterm-256color"
            || cols == 0
            || rows == 0
        {
            return session.channel_failure(id);
        }
        self.size = Some((cols, rows));
        session.channel_success(id)
    }

    async fn shell_request(
        &mut self,
        id: ChannelId,
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        let Some((cols, rows)) = self.size else {
            return session.channel_failure(id);
        };
        let number = match self.terminal {
            Terminal::Echo(number) => number,
            #[cfg(windows)]
            Terminal::EchoWithEarlyBanner(number) => {
                session.data(id, format!("{}\r\n", tabs::EARLY_SHELL_BANNER))?;
                number
            }
            _ => return session.channel_failure(id),
        };
        self.shell = Some(id);
        session.channel_success(id)?;
        session.data(id, format!("SESSION-{number}\r\nSIZE-{cols}x{rows}\r\n"))
    }

    async fn subsystem_request(
        &mut self,
        id: ChannelId,
        name: &str,
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        let channel = self.pending.take().unwrap();
        assert_eq!(channel.id(), id);
        if name != "sftp" || matches!(self.files, Service::Disabled) {
            return session.channel_failure(id);
        }
        session.channel_success(id)?;
        self.files.serve(channel).await;
        Ok(())
    }

    async fn window_change_request(
        &mut self,
        id: ChannelId,
        cols: u32,
        rows: u32,
        _: u32,
        _: u32,
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        self.size = Some((cols, rows));
        session.channel_success(id)?;
        session.data(id, format!("SIZE-{cols}x{rows}\r\n"))
    }

    async fn data(
        &mut self,
        id: ChannelId,
        data: &[u8],
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        if self.shell != Some(id) {
            // russh already routed the bytes to the SFTP stream.
            return Ok(());
        }
        if matches!(self.terminal, Terminal::Echo(1)) && data == [4] {
            // Abort the underlying transport without sending EOF or exit-status.
            return Err(russh::Error::Disconnect);
        }
        session.data(id, data.to_vec())
    }
}

// Shared by the headless transport test and the Windows GPUI test.
pub(crate) fn desktop_server(
    mut write_pause: Option<sftp::Pause>,
) -> (String, &'static str, Zeroizing<String>, Receiver<()>) {
    let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    socket.set_nonblocking(true).unwrap();
    let address = socket.local_addr().unwrap().to_string();
    let password = secret();
    let account = Account {
        password: password.clone(),
        public_key: key().public_key().clone(),
        contacted: Arc::default(),
    };
    let (done, finished) = bounded(1);
    spawn_worker(async move {
        let listener = TcpListener::from_std(socket).unwrap();
        let config = Arc::new(server::Config {
            keys: vec![key()],
            auth_rejection_time: Duration::ZERO,
            ..Default::default()
        });
        let connections = async {
            // Probe, rejected login, accepted login, manual reconnection.
            for (index, terminal) in [
                Terminal::Disabled,
                Terminal::Disabled,
                Terminal::Echo(1),
                Terminal::Echo(2),
            ]
            .into_iter()
            .enumerate()
            {
                let (stream, _) = listener.accept().await.unwrap();
                let pause = if matches!(terminal, Terminal::Echo(1)) {
                    write_pause.take()
                } else {
                    None
                };
                let handler = account.connection(terminal, Service::with_pauses(None, pause));
                handler.account.contacted.store(false, Ordering::SeqCst);
                let (_handle, session) = server::start_stream(config.clone(), stream, handler)
                    .await
                    .unwrap();
                let result = session.await;
                assert_eq!(account.contacted.load(Ordering::SeqCst), index != 0);
                if matches!(terminal, Terminal::Echo(1)) {
                    assert!(matches!(result, Err(russh::Error::Disconnect)));
                }
            }
        };
        if timeout(Duration::from_secs(30), connections).await.is_ok() {
            let _ = done.try_send(());
        }
    })
    .unwrap();
    (address, USER, password, finished)
}

async fn expect_output(events: &Receiver<ShellEvent>, expected: &str) {
    let mut bytes = Vec::new();
    while bytes.len() < expected.len() {
        let ShellEvent::Data(chunk) = events.recv().await.unwrap() else {
            panic!("shell closed or restarted before producing its output");
        };
        bytes.extend(chunk);
    }
    assert_eq!(bytes, expected.as_bytes());
}

#[tokio::test]
async fn shell_round_trip_resize_disconnect_and_fresh_login() {
    timeout(Duration::from_secs(20), async {
        let (address, username, password, finished) = desktop_server(None);
        let endpoint = Endpoint::parse(&address).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let store = HostStore::new(dir.path().to_owned());
        let probe = Probe::with_store(endpoint.clone(), store.clone()).unwrap();
        let prompt = probe.prompts.recv().await.unwrap();
        prompt.decision.send(true).unwrap();
        assert!(matches!(
            probe.result.recv().await.unwrap(),
            Ok(Verified::Saved)
        ));

        let connect = |password| {
            let login = Login {
                username: username.into(),
                credentials: Credentials::Password(password),
            };
            LoginAttempt::with_store(endpoint.clone(), store.clone(), login).unwrap()
        };
        let denied = connect(secret());
        assert!(matches!(
            denied.events.recv().await.unwrap(),
            Err(Failure::Authentication)
        ));

        let attempt = connect(password.clone());
        attempt.events.recv().await.unwrap().unwrap();
        let (shell, events) = attempt.open_shell(80, 24).unwrap();
        assert!(matches!(events.recv().await.unwrap(), ShellEvent::Ready));
        expect_output(&events, "SESSION-1\r\nSIZE-80x24\r\n").await;
        shell.write("中文\x1b[A\x1b".as_bytes());
        expect_output(&events, "中文\x1b[A\x1b").await;
        shell.resize(117, 31);
        expect_output(&events, "SIZE-117x31\r\n").await;
        shell.write(&[4]);
        assert!(matches!(
            events.recv().await.unwrap(),
            ShellEvent::Closed(ShellEnd::Disconnected)
        ));

        // Keep the old handle alive. Neither it nor its pending input may
        // redirect data to a second, independently authenticated connection.
        shell.write(b"stale");
        let retry = connect(password);
        retry.events.recv().await.unwrap().unwrap();
        let (fresh, incoming) = retry.open_shell(90, 26).unwrap();
        assert!(matches!(incoming.recv().await.unwrap(), ShellEvent::Ready));
        expect_output(&incoming, "SESSION-2\r\nSIZE-90x26\r\n").await;
        shell.write(b"stale");
        fresh.write(b"new");
        expect_output(&incoming, "new").await;
        drop(fresh);
        finished
            .recv()
            .await
            .expect("SSH connections did not terminate");
    })
    .await
    .expect("SSH shell or reconnect timed out");
}

struct Fixture {
    listener: TcpListener,
    endpoint: Endpoint,
    host: PrivateKey,
    account: Account,
    store: HostStore,
}

impl Fixture {
    async fn new(dir: &tempfile::TempDir, authorized: &PrivateKey) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        Self {
            endpoint: Endpoint::parse(&listener.local_addr().unwrap().to_string()).unwrap(),
            listener,
            host: key(),
            account: Account {
                password: secret(),
                public_key: authorized.public_key().clone(),
                contacted: Arc::default(),
            },
            store: HostStore::new(dir.path().join("hosts")),
        }
    }

    fn trust(&self) {
        self.store
            .save(&self.endpoint, self.host.public_key())
            .unwrap();
    }

    async fn shell(
        &self,
        terminal: Terminal,
        files: Service,
    ) -> (
        RemoteShell,
        Receiver<ShellEvent>,
        server::RunningSession<Connection>,
    ) {
        self.shell_with(self.account.connection(terminal, files))
            .await
    }

    async fn shell_with(
        &self,
        handler: Connection,
    ) -> (
        RemoteShell,
        Receiver<ShellEvent>,
        server::RunningSession<Connection>,
    ) {
        let login = Login {
            username: USER.into(),
            credentials: Credentials::Password(self.account.password.clone()),
        };
        let attempt =
            LoginAttempt::with_store(self.endpoint.clone(), self.store.clone(), login).unwrap();
        let (stream, _) = self.listener.accept().await.unwrap();
        let config = server::Config {
            keys: vec![self.host.clone()],
            ..Default::default()
        };
        let session = server::run_stream(Arc::new(config), stream, handler)
            .await
            .unwrap();
        attempt.events.recv().await.unwrap().unwrap();
        let (shell, events) = attempt.open_shell(80, 25).unwrap();
        (shell, events, session)
    }

    async fn login(&self, credentials: Credentials) -> Result<(), Failure> {
        self.account.contacted.store(false, Ordering::SeqCst);
        let login = Login {
            username: USER.into(),
            credentials,
        };
        let attempt = LoginAttempt::with_store(self.endpoint.clone(), self.store.clone(), login)?;
        timeout(Duration::from_secs(30), async {
            // Local key errors and missing trust can fail before TCP connect.
            let (stream, peer) = tokio::select! {
                accepted = self.listener.accept() => accepted.unwrap(),
                event = attempt.events.recv() => return event.unwrap(),
            };
            assert!(peer.ip().is_loopback());
            let config = server::Config {
                keys: vec![self.host.clone()],
                auth_rejection_time: Duration::ZERO,
                inactivity_timeout: None,
                ..Default::default()
            };
            let handler = self
                .account
                .connection(Terminal::Disabled, Service::Disabled);
            let mut session = server::run_stream(Arc::new(config), stream, handler)
                .await
                .unwrap();
            let outcome = attempt.events.recv().await.unwrap();
            if outcome.is_ok() {
                assert!(self.account.contacted.load(Ordering::SeqCst));
                assert!(
                    timeout(Duration::from_millis(100), &mut session)
                        .await
                        .is_err(),
                    "authenticated connection closed before cancellation"
                );
            }
            drop(attempt);
            // Rejection and cancellation may end the transport without SSH DISCONNECT.
            let _ = timeout(Duration::from_secs(3), session)
                .await
                .expect("SSH connection remained open after cancellation");
            outcome
        })
        .await
        .expect("SSH authentication timed out")
    }
}

#[tokio::test]
async fn refused_pty_or_shell_never_becomes_interactive() {
    let dir = tempfile::tempdir().unwrap();
    let server = Fixture::new(&dir, &key()).await;
    server.trust();
    for terminal in [Terminal::DenyPty, Terminal::DenyShell] {
        timeout(Duration::from_secs(10), async {
            let (shell, events, session) = server.shell(terminal, Service::Disabled).await;
            assert!(matches!(
                (terminal, events.recv().await.unwrap()),
                (Terminal::DenyPty, ShellEvent::Closed(ShellEnd::PtyDenied))
                    | (
                        Terminal::DenyShell,
                        ShellEvent::Closed(ShellEnd::ShellDenied)
                    )
            ));
            drop(shell);
            let _ = session.await;
        })
        .await
        .expect("refused session was not closed");
    }
}

#[tokio::test]
async fn rejected_password_can_be_retried_without_persisting_credentials() {
    let dir = tempfile::tempdir().unwrap();
    let server = Fixture::new(&dir, &key()).await;
    server.trust();
    let failed = server.login(Credentials::Password(secret())).await;
    assert!(matches!(failed, Err(Failure::Authentication)));
    assert!(server.account.contacted.load(Ordering::SeqCst));
    server
        .login(Credentials::Password(server.account.password.clone()))
        .await
        .unwrap();

    let mut files = dir.path().join("hosts").read_dir().unwrap();
    let path = files.next().unwrap().unwrap().path();
    assert!(files.next().is_none());
    let record = std::fs::read_to_string(path).unwrap();
    assert!(record.trim_end() == server.host.public_key().to_openssh().unwrap());
}

#[tokio::test]
async fn openssh_key_login_handles_encryption_and_passphrase_retry() {
    let dir = tempfile::tempdir().unwrap();
    let authorized = key();
    let server = Fixture::new(&dir, &authorized).await;
    server.trust();
    let path = dir.path().join("临时 key");
    let credentials = |passphrase| Credentials::PrivateKey {
        path: path.clone(),
        passphrase,
    };
    let missing = server.login(credentials(Zeroizing::default())).await;
    assert!(matches!(missing, Err(Failure::KeyFile)));
    let passphrase = secret();
    authorized
        .encrypt(&mut rand::rng(), passphrase.as_bytes())
        .unwrap()
        .write_openssh_file(&path, LineEnding::LF)
        .unwrap();
    let failed = server.login(credentials(secret())).await;
    assert!(matches!(failed, Err(Failure::PrivateKey)));
    assert!(!server.account.contacted.load(Ordering::SeqCst));
    server.login(credentials(passphrase)).await.unwrap();
    authorized
        .write_openssh_file(&path, LineEnding::LF)
        .unwrap();
    server
        .login(credentials(Zeroizing::default()))
        .await
        .unwrap();
    key().write_openssh_file(&path, LineEnding::LF).unwrap();
    let denied = server.login(credentials(Zeroizing::default())).await;
    assert!(matches!(denied, Err(Failure::Authentication)));
}

#[tokio::test]
async fn missing_or_changed_trust_blocks_credentials_before_authentication() {
    let dir = tempfile::tempdir().unwrap();
    let authorized = key();
    let mut server = Fixture::new(&dir, &authorized).await;
    let password = || Credentials::Password(server.account.password.clone());
    let unknown = server.login(password()).await;
    assert!(matches!(unknown, Err(Failure::Untrusted)));
    assert!(!server.account.contacted.load(Ordering::SeqCst));
    assert!(server.store.load(&server.endpoint).unwrap().is_none());
    server.trust();
    let pinned = server.host.public_key().clone();
    server.host = key();
    let path = dir.path().join("key");
    authorized
        .write_openssh_file(&path, LineEnding::LF)
        .unwrap();
    for credentials in [
        password(),
        Credentials::PrivateKey {
            path,
            passphrase: Zeroizing::default(),
        },
    ] {
        let changed = server.login(credentials).await;
        assert!(matches!(changed, Err(Failure::Changed { .. })));
        assert!(!server.account.contacted.load(Ordering::SeqCst));
        assert_eq!(
            server.store.load(&server.endpoint).unwrap(),
            Some(pinned.clone())
        );
    }
}
