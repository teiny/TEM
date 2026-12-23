//! The only TCP listeners are on loopback. Neither virtual destination is
//! resolved or dialled: the SSH channels carry the nested server and echo.
use super::*;
use std::io::ErrorKind;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    task::JoinSet,
};

pub(crate) const TARGET: &str = "target.test:2222";
pub(crate) const ECHO: &str = "echo.test:7100";

struct Gateway {
    password: Zeroizing<String>,
    target: Account,
    config: Arc<server::Config>,
    routes: JoinSet<()>,
}

impl server::Handler for Gateway {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        Ok(if user == USER && password == self.password.as_str() {
            Auth::Accept
        } else {
            Auth::reject()
        })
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
        if format!("{host}:{port}") != TARGET {
            reply
                .reject(ChannelOpenFailure::AdministrativelyProhibited)
                .await;
            return Ok(());
        }
        reply.accept().await;
        let config = self.config.clone();
        let handler = self
            .target
            .connection(Terminal::Echo(1), Service::with_pauses(None, None));
        self.routes.spawn(async move {
            let (_handle, session) = server::start_stream(config, channel.into_stream(), handler)
                .await
                .unwrap();
            // A rejected host key or Ctrl-D can close the stream abruptly.
            let _ = session.await;
        });
        Ok(())
    }
}

type PendingOpen = (Channel<server::Msg>, server::ChannelOpenHandle);

#[derive(Default)]
pub(super) struct Echoes {
    tasks: JoinSet<()>,
    hold: Option<oneshot::Sender<PendingOpen>>,
}

pub(super) async fn echo(
    echoes: &mut Echoes,
    channel: Channel<server::Msg>,
    host: &str,
    port: u32,
    reply: server::ChannelOpenHandle,
) {
    if format!("{host}:{port}") != ECHO {
        reply
            .reject(ChannelOpenFailure::AdministrativelyProhibited)
            .await;
        return;
    }
    if let Some(hold) = echoes.hold.take() {
        // The test owns the reply. Keep processing the SSH session meanwhile.
        let _ = hold.send((channel, reply));
        return;
    }
    reply.accept().await;
    echoes.tasks.spawn(async move {
        let (mut input, mut output) = tokio::io::split(channel.into_stream());
        let _ = tokio::io::copy(&mut input, &mut output).await;
        let _ = output.shutdown().await;
    });
}

pub(crate) struct DesktopJump {
    pub address: String,
    pub username: &'static str,
    pub password: Zeroizing<String>,
    pub target_password: Zeroizing<String>,
    pub stopped: Receiver<()>,
    target_key: PublicKey,
    contacted: Arc<AtomicBool>,
}

// Both the GPUI test and transport tests use one gateway probe followed by
// one authenticated gateway connection. All target traffic must reuse it.
pub(crate) fn desktop_jump() -> DesktopJump {
    let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    socket.set_nonblocking(true).unwrap();
    let gateway = Arc::new(server::Config {
        keys: vec![key()],
        auth_rejection_time: Duration::ZERO,
        ..Default::default()
    });
    let config = Arc::new(server::Config {
        keys: vec![key()],
        auth_rejection_time: Duration::ZERO,
        ..Default::default()
    });
    let password = secret();
    let target = Account {
        password: secret(),
        public_key: key().public_key().clone(),
        contacted: Arc::default(),
    };
    let (done, stopped) = bounded(1);
    let fixture = DesktopJump {
        address: socket.local_addr().unwrap().to_string(),
        username: USER,
        password: password.clone(),
        target_password: target.password.clone(),
        stopped,
        target_key: config.keys[0].public_key().clone(),
        contacted: target.contacted.clone(),
    };
    spawn_worker(async move {
        let serve = async {
            let listener = TcpListener::from_std(socket).unwrap();
            for _ in 0..2 {
                let (stream, peer) = listener.accept().await.unwrap();
                assert!(peer.ip().is_loopback());
                let handler = Gateway {
                    password: password.clone(),
                    target: target.clone(),
                    config: config.clone(),
                    routes: JoinSet::new(),
                };
                let (_handle, session) = server::start_stream(gateway.clone(), stream, handler)
                    .await
                    .unwrap();
                let _ = session.await;
            }
        };
        tokio::select! {
            _ = done.closed() => {}
            result = timeout(Duration::from_secs(45), serve) => {
                if result.is_ok() {
                    let _ = done.try_send(());
                }
            }
        }
    })
    .unwrap();
    fixture
}

impl DesktopJump {
    async fn login(&self, store: &HostStore) -> Jump {
        let endpoint = Endpoint::parse(&self.address).unwrap();
        let probe = Probe::with_store(endpoint.clone(), store.clone()).unwrap();
        probe
            .prompts
            .recv()
            .await
            .unwrap()
            .decision
            .send(true)
            .unwrap();
        assert!(matches!(
            probe.result.recv().await.unwrap(),
            Ok(Verified::Saved)
        ));
        let login = Login {
            username: self.username.into(),
            credentials: Credentials::Password(self.password.clone()),
        };
        let attempt = LoginAttempt::with_store(endpoint, store.clone(), login).unwrap();
        attempt.events.recv().await.unwrap().unwrap();
        attempt.into_jump().unwrap()
    }

