use super::*;
use russh::{
    keys::{Algorithm, HashAlg, PrivateKey},
    server,
};
use std::{io::ErrorKind, sync::Arc, time::Duration};
use tempfile::TempDir;
use tokio::{net::TcpListener, time::timeout};

#[test]
fn ssh_settings_apply_only_to_interactive_keepalives() {
    let mut settings = Network {
        keepalive: 35,
        max_missed: 7,
        ..Default::default()
    };
    let config = client_config(settings, false);
    assert_eq!(config.keepalive_interval, Some(Duration::from_secs(35)));
    assert_eq!(config.keepalive_max, 7);
    assert_eq!(config.inactivity_timeout, None);
    let probe = client_config(settings, true);
    assert_eq!(probe.keepalive_interval, None);
    assert_eq!(probe.inactivity_timeout, Some(Duration::from_secs(15)));
    settings.keepalive = 0;
    assert_eq!(client_config(settings, false).keepalive_interval, None);
}

#[tokio::test]
async fn probe_and_login_capture_timeout_before_starting_their_workers() {
    // Hold the jump channel open without replying. Each worker must take
    // its timeout from the caller, including a fresh authentication attempt.
    let (jump, _worker) = Jump::new();
    let endpoint = Endpoint::parse("example.test").unwrap();
    let dir = TempDir::new().unwrap();
    let store = HostStore::new(dir.path().to_owned());
    store.save(&endpoint, host_key().public_key()).unwrap();
    let initial = crate::preferences::current();
    let mut changed = initial.clone();
    changed.network.connect_timeout = 1;
    crate::preferences::set_for_test(changed);
    let probe = Probe::via_jump(endpoint.clone(), store.clone(), jump.clone()).unwrap();
    let login = Login {
        username: "tester".into(),
        credentials: Credentials::Password(Default::default()),
    };
    let attempt = LoginAttempt::via_jump(endpoint, store, login, jump).unwrap();
    crate::preferences::set_for_test(initial);
    timeout(Duration::from_secs(5), async {
        assert!(matches!(
            probe.result.recv().await.unwrap(),
            Err(Failure::Timeout)
        ));
        assert!(matches!(
            attempt.events.recv().await.unwrap(),
            Err(Failure::Timeout)
        ));
    })
    .await
    .unwrap();
}

// No authentication methods or shell are provided by this test server.
struct HandshakeOnly;

impl server::Handler for HandshakeOnly {
    type Error = russh::Error;
}

fn host_key() -> PrivateKey {
    PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap()
}

fn fingerprint(key: &PrivateKey) -> String {
    key.public_key().fingerprint(HashAlg::Sha256).to_string()
}

enum Confirmation {
    Answer(bool),
    Dismiss,
    Closed,
    NotExpected,
}

async fn serve_once(listener: &TcpListener, key: &PrivateKey) {
    let (stream, peer) = listener.accept().await.unwrap();
    assert!(peer.ip().is_loopback());
    let config = server::Config {
        keys: vec![key.clone()],
        inactivity_timeout: Some(Duration::from_secs(5)),
        ..Default::default()
    };
    let session = server::run_stream(Arc::new(config), stream, HandshakeOnly)
        .await
        .unwrap();
    // A rejected host key can terminate the stream before SSH DISCONNECT.
    match session.await {
        Ok(()) | Err(russh::Error::Disconnect) => {}
        Err(russh::Error::IO(error)) => assert!(
            matches!(
                error.kind(),
                ErrorKind::UnexpectedEof
                    | ErrorKind::ConnectionReset
                    | ErrorKind::ConnectionAborted
                    | ErrorKind::BrokenPipe
            ),
            "unexpected transport error: {error}"
        ),
        Err(error) => panic!("unexpected server error: {error}"),
    }
}

async fn handshake(
    listener: &TcpListener,
    dir: &TempDir,
    key: &PrivateKey,
    confirmation: Confirmation,
) -> Result<Verified, Failure> {
    let endpoint = Endpoint::parse(&listener.local_addr().unwrap().to_string()).unwrap();
    // A fresh store for each connection makes persistence observable.
    let store = HostStore::new(dir.path().to_path_buf());
    let (sender, prompts) = async_channel::bounded::<Prompt>(1);
    if matches!(confirmation, Confirmation::Closed) {
        prompts.close();
    }

    let respond = async {
        match confirmation {
            Confirmation::Answer(_) | Confirmation::Dismiss => {
                let prompt = prompts.recv().await.expect("missing host key prompt");
                assert_eq!(prompt.algorithm, "ssh-ed25519");
                assert_eq!(prompt.fingerprint, fingerprint(key));
                if let Confirmation::Answer(accept) = confirmation {
                    prompt.decision.send(accept).unwrap();
                }
                // Dismiss drops the decision sender without granting consent.
            }
            Confirmation::Closed | Confirmation::NotExpected => {}
        }
        assert!(prompts.recv().await.is_err(), "unexpected host key prompt");
    };

    timeout(Duration::from_secs(10), async {
        let ((), outcome, ()) = tokio::join!(
            serve_once(listener, key),
            verify(endpoint, store, sender, None, Network::default()),
            respond
        );
        outcome
    })
    .await
    .expect("host verification or connection shutdown timed out")
}

