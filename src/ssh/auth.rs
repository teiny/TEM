//! One explicit login attempt per connection. Credentials never enter status events.
use std::{fs, io::Read, path::PathBuf};

use russh::keys::{PrivateKey, PrivateKeyWithHashAlg, decode_secret_key};
use zeroize::Zeroizing;

use super::*;

pub(crate) struct Login {
    pub username: String,
    pub credentials: Credentials,
}

pub(crate) enum Credentials {
    Password(Zeroizing<String>),
    PrivateKey {
        path: PathBuf,
        passphrase: Zeroizing<String>,
    },
}

pub(crate) struct LoginAttempt {
    // Dropping the attempt before selecting a role cancels the connection.
    pub events: Receiver<Result<(), Failure>>,
    open: oneshot::Sender<Role>,
    direct: bool,
}

enum Role {
    Shell(shell::ShellRequest),
    Jump(jump::Worker),
}

impl LoginAttempt {
    #[cfg(test)]
    pub fn with_store(endpoint: Endpoint, store: HostStore, login: Login) -> Result<Self, Failure> {
        Self::start(endpoint, store, login, None, network::current())
    }

    #[cfg(test)]
    pub fn via_jump(
        endpoint: Endpoint,
        store: HostStore,
        login: Login,
        jump: Jump,
    ) -> Result<Self, Failure> {
        Self::start(endpoint, store, login, Some(jump), network::current())
    }

    pub(crate) fn start(
        endpoint: Endpoint,
        store: HostStore,
        login: Login,
        jump: Option<Jump>,
        settings: Network,
    ) -> Result<Self, Failure> {
        let (tx, events) = bounded(1);
        let (open, mut requested) = oneshot::channel();
        let direct = jump.is_none();
        // Leave the handshake and authentication budget intact for slow links.
        let limit = Duration::from_secs(35 + u64::from(settings.connect_timeout.max(10)));
        spawn_worker(async move {
            let result = tokio::select! {
                biased;
                _ = tx.closed() => return,
                _ = jump::disconnected(jump.as_ref()) => Err(Failure::Jump),
                result = timeout(limit, authenticate(endpoint, store, login, jump.as_ref(), settings)) => {
                    result.unwrap_or(Err(Failure::Timeout))
                }
            };
            let mut connection = match result {
                Ok(connection) => connection,
                Err(error) => {
                    let _ = tx.try_send(Err(error));
                    return;
                }
            };
            let _ = tx.try_send(Ok(()));
            let request = tokio::select! {
                _ = &mut connection => return,
                request = &mut requested => request.ok(),
                // Selecting a role consumes the login receiver after sending its
                // request. Both wakeups may be ready on the same poll.
                _ = tx.closed() => requested.try_recv().ok(),
            };
            match request {
                Some(Role::Shell(request)) => request.run(&connection).await,
                Some(Role::Jump(worker)) => {
                    if worker.run(&mut connection).await.is_err() {
                        return;
                    }
                }
                None => {}
            }
            // Give the transport a bounded chance to flush SSH_DISCONNECT.
            let _ = timeout(Duration::from_secs(1), async {
                let _ = connection
                    .disconnect(Disconnect::ByApplication, "", "")
                    .await;
                let _ = connection.await;
            })
            .await;
            // The target keeps the jump transport alive through SSH_DISCONNECT.
            drop(jump);
        })?;
        Ok(Self {
            events,
            open,
            direct,
        })
    }

    pub fn into_jump(self) -> Result<Jump, Failure> {
        if !self.direct {
            return Err(Failure::Jump);
        }
        let (jump, worker) = Jump::new();
        self.open
            .send(Role::Jump(worker))
            .map_err(|_| Failure::Jump)?;
        Ok(jump)
    }

    pub fn open_shell(
        self,
        cols: u16,
        rows: u16,
    ) -> Result<(RemoteShell, Receiver<ShellEvent>), Failure> {
        let (shell, events, request) = shell::ShellRequest::new(cols, rows);
        self.open
            .send(Role::Shell(request))
            .map_err(|_| Failure::Connection)?;
        Ok((shell, events))
    }
}

async fn authenticate(
    endpoint: Endpoint,
    store: HostStore,
    login: Login,
    jump: Option<&Jump>,
    settings: Network,
) -> Result<client::Handle<HostCheck>, Failure> {
    // The key must match on this very connection, including on every retry.
    let (mut connection, _) = connect(&endpoint, &store, None, jump, settings).await?;
    let result = match login.credentials {
        Credentials::Password(mut password) => {
            // russh takes an owned String. Move its allocation without cloning.
            connection
                .authenticate_password(login.username, std::mem::take(&mut *password))
                .await?
        }
        Credentials::PrivateKey { path, passphrase } => {
            // File access and passphrase derivation can take time. Keep both
            // off the transport executor so that cancellation can close SSH.
            let key = tokio::task::spawn_blocking(move || read_key(path, passphrase))
                .await
                .map_err(|_| Failure::PrivateKey)??;
            let hash = if key.algorithm().is_rsa() {
                // An absent extension is not permission to use legacy RSA/SHA-1.
                match connection.best_supported_rsa_hash().await? {
                    Some(None) => return Err(Failure::Authentication),
                    Some(hash) => hash,
                    None => Some(HashAlg::Sha256),
                }
            } else {
                None
            };
            let key = PrivateKeyWithHashAlg::new(Arc::new(key), hash);
            connection
                .authenticate_publickey(login.username, key)
                .await?
        }
    };
    if !result.success() {
        return Err(Failure::Authentication);
    }
    Ok(connection)
}

fn read_key(path: PathBuf, passphrase: Zeroizing<String>) -> Result<PrivateKey, Failure> {
    const LIMIT: u64 = 1024 * 1024;
    let meta = fs::metadata(&path).map_err(|_| Failure::KeyFile)?;
    if !meta.is_file() || meta.len() > LIMIT {
        return Err(Failure::KeyFile);
    }
    let mut data = Zeroizing::new(Vec::with_capacity(meta.len() as usize));
    fs::File::open(path)
        .and_then(|file| file.take(LIMIT + 1).read_to_end(&mut data))
        .map_err(|_| Failure::KeyFile)?;
    if data.len() as u64 > LIMIT {
        return Err(Failure::KeyFile);
    }
    let text = std::str::from_utf8(&data).map_err(|_| Failure::PrivateKey)?;
    let password = (!passphrase.is_empty()).then_some(passphrase.as_str());
    decode_secret_key(text, password).map_err(|_| Failure::PrivateKey)
}