    fn target_login(&self, store: &HostStore, jump: Jump) -> LoginAttempt {
        let login = Login {
            username: self.username.into(),
            credentials: Credentials::Password(self.target_password.clone()),
        };
        LoginAttempt::via_jump(Endpoint::parse(TARGET).unwrap(), store.clone(), login, jump)
            .unwrap()
    }
}

#[tokio::test]
async fn refused_route_and_untrusted_or_changed_target_never_receive_credentials() {
    timeout(Duration::from_secs(15), async {
        let dir = tempfile::tempdir().unwrap();
        let store = HostStore::new(dir.path().to_owned());
        let gateway = desktop_jump();
        let jump = gateway.login(&store).await;
        let probe = |address: &str| {
            Probe::via_jump(
                Endpoint::parse(address).unwrap(),
                store.clone(),
                jump.clone(),
            )
            .unwrap()
        };

        let denied = probe("target.test:2223");
        assert!(matches!(
            denied.result.recv().await.unwrap(),
            Err(Failure::Jump)
        ));
        assert!(denied.prompts.recv().await.is_err());

        let refused = probe(TARGET);
        refused
            .prompts
            .recv()
            .await
            .unwrap()
            .decision
            .send(false)
            .unwrap();
        assert!(matches!(
            refused.result.recv().await.unwrap(),
            Err(Failure::Rejected)
        ));
        let endpoint = Endpoint::parse(TARGET).unwrap();
        assert!(store.load(&endpoint).unwrap().is_none());
        let untrusted = gateway.target_login(&store, jump.clone());
        assert!(matches!(
            untrusted.events.recv().await.unwrap(),
            Err(Failure::Untrusted)
        ));

        let saved = key().public_key().clone();
        store.save(&endpoint, &saved).unwrap();
        let changed = probe(TARGET);
        assert!(changed.prompts.recv().await.is_err());
        assert!(matches!(
            changed.result.recv().await.unwrap(),
            Err(Failure::Changed { .. })
        ));
        let login = gateway.target_login(&store, jump);
        assert!(matches!(
            login.events.recv().await.unwrap(),
            Err(Failure::Changed { .. })
        ));
        assert_eq!(store.load(&endpoint).unwrap(), Some(saved));
        gateway.stopped.recv().await.unwrap();
        assert!(!gateway.contacted.load(Ordering::SeqCst));
    })
    .await
    .expect("jump refusal or target verification stalled");
}

async fn listen(shell: &RemoteShell, destination: &str) -> (Forward, u16) {
    let rule = shell
        .forward(0, Endpoint::parse_destination(destination).unwrap())
        .unwrap();
    let event = rule.events.recv().await.unwrap();
    let ForwardEvent::Listening(port) = event else {
        panic!("could not start local forwarding: {event:?}");
    };
    assert_ne!(port, 0);
    (rule, port)
}

async fn round_trip(socket: &mut TcpStream, payload: &[u8]) {
    socket.write_all(payload).await.unwrap();
    let mut reply = vec![0; payload.len()];
    socket.read_exact(&mut reply).await.unwrap();
    assert_eq!(reply, payload);
}

async fn closed(mut socket: TcpStream) {
    match socket.read(&mut [0]).await {
        Ok(0) => {}
        Err(e)
            if matches!(
                e.kind(),
                ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted
            ) => {}
        other => panic!("expected a closed TCP client, got {other:?}"),
    }
}

async fn rebind(port: u16) {
    TcpListener::bind(("127.0.0.1", port))
        .await
        .expect("forwarding port was not released");
}

