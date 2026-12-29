//! An authenticated jump host only opens direct-tcpip channels. Each target
//! runs its own key exchange and user authentication on a fresh channel.
use tokio::io::{DuplexStream, copy_bidirectional, duplex};

use super::*;

#[derive(Clone)]
pub(crate) struct Jump {
    requests: Sender<Open>,
}

pub(super) struct Worker {
    requests: Receiver<Open>,
}

struct Open {
    endpoint: Endpoint,
    reply: oneshot::Sender<DuplexStream>,
    cancelled: oneshot::Receiver<()>,
}

pub(super) async fn disconnected(jump: Option<&Jump>) {
    match jump {
        Some(jump) => jump.requests.closed().await,
        None => std::future::pending().await,
    }
}

impl Jump {
    pub(super) fn new() -> (Self, Worker) {
        let (requests, incoming) = bounded(4);
        (Self { requests }, Worker { requests: incoming })
    }

    pub(super) async fn open(
        &self,
        endpoint: &Endpoint,
        limit: Duration,
    ) -> Result<(DuplexStream, oneshot::Sender<()>), Failure> {
        let (reply, response) = oneshot::channel();
        let (guard, cancelled) = oneshot::channel();
        let request = Open {
            endpoint: endpoint.clone(),
            reply,
            cancelled,
        };
        timeout(limit, async {
            self.requests
                .send(request)
                .await
                .map_err(|_| Failure::Jump)?;
            let socket = response.await.map_err(|_| Failure::Jump)?;
            Ok((socket, guard))
        })
        .await
        .map_err(|_| Failure::Timeout)?
    }
}

impl Worker {
    pub(super) async fn run(
        self,
        connection: &mut client::Handle<HostCheck>,
    ) -> Result<(), Failure> {
        loop {
            let request = tokio::select! {
                _ = &mut *connection => return Err(Failure::Jump),
                request = self.requests.recv() => request,
            };
            let Ok(Open {
                endpoint,
                mut reply,
                cancelled,
            }) = request
            else {
                return Ok(());
            };
            if reply.is_closed() {
                continue;
            }
            let open = connection.channel_open_direct_tcpip(
                endpoint.host,
                endpoint.port.into(),
                "127.0.0.1",
                0,
            );
            tokio::pin!(open);
            let channel = tokio::select! {
                biased;
                _ = reply.closed() => {
                    // A late confirmation needs a matching close even if the
                    // target worker that requested this channel has exited.
                    // If it never arrives, discard this single-use route rather
                    // than keep a jump with an untracked channel.
                    if timeout(Duration::from_millis(500), async {
                        if let Ok(channel) = open.await {
                            let _ = channel.close().await;
                        }
                    }).await.is_err() {
                        return Ok(());
                    }
                    continue;
                }
                opened = &mut open => opened,
            };
            // A rejected channel ends only this request. Keep the jump available
            // to retry authentication or verify another target identity.
            let Ok(channel) = channel else { continue };
            let mut tunnel = channel.into_stream();
            let (socket, mut relay) = duplex(64 * 1024);
            if reply.send(socket).is_err() {
                continue;
            }
            // Keep ChannelStream on the jump runtime: its asynchronous close
            // must still run when a cancelled probe tears down its own runtime.
            tokio::spawn(async move {
                tokio::select! {
                    _ = cancelled => {}
                    _ = copy_bidirectional(&mut relay, &mut tunnel) => {}
                }
            });
        }
    }
}
