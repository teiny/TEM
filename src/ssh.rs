//! Host identity is checked before any user authentication.
mod auth;
#[cfg(test)]
pub(crate) mod auth_tests;
mod files;
mod shell;
mod store;
#[cfg(test)]
mod tests;
mod transfer;
#[cfg(test)]
mod vim_tests;

use std::{fmt, net::IpAddr, sync::Arc, time::Duration};

use anyhow::{Result, ensure};
use async_channel::{Receiver, Sender, bounded};
use russh::{
    Disconnect, client,
    keys::{HashAlg, PublicKey, PublicKeyOrCertificate},
};
use tokio::{net::TcpStream, sync::oneshot, time::timeout};

pub(crate) use auth::{Credentials, Login, LoginAttempt};
pub(crate) use files::{FileError, RemoteListing};
pub(crate) use shell::{RemoteShell, ShellEnd, ShellEvent};
pub(crate) use store::HostStore;
pub(crate) use transfer::{Batch, Direction, TransferError, TransferEvent};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Endpoint {
    host: String,
    port: u16,
}

impl Endpoint {
    pub fn parse(input: &str) -> Result<Self> {
        let input = input.trim();
        let (host, port) = if let Some(rest) = input.strip_prefix('[') {
            let (ip, tail) = rest
                .split_once(']')
                .ok_or_else(|| anyhow::anyhow!("missing ]"))?;
            let ip = ip.parse::<std::net::Ipv6Addr>()?;
            let port = if tail.is_empty() {
                "22"
            } else {
                tail.strip_prefix(':')
                    .ok_or_else(|| anyhow::anyhow!("expected port"))?
            };
            (ip.to_string(), port)
        } else if let Ok(ip) = input.parse::<IpAddr>() {
            (ip.to_string(), "22")
        } else {
            let (name, port) = input.split_once(':').unwrap_or((input, "22"));
            let name = name.strip_suffix('.').unwrap_or(name);
            ensure!(
                name.len() <= 253
                    && name.split('.').all(|label| {
                        !label.is_empty()
                            && label.len() <= 63
                            && !label.starts_with('-')
                            && !label.ends_with('-')
                            && label
                                .bytes()
                                .all(|c| c.is_ascii_alphanumeric() || c == b'-')
                    }),
                "invalid hostname"
            );
            ensure!(
                !name.bytes().all(|c| c.is_ascii_digit() || c == b'.')
                    || name.parse::<IpAddr>().is_ok(),
                "invalid IP address"
            );
            (name.to_ascii_lowercase(), port)
        };
        ensure!(port.bytes().all(|b| b.is_ascii_digit()), "invalid port");
        let port = port.parse::<u16>()?;
        ensure!(port > 0, "zero port");
        Ok(Self { host, port })
    }
}

impl fmt::Display for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.host.contains(':') {
            write!(f, "[{}]:{}", self.host, self.port)
        } else {
            write!(f, "{}:{}", self.host, self.port)
        }
    }
}

pub(crate) struct Prompt {
    pub algorithm: String,
    pub fingerprint: String,
    pub decision: oneshot::Sender<bool>,
}

#[derive(Debug)]
pub(crate) enum Verified {
    Saved,
    Matched,
}

#[derive(Debug)]
pub(crate) enum Failure {
    Rejected,
    Changed { saved: String, received: String },
    Certificate,
    Storage,
    Untrusted,
    Authentication,
    KeyFile,
    PrivateKey,
    Connection,
    Timeout,
}

impl From<russh::Error> for Failure {
    fn from(_: russh::Error) -> Self {
        Self::Connection
    }
}

fn fingerprint(key: &PublicKey) -> String {
    key.fingerprint(HashAlg::Sha256).to_string()
}

struct HostCheck {
    trusted: Option<PublicKey>,
    prompts: Option<Sender<Prompt>>,
    accepted: Option<oneshot::Sender<PublicKey>>,
}

impl client::Handler for HostCheck {
    type Error = Failure;

    async fn check_server_key(
        &mut self,
        offered: &PublicKeyOrCertificate,
    ) -> Result<bool, Failure> {
        let PublicKeyOrCertificate::PublicKey { key, .. } = offered else {
            // A certificate requires its own CA policy. Never silently pin its subject.
            return Err(Failure::Certificate);
        };
        if let Some(saved) = &self.trusted {
            if saved.key_data() != key.key_data() {
                return Err(Failure::Changed {
                    saved: fingerprint(saved),
                    received: fingerprint(key),
                });
            }
        } else {
            let (decision, answer) = oneshot::channel();
            self.prompts
                .as_ref()
                .ok_or(Failure::Untrusted)?
                .send(Prompt {
                    algorithm: key.algorithm().to_string(),
                    fingerprint: fingerprint(key),
                    decision,
                })
                .await
                .map_err(|_| Failure::Rejected)?;
            if !answer.await.unwrap_or(false) {
                return Err(Failure::Rejected);
            }
            self.trusted = Some(key.clone());
        }
        if let Some(tx) = self.accepted.take() {
            tx.send(key.clone()).map_err(|_| Failure::Rejected)?;
        }
        Ok(true)
    }
}

