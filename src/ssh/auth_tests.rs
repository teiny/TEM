//! Real SSH authentication against a loopback-only server. No shell is provided.
use super::*;
use russh::{
    keys::{Algorithm, PrivateKey, ssh_key::LineEnding},
    server::{self, Auth, PublicKeyOffer, VerifiedPublicKey},
};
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

#[derive(Clone)]
struct Account {
    password: Zeroizing<String>,
    public_key: PublicKey,
    contacted: Arc<AtomicBool>,
}

impl server::Handler for Account {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        self.contacted.store(true, Ordering::SeqCst);
        Ok(if user == USER && password == self.password.as_str() {
            Auth::Accept
        } else {
            Auth::reject()
        })
    }

    async fn auth_publickey_offered(
        &mut self,
        _: &str,
        _: PublicKeyOffer<'_>,
    ) -> Result<Auth, Self::Error> {
        self.contacted.store(true, Ordering::SeqCst);
        Ok(Auth::Accept)
    }

    async fn auth_publickey(
        &mut self,
        user: &str,
        key: VerifiedPublicKey<'_>,
    ) -> Result<Auth, Self::Error> {
        self.contacted.store(true, Ordering::SeqCst);
        Ok(
            if user == USER && key.public_key.key_data() == self.public_key.key_data() {
                Auth::Accept
            } else {
                Auth::reject()
            },
        )
    }
}

// The desktop test drives one identity check and two logins through GPUI.
#[cfg(windows)]
pub(crate) fn desktop_server() -> (String, &'static str, Zeroizing<String>, Receiver<()>) {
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
            for _ in 0..3 {
                let (stream, _) = listener.accept().await.unwrap();
                let session = server::run_stream(config.clone(), stream, account.clone())
                    .await
                    .unwrap();
                let _ = session.await;
            }
        };
        if timeout(Duration::from_secs(20), connections).await.is_ok() {
            let _ = done.try_send(());
        }
    })
    .unwrap();
    (address, USER, password, finished)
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
            let mut session = server::run_stream(Arc::new(config), stream, self.account.clone())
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