#[tokio::test]
async fn jump_target_runs_pty_sftp_and_forwarding_until_shell_disconnects() {
    timeout(Duration::from_secs(20), async {
        let dir = tempfile::tempdir().unwrap();
        let store = HostStore::new(dir.path().to_owned());
        let gateway = desktop_jump();
        let jump = gateway.login(&store).await;
        let endpoint = Endpoint::parse(TARGET).unwrap();
        let probe = Probe::via_jump(endpoint.clone(), store.clone(), jump.clone()).unwrap();
        let prompt = probe.prompts.recv().await.unwrap();
        assert_eq!(prompt.fingerprint, fingerprint(&gateway.target_key));
        prompt.decision.send(true).unwrap();
        assert!(matches!(
            probe.result.recv().await.unwrap(),
            Ok(Verified::Saved)
        ));
        assert_eq!(
            store.load(&endpoint).unwrap().as_ref(),
            Some(&gateway.target_key)
        );
        assert!(!gateway.contacted.load(Ordering::SeqCst));

        let attempt = gateway.target_login(&store, jump);
        attempt.events.recv().await.unwrap().unwrap();
        assert!(gateway.contacted.load(Ordering::SeqCst));
        let (shell, events) = attempt.open_shell(80, 24).unwrap();
        assert!(matches!(events.recv().await.unwrap(), ShellEvent::Ready));
        expect_output(&events, "SESSION-1\r\nSIZE-80x24\r\n").await;

        let (rule, port) = listen(&shell, ECHO).await;
        let mut first = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let mut second = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let listing = shell.list("/".into()).unwrap();
        shell.write("跳板".as_bytes());
        let ((), (), (), files) = tokio::join!(
            round_trip(&mut first, b"\x00binary\xff"),
            round_trip(&mut second, "第二路".as_bytes()),
            expect_output(&events, "跳板"),
            listing.recv(),
        );
        assert!(
            files
                .unwrap()
                .unwrap()
                .entries
                .iter()
                .any(|entry| entry.name == "read me.txt")
        );

        rule.stop();
        assert_eq!(rule.events.recv().await.unwrap(), ForwardEvent::Stopped);
        tokio::join!(closed(first), closed(second));
        rebind(port).await;
        shell.write(b"alive");
        expect_output(&events, "alive").await;

        // Retain both UI handles: the shell ending must release the rule itself.
        let (active, port) = listen(&shell, ECHO).await;
        let mut socket = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        round_trip(&mut socket, b"before disconnect").await;
        shell.write(&[4]);
        assert!(matches!(
            events.recv().await.unwrap(),
            ShellEvent::Closed(ShellEnd::Disconnected)
        ));
        closed(socket).await;
        gateway.stopped.recv().await.unwrap();
        rebind(port).await;
        drop(active);
    })
    .await
    .expect("jump shell, concurrent channels or forwarding shutdown stalled");
}

#[tokio::test]
async fn port_conflict_channel_refusal_and_dropping_a_rule_leave_shell_usable() {
    timeout(Duration::from_secs(15), async {
        let dir = tempfile::tempdir().unwrap();
        let server = Fixture::new(&dir, &key()).await;
        server.trust();
        let (shell, events, session) = server.shell(Terminal::Echo(2), Service::Disabled).await;
        assert!(matches!(events.recv().await.unwrap(), ShellEvent::Ready));
        expect_output(&events, "SESSION-2\r\nSIZE-80x25\r\n").await;

        let occupied = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = occupied.local_addr().unwrap().port();
        let conflict = shell
            .forward(port, Endpoint::parse_destination(ECHO).unwrap())
            .unwrap();
        assert_eq!(
            conflict.events.recv().await.unwrap(),
            ForwardEvent::Failed(ForwardError::InUse)
        );
        drop(occupied);
        rebind(port).await;

        let (denied, port) = listen(&shell, "other.test:7100").await;
        let socket = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        assert_eq!(
            denied.events.recv().await.unwrap(),
            ForwardEvent::Failed(ForwardError::Denied)
        );
        closed(socket).await;
        denied.stop();
        assert_eq!(denied.events.recv().await.unwrap(), ForwardEvent::Stopped);
        rebind(port).await;

        let (rule, port) = listen(&shell, ECHO).await;
        let mut socket = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        round_trip(&mut socket, b"still working").await;
        let stopped = rule.events.clone();
        drop(rule);
        assert_eq!(stopped.recv().await.unwrap(), ForwardEvent::Stopped);
        closed(socket).await;
        rebind(port).await;

        shell.write(b"still here");
        expect_output(&events, "still here").await;
        drop(shell);
        let _ = session.await;
    })
    .await
    .expect("forwarding conflict, channel refusal or cleanup stalled");
}

#[tokio::test]
async fn stopping_pending_forward_closes_late_confirmation_and_preserves_shell() {
    timeout(Duration::from_secs(15), async {
        let dir = tempfile::tempdir().unwrap();
        let server = Fixture::new(&dir, &key()).await;
        server.trust();
        let mut handler = server
            .account
            .connection(Terminal::Echo(2), Service::Disabled);
        let (hold, pending) = oneshot::channel();
        handler.echoes.hold = Some(hold);
        let (shell, events, session) = server.shell_with(handler).await;
        assert!(matches!(events.recv().await.unwrap(), ShellEvent::Ready));
        expect_output(&events, "SESSION-2\r\nSIZE-80x25\r\n").await;

        let (rule, port) = listen(&shell, ECHO).await;
        let socket = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let (mut channel, reply) = pending.await.expect("missing direct-tcpip request");
        rule.stop();
        closed(socket).await;
        rebind(port).await;

        // Hold the confirmation beyond the 500 ms cleanup window, measured
        // from actual socket teardown, not from the initial connect attempt.
        shell.write(b"pending");
        expect_output(&events, "pending").await;
        tokio::time::sleep(Duration::from_millis(650)).await;
        reply.accept().await;
        let message = timeout(Duration::from_secs(3), channel.wait())
            .await
            .expect("late SSH channel remained open");
        assert!(matches!(message, Some(russh::ChannelMsg::Close)));
        assert_eq!(rule.events.recv().await.unwrap(), ForwardEvent::Stopped);

        shell.write(b"after close");
        expect_output(&events, "after close").await;
        drop(shell);
        let _ = session.await;
    })
    .await
    .expect("stopping a pending forward stalled");
}