#[tokio::test]
async fn refusal_or_missing_consent_never_saves_a_host_key() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let key = host_key();
    for confirmation in [
        Confirmation::Answer(false),
        Confirmation::Dismiss,
        Confirmation::Closed,
    ] {
        let outcome = handshake(&listener, &dir, &key, confirmation).await;
        assert!(matches!(outcome, Err(Failure::Rejected)), "{outcome:?}");
        assert!(dir.path().read_dir().unwrap().next().is_none());
    }
    dir.close().unwrap();
}

#[tokio::test]
async fn confirmed_host_is_recognized_from_disk_without_another_prompt() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let key = host_key();
    let first = handshake(&listener, &dir, &key, Confirmation::Answer(true)).await;
    assert!(matches!(first, Ok(Verified::Saved)), "{first:?}");
    let next = handshake(&listener, &dir, &key, Confirmation::NotExpected).await;
    assert!(matches!(next, Ok(Verified::Matched)), "{next:?}");
    dir.close().unwrap();
}

#[tokio::test]
async fn changed_key_is_blocked_without_prompt_or_replacement() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let original = host_key();
    let replacement = host_key();

    let first = handshake(&listener, &dir, &original, Confirmation::Answer(true)).await;
    assert!(matches!(first, Ok(Verified::Saved)), "{first:?}");
    let changed = handshake(&listener, &dir, &replacement, Confirmation::NotExpected).await;
    let Err(Failure::Changed { saved, received }) = changed else {
        panic!("expected a changed host key, got {changed:?}");
    };
    assert_eq!(saved, fingerprint(&original));
    assert_eq!(received, fingerprint(&replacement));

    let restored = handshake(&listener, &dir, &original, Confirmation::NotExpected).await;
    assert!(matches!(restored, Ok(Verified::Matched)), "{restored:?}");
    dir.close().unwrap();
}

fn open_probe(listener: &TcpListener, dir: &TempDir) -> Probe {
    let endpoint = Endpoint::parse(&listener.local_addr().unwrap().to_string()).unwrap();
    Probe::with_store(endpoint, HostStore::new(dir.path().to_path_buf())).unwrap()
}

#[tokio::test]
async fn dropping_probe_ignores_late_approval_and_disconnects() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let key = host_key();
    let cancel = async {
        let probe = open_probe(&listener, &dir);
        let prompt = probe.prompts.recv().await.unwrap();
        assert_eq!(prompt.fingerprint, fingerprint(&key));
        // Observe handler shutdown without keeping the result receiver alive.
        let prompts = probe.prompts.clone();
        drop(probe);
        // Cancellation may already have closed the decision channel.
        let _ = prompt.decision.send(true);
        assert!(prompts.recv().await.is_err());
    };

    timeout(Duration::from_secs(10), async {
        tokio::join!(serve_once(&listener, &key), cancel);
    })
    .await
    .expect("dropping a probe left an SSH connection open");
    assert!(dir.path().read_dir().unwrap().next().is_none());
    dir.close().unwrap();
}

#[tokio::test]
async fn probe_saves_then_matches_when_ui_waits_for_prompt_before_result() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let key = host_key();

    timeout(Duration::from_secs(10), async {
        let confirm = async {
            let probe = open_probe(&listener, &dir);
            let prompt = probe.prompts.recv().await.unwrap();
            assert_eq!(prompt.fingerprint, fingerprint(&key));
            prompt.decision.send(true).unwrap();
            let outcome = probe.result.recv().await.unwrap();
            assert!(matches!(outcome, Ok(Verified::Saved)), "{outcome:?}");
        };
        tokio::join!(serve_once(&listener, &key), confirm);

        let reconnect = async {
            let probe = open_probe(&listener, &dir);
            // A known host must close the prompt channel even while the UI
            // has yet to receive the result.
            assert!(probe.prompts.recv().await.is_err());
            let outcome = probe.result.recv().await.unwrap();
            assert!(matches!(outcome, Ok(Verified::Matched)), "{outcome:?}");
        };
        tokio::join!(serve_once(&listener, &key), reconnect);
    })
    .await
    .expect("the probe stalled while reading prompts before results");
    dir.close().unwrap();
}
