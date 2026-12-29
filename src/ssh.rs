//! Host identity is checked before any user authentication.
mod auth;
#[cfg(test)]
pub(crate) mod auth_tests;
mod files;
mod forward;
mod jump;
mod shell;
mod store;
#[cfg(test)]
mod tests;
mod transfer;
#[cfg(test)]
mod vim_tests;

use std::{fmt, net::IpAddr, sync::Arc, time::Duration};

#[cfg(test)]
use crate::preferences::network;
use crate::preferences::network::Network;
use anyhow::{Result, ensure};
use async_channel::{Receiver, Sender, bounded};
use russh::{
    Disconnect, client,
    keys::{HashAlg, PublicKey, PublicKeyOrCertificate},
};
use tokio::{net::TcpStream, sync::oneshot, time::timeout};

pub(crate) use auth::{Credentials, Login, LoginAttempt};
pub(crate) use files::{FileError, RemoteListing};
pub(crate) use forward::{Forward, ForwardError, ForwardEvent};
pub(crate) use jump::Jump;
pub(crate) use shell::{RemoteShell, ShellEnd, ShellEvent};
pub(crate) use store::HostStore;
pub(crate) use transfer::{Batch, Direction, TransferError, TransferEvent, valid_name};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Endpoint {
    host: String,
    port: u16,
}

impl Endpoint {
    pub fn parse_destination(input: &str) -> Result<Self> {
        let input = input.trim();
        let explicit = if input.starts_with('[') {
            input.contains("]:")
        } else {
            input.matches(':').count() == 1
        };
        ensure!(explicit, "expected host:port or [IPv6]:port");
        Self::parse(input)
    }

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
    Jump,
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
    // Drop with this SSH transport, even on cancelled key exchange.
    _tunnel: Option<oneshot::Sender<()>>,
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
    jump: Option<&Jump>,
    settings: Network,
) -> Result<Verified, Failure> {
    let (connection, status) = connect(&endpoint, &store, Some(prompts), jump, settings).await?;
    let _ = connection
        .disconnect(Disconnect::ByApplication, "", "")
        .await;
    Ok(status)
}

fn client_config(settings: Network, probe: bool) -> client::Config {
    client::Config {
        inactivity_timeout: probe.then(|| Duration::from_secs(15)),
        keepalive_interval: (!probe && settings.keepalive != 0)
            .then(|| Duration::from_secs(settings.keepalive.into())),
        keepalive_max: settings.max_missed as usize,
        ..Default::default()
    }
}

// Only an identity probe can present a first-use prompt. Login and retries
// require a saved key and check it on the very connection used to authenticate.
async fn connect(
    endpoint: &Endpoint,
    store: &HostStore,
    prompts: Option<Sender<Prompt>>,
    jump: Option<&Jump>,
    settings: Network,
) -> Result<(client::Handle<HostCheck>, Verified), Failure> {
    let trusted = store.load(endpoint).map_err(|_| Failure::Storage)?;
    let known = trusted.is_some();
    let probe = prompts.is_some();
    if !known && !probe {
        return Err(Failure::Untrusted);
    }
    let (accepted, mut key) = oneshot::channel();
    let mut check = HostCheck {
        trusted,
        prompts,
        accepted: Some(accepted),
        _tunnel: None,
    };
    let config = Arc::new(client_config(settings, probe));
    let connect_timeout = Duration::from_secs(settings.connect_timeout.into());
    let limit = Duration::from_secs(if probe { 120 } else { 15 });
    let connection = if let Some(jump) = jump {
        // Resolution belongs to the jump host. Never fall back to local TCP.
        let (socket, guard) = jump.open(endpoint, connect_timeout).await?;
        check._tunnel = Some(guard);
        timeout(limit, client::connect_stream(config, socket, check)).await
    } else {
        let socket = timeout(
            connect_timeout,
            TcpStream::connect((endpoint.host.as_str(), endpoint.port)),
        )
        .await
        .map_err(|_| Failure::Timeout)?
        .map_err(|_| Failure::Connection)?;
        timeout(limit, client::connect_stream(config, socket, check)).await
    }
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
    #[cfg(test)]
    pub fn with_store(endpoint: Endpoint, store: HostStore) -> Result<Self, Failure> {
        Self::start(endpoint, store, None, network::current())
    }

    #[cfg(test)]
    pub fn via_jump(endpoint: Endpoint, store: HostStore, jump: Jump) -> Result<Self, Failure> {
        Self::start(endpoint, store, Some(jump), network::current())
    }

    pub(crate) fn start(
        endpoint: Endpoint,
        store: HostStore,
        jump: Option<Jump>,
        settings: Network,
    ) -> Result<Self, Failure> {
        let (prompts, questions) = bounded(1);
        let (tx, result) = bounded(1);
        spawn_worker(async move {
            let status = tokio::select! {
                biased;
                _ = tx.closed() => return,
                _ = jump::disconnected(jump.as_ref()) => Err(Failure::Jump),
                status = verify(endpoint, store, prompts, jump.as_ref(), settings) => status,
            };
            let _ = tx.try_send(status);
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
    fn forward_destinations_require_unambiguous_nonzero_ports() {
        for (input, normalized) in [
            ("Example.ORG:2222", "example.org:2222"),
            ("127.0.0.1:22", "127.0.0.1:22"),
            ("[::1]:65535", "[::1]:65535"),
        ] {
            assert_eq!(
                Endpoint::parse_destination(input).unwrap().to_string(),
                normalized
            );
        }
        for bad in [
            "example.org",
            "127.0.0.1",
            "[::1]",
            "::1:443",
            ":443",
            "host:0",
            "host:",
            "[::1]:0",
            "host:65536",
            "user@host:22",
        ] {
            assert!(Endpoint::parse_destination(bad).is_err(), "{bad}");
        }
    }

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