async fn verify(
    endpoint: Endpoint,
    store: HostStore,
    prompts: Sender<Prompt>,
) -> Result<Verified, Failure> {
    let (connection, status) = connect(&endpoint, &store, Some(prompts)).await?;
    let _ = connection
        .disconnect(Disconnect::ByApplication, "", "")
        .await;
    Ok(status)
}

// Only an identity probe can present a first-use prompt. Login and retries
// require a saved key and check it on the very connection used to authenticate.
async fn connect(
    endpoint: &Endpoint,
    store: &HostStore,
    prompts: Option<Sender<Prompt>>,
) -> Result<(client::Handle<HostCheck>, Verified), Failure> {
    let trusted = store.load(endpoint).map_err(|_| Failure::Storage)?;
    let known = trusted.is_some();
    let probe = prompts.is_some();
    if !known && !probe {
        return Err(Failure::Untrusted);
    }
    let (accepted, mut key) = oneshot::channel();
    let check = HostCheck {
        trusted,
        prompts,
        accepted: Some(accepted),
    };
    let socket = timeout(
        Duration::from_secs(10),
        TcpStream::connect((endpoint.host.as_str(), endpoint.port)),
    )
    .await
    .map_err(|_| Failure::Timeout)?
    .map_err(|_| Failure::Connection)?;
    let config = client::Config {
        inactivity_timeout: probe.then(|| Duration::from_secs(15)),
        // Detect a lost transport without expiring an idle interactive shell.
        keepalive_interval: (!probe).then(|| Duration::from_secs(10)),
        keepalive_max: 3,
        ..Default::default()
    };
    let connection = timeout(
        Duration::from_secs(if probe { 120 } else { 15 }),
        client::connect_stream(Arc::new(config), socket, check),
    )
    .await
    .map_err(|_| Failure::Timeout)??;
    let key = key.try_recv().map_err(|_| Failure::Connection)?;
    let status = if known {
        Verified::Matched
    } else {
        store.save(endpoint, &key).map_err(|_| Failure::Storage)?;
        Verified::Saved
    };
    Ok((connection, status))
}

fn spawn_worker(future: impl Future<Output = ()> + Send + 'static) -> Result<(), Failure> {
    std::thread::Builder::new()
        .name("tem-ssh".into())
        .spawn(move || {
            if let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                runtime.block_on(future);
                runtime.shutdown_timeout(Duration::from_millis(250));
            }
        })
        .map_err(|_| Failure::Connection)?;
    Ok(())
}

pub(crate) struct Probe {
    pub prompts: Receiver<Prompt>,
    pub result: Receiver<Result<Verified, Failure>>,
}

impl Probe {
    pub fn with_store(endpoint: Endpoint, store: HostStore) -> Result<Self, Failure> {
        let (prompts, questions) = bounded(1);
        let (tx, result) = bounded(1);
        spawn_worker(async move {
            tokio::select! {
                biased;
                _ = tx.closed() => (),
                status = verify(endpoint, store, prompts) => { let _ = tx.try_send(status); }
            }
        })?;
        Ok(Self {
            prompts: questions,
            result,
        })
    }
}

#[cfg(test)]
mod endpoint_tests {
    use super::*;
    #[test]
    fn normalize_identity_and_keep_ports_distinct() {
        let endpoint = Endpoint::parse("Example.ORG.").unwrap();
        assert_eq!(endpoint.to_string(), "example.org:22");
        assert_eq!(endpoint, Endpoint::parse("example.org:22").unwrap());
        assert_ne!(endpoint, Endpoint::parse("example.org:2222").unwrap());
        assert_eq!(
            Endpoint::parse("0:0:0:0:0:0:0:1").unwrap().to_string(),
            "[::1]:22"
        );
        assert_eq!(
            Endpoint::parse("[::1]:2222").unwrap().to_string(),
            "[::1]:2222"
        );
        for bad in [
            "",
            "a..b",
            "user@example.org",
            "ssh://example.org",
            "x:0",
            "x:65536",
            "x:+22",
            "a b",
            "[::1]bad",
            "127.0.0.999",
        ] {
            assert!(Endpoint::parse(bad).is_err(), "{bad}");
        }
    }
}
