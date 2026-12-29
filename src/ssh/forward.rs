//! Loopback listeners and their direct-tcpip channels live inside the shell worker.
use std::{
    io,
    net::{Ipv4Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};

use async_channel::{Receiver, Sender, bounded};
use futures_util::{StreamExt, stream::FuturesUnordered};
use russh::{ChannelMsg, ChannelReadHalf, ChannelWriteHalf, client};
use tokio::{
    io::{AsyncWrite, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::{OwnedSemaphorePermit, Semaphore, mpsc, oneshot},
    time::timeout,
};

use super::{Endpoint, HostCheck};

const RULES: usize = 16;
const CLIENTS_PER_RULE: usize = 32;
const CHANNELS: usize = RULES * CLIENTS_PER_RULE;
const EVENTS: usize = 16;
const OPEN_TIMEOUT: Duration = Duration::from_secs(15);
const WRITE_STALL: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub(crate) enum ForwardError {
    Limit,
    InUse,
    Bind,
    Denied,
    Connection,
    Timeout,
}

impl From<io::Error> for ForwardError {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::TimedOut => Self::Timeout,
            _ => Self::Connection,
        }
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub(crate) enum ForwardEvent {
    Listening(u16),
    Failed(ForwardError),
    Stopped,
}

pub(crate) struct Forward {
    pub events: Receiver<ForwardEvent>,
    cancel: Sender<()>,
}

impl Forward {
    pub fn stop(&self) {
        self.cancel.close();
    }
}

impl Drop for Forward {
    fn drop(&mut self) {
        self.stop();
    }
}

pub(super) struct Queue {
    requests: mpsc::Sender<Request>,
    slots: Arc<Semaphore>,
}

pub(super) struct Request {
    port: u16,
    destination: Endpoint,
    events: Sender<ForwardEvent>,
    cancelled: Receiver<()>,
    terminal: ForwardEvent,
    slot: Option<OwnedSemaphorePermit>,
}

impl Queue {
    pub(super) fn new() -> (Self, mpsc::Receiver<Request>) {
        let (requests, rx) = mpsc::channel(RULES);
        let slots = Arc::new(Semaphore::new(RULES));
        (Self { requests, slots }, rx)
    }

    pub(super) fn start(&self, port: u16, destination: Endpoint) -> Result<Forward, ForwardError> {
        let slot = self
            .slots
            .clone()
            .try_acquire_owned()
            .map_err(|_| ForwardError::Limit)?;
        let (events, updates) = bounded(EVENTS);
        let (cancel, cancelled) = bounded(1);
        self.requests
            .try_send(Request {
                port,
                destination,
                events,
                cancelled,
                terminal: ForwardEvent::Stopped,
                slot: Some(slot),
            })
            .map_err(|_| ForwardError::Connection)?;
        Ok(Forward {
            events: updates,
            cancel,
        })
    }
}

impl Drop for Request {
    fn drop(&mut self) {
        // The UI may start a replacement as soon as it reads Stopped.
        self.slot.take();
        // Also report shell teardown, including requests still in the queue.
        let _ = self.events.try_send(self.terminal);
    }
}

pub(super) async fn serve(
    connection: &client::Handle<HostCheck>,
    requests: &mut mpsc::Receiver<Request>,
) {
    // Nested futures borrow the authenticated handle. Dropping this scope
    // synchronously drops all listeners and sockets, even during channel open.
    let (opens, mut incoming) = mpsc::channel::<Open>(CHANNELS);
    let mut channels = FuturesUnordered::new();
    let mut rules = FuturesUnordered::new();
    loop {
        tokio::select! {
            request = requests.recv() => match request {
                Some(rule) => rules.push(rule.run(&opens)),
                None => return,
            },
            _ = rules.next(), if !rules.is_empty() => {}
            Some(open) = incoming.recv() => {
                if channels.len() < CHANNELS {
                    channels.push(open.run(connection));
                } else {
                    // Even a peer that never replies cannot grow this collection.
                    let _ = open.reply.send(Err(ForwardError::Connection));
                }
            }
            _ = channels.next(), if !channels.is_empty() => {}
        }
    }
}

impl Request {
    async fn run(mut self, opens: &mpsc::Sender<Open>) {
        if self.cancelled.is_closed() {
            return;
        }
        let listener = match TcpListener::bind((Ipv4Addr::LOCALHOST, self.port)).await {
            Ok(listener) => listener,
            Err(err) => {
                self.terminal = ForwardEvent::Failed(if err.kind() == io::ErrorKind::AddrInUse {
                    ForwardError::InUse
                } else {
                    ForwardError::Bind
                });
                return;
            }
        };
        let Ok(address) = listener.local_addr() else {
            self.terminal = ForwardEvent::Failed(ForwardError::Bind);
            return;
        };
        let _ = self
            .events
            .try_send(ForwardEvent::Listening(address.port()));
        let mut clients = FuturesUnordered::new();
        loop {
            tokio::select! {
                biased;
                _ = self.cancelled.recv() => break,
                result = clients.next(), if !clients.is_empty() => {
                    // Reserve one slot for the terminal event. Error bursts
                    // must never block the listener or evict its port number.
                    if let Some(Err(error)) = result && self.events.len() < EVENTS - 1 {
                        let _ = self.events.try_send(ForwardEvent::Failed(error));
                    }
                }
                incoming = listener.accept(), if clients.len() < CLIENTS_PER_RULE => {
                    match incoming {
                        Ok((socket, peer)) => clients.push(bridge(
                            opens, &self.destination,
                            Local { socket, finished: false }, peer,
                        )),
                        Err(err) if err.kind() == io::ErrorKind::ConnectionAborted => continue,
                        Err(_) => {
                            self.terminal = ForwardEvent::Failed(ForwardError::Bind);
                            break;
                        }
                    }
                }
            }
        }
        drop(listener);
        drop(clients);
    }
}

struct Local {
    socket: TcpStream,
    finished: bool,
}

impl Drop for Local {
    fn drop(&mut self) {
        // Avoid holding a cancelled listener's port in TIME_WAIT on Windows.
        // Successful copies must instead let TCP deliver all queued bytes.
        if cfg!(windows) && !self.finished {
            let _ = self.socket.set_zero_linger();
        }
    }
}

struct Open {
    destination: Endpoint,
    peer: SocketAddr,
    reply: oneshot::Sender<Result<Active, ForwardError>>,
}

struct Active {
    reader: ChannelReadHalf,
    writer: Arc<ChannelWriteHalf<client::Msg>>,
    _lease: oneshot::Sender<()>,
}

impl Open {
    // The shell owns the SSH request until confirmation. A local timeout or
    // stop drops the receiver, but SSH has no way to cancel an unconfirmed open.
    async fn run(self, connection: &client::Handle<HostCheck>) {
        if self.reply.is_closed() {
            return;
        }
        let result = connection
            .channel_open_direct_tcpip(
                self.destination.host,
                u32::from(self.destination.port),
                self.peer.ip().to_string(),
                u32::from(self.peer.port()),
            )
            .await;
        let channel = match result {
            Ok(channel) => channel,
            Err(error) => {
                let error = match error {
                    russh::Error::ChannelOpenFailure(russh::ChannelOpenFailure::ConnectFailed) => {
                        ForwardError::Connection
                    }
                    russh::Error::ChannelOpenFailure(_) => ForwardError::Denied,
                    _ => ForwardError::Connection,
                };
                let _ = self.reply.send(Err(error));
                return;
            }
        };
        let (reader, writer) = channel.split();
        let writer = Arc::new(writer);
        let (lease, released) = oneshot::channel();
        let active = Active {
            reader,
            writer: writer.clone(),
            _lease: lease,
        };
        // Also covers cancellation between send and the client's first poll.
        let _ = self.reply.send(Ok(active));
        let _ = released.await;
        let _ = writer.close().await;
    }
}

async fn bridge(
    opens: &mpsc::Sender<Open>,
    destination: &Endpoint,
    mut local: Local,
    peer: SocketAddr,
) -> Result<(), ForwardError> {
    let (reply, response) = oneshot::channel();
    opens
        .try_send(Open {
            destination: destination.clone(),
            peer,
            reply,
        })
        .map_err(|_| ForwardError::Connection)?;
    let active = timeout(OPEN_TIMEOUT, response)
        .await
        .map_err(|_| ForwardError::Timeout)?
        .map_err(|_| ForwardError::Connection)??;
    relay(&mut local.socket, active.reader, &active.writer).await?;
    local.finished = true;
    Ok(())
}

async fn write_local(
    writer: &mut (impl AsyncWrite + Unpin),
    mut data: &[u8],
    stall: Duration,
) -> io::Result<()> {
    // A full russh channel queue can stall unrelated channels, including
    // the shell. Reset the deadline on progress, not on a whole packet.
    while !data.is_empty() {
        let n = timeout(stall, writer.write(data)).await??;
        if n == 0 {
            return Err(io::ErrorKind::WriteZero.into());
        }
        data = &data[n..];
    }
    Ok(())
}

async fn relay(
    socket: &mut TcpStream,
    mut reader: ChannelReadHalf,
    writer: &ChannelWriteHalf<client::Msg>,
) -> io::Result<()> {
    let (mut incoming, mut outgoing) = socket.split();
    let upload = async {
        let mut target = writer.make_writer();
        tokio::io::copy(&mut incoming, &mut target).await?;
        target.shutdown().await
    };
    let download = async {
        while let Some(message) = reader.wait().await {
            match message {
                ChannelMsg::Data { data } => write_local(&mut outgoing, &data, WRITE_STALL).await?,
                ChannelMsg::Eof => {
                    outgoing.shutdown().await?;
                    return Ok::<_, io::Error>(Some(reader));
                }
                ChannelMsg::Close => break,
                _ => {}
            }
        }
        Ok(None)
    };
    tokio::pin!(upload, download);
    tokio::select! {
        result = &mut upload => {
            result?;
            let _ = download.await?;
        }
        result = &mut download => {
            // SSH EOF is directional. A full CLOSE, unlike EOF, must also
            // interrupt an idle local reader or a write stalled for credit.
            if let Some(mut reader) = result? {
                tokio::select! {
                    result = upload => result?,
                    _ = async {
                        while let Some(message) = reader.wait().await {
                            if matches!(message, ChannelMsg::Close) { break; }
                        }
                    } => {}
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncReadExt;

    #[test]
    fn session_limit_is_released_when_the_worker_finishes_a_rule() {
        let (queue, mut requests) = Queue::new();
        let start = || queue.start(0, Endpoint::parse_destination("localhost:8080").unwrap());
        let mut rules: Vec<_> = (0..RULES).map(|_| start().unwrap()).collect();
        assert!(matches!(start(), Err(ForwardError::Limit)));
        rules.remove(0).stop();
        drop(requests.try_recv().unwrap());
        assert!(start().is_ok());
    }

    #[tokio::test]
    async fn stalled_local_write_times_out_after_partial_progress() {
        let (mut writer, mut client) = tokio::io::duplex(1);
        let error = write_local(&mut writer, b"ab", Duration::from_millis(10))
            .await
            .unwrap_err();
        assert_eq!(ForwardError::from(error), ForwardError::Timeout);
        assert_eq!(client.read_u8().await.unwrap(), b'a');
    }
}
