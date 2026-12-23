//! One interactive session channel on the already authenticated connection.
use std::time::Duration;

use async_channel::{Receiver, Sender, bounded};
use russh::{Channel, ChannelMsg, ChannelReadHalf, client};
use tokio::{sync::watch, time::timeout};

use super::{
    Batch, Endpoint, FileError, Forward, ForwardError, HostCheck, RemoteListing, TransferEvent,
    files, forward,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShellEnd {
    Disconnected,
    Exited(u32),
    PtyDenied,
    ShellDenied,
    Timeout,
}

pub(crate) enum ShellEvent {
    Ready,
    Data(Vec<u8>),
    Closed(ShellEnd),
}

pub(crate) struct RemoteShell {
    input: Sender<Vec<u8>>,
    size: watch::Sender<(u16, u16)>,
    cancel: Sender<()>,
    files: Sender<files::Request>,
    transfers: Sender<files::Transfer>,
    forwards: forward::Queue,
}

impl RemoteShell {
    pub fn write(&self, bytes: &[u8]) {
        // Never execute the remainder of a command after losing a keystroke.
        if !bytes.is_empty() && self.input.try_send(bytes.to_vec()).is_err() {
            self.input.close();
            self.cancel.close();
        }
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        self.size.send_replace((cols, rows));
    }

    pub fn list(
        &self,
        path: String,
    ) -> Result<Receiver<Result<RemoteListing, FileError>>, FileError> {
        let (reply, result) = bounded(1);
        self.files
            .force_send(files::Request::List { path, reply })
            .map_err(|_| FileError::Disconnected)?;
        Ok(result)
    }

    pub fn close_files(&self) {
        let _ = self.files.force_send(files::Request::Close);
    }

    pub fn forward(&self, local_port: u16, destination: Endpoint) -> Result<Forward, ForwardError> {
        self.forwards.start(local_port, destination)
    }

    // Directory navigation replaces stale listings. A transfer must never be
    // replaced by a refresh or by closing the Explorer.
    pub fn transfer(
        &self,
        batch: Batch,
    ) -> Result<(Receiver<TransferEvent>, Sender<()>), FileError> {
        let (events, updates) = bounded(64);
        let (cancel, cancelled) = bounded(1);
        self.transfers
            .try_send(files::Transfer {
                batch,
                events,
                cancelled,
            })
            .map_err(|_| FileError::Disconnected)?;
        Ok((updates, cancel))
    }
}

pub(super) struct ShellRequest {
    input: Receiver<Vec<u8>>,
    size: watch::Receiver<(u16, u16)>,
    cancelled: Receiver<()>,
    events: Sender<ShellEvent>,
    files: Receiver<files::Request>,
    transfers: Receiver<files::Transfer>,
    forwards: tokio::sync::mpsc::Receiver<forward::Request>,
}

impl ShellRequest {
    pub(super) fn new(cols: u16, rows: u16) -> (RemoteShell, Receiver<ShellEvent>, Self) {
        let (input, writes) = bounded(256);
        let (size, sizes) = watch::channel((cols, rows));
        let (cancel, cancelled) = bounded(1);
        let (events, output) = bounded(64);
        let (files, requests) = bounded(1);
        let (transfers, batches) = bounded(1);
        let (forwards, rules) = forward::Queue::new();
        (
            RemoteShell {
                input,
                size,
                cancel,
                files,
                transfers,
                forwards,
            },
            output,
            Self {
                input: writes,
                size: sizes,
                cancelled,
                events,
                files: requests,
                transfers: batches,
                forwards: rules,
            },
        )
    }

    pub(super) async fn run(mut self, connection: &client::Handle<HostCheck>) {
        // The last cancel sender belongs to the UI handle. Its drop also
        // interrupts a pending PTY request or a write stalled by flow control.
        let events = self.events.clone();
        let cancelled = self.cancelled.clone();
        tokio::select! {
            biased;
            _ = events.closed() => {}
            _ = cancelled.recv() => {
                let _ = events.try_send(ShellEvent::Closed(ShellEnd::Disconnected));
            }
            _ = async {
                let end = self.interact(connection).await;
                let _ = events.send(ShellEvent::Closed(end)).await;
            } => {}
        }
    }

    async fn interact(&mut self, connection: &client::Handle<HostCheck>) -> ShellEnd {
        let channel = match timeout(Duration::from_secs(15), self.open(connection)).await {
            Err(_) => return ShellEnd::Timeout,
            Ok(Err(reason)) => return reason,
            Ok(Ok(channel)) => channel,
        };
        if self.events.send(ShellEvent::Ready).await.is_err() {
            return ShellEnd::Disconnected;
        }
        // A large paste may exhaust the SSH write window. Keep draining output
        // and forwarding the latest dimensions while waiting for window credit.
        let (reader, writer) = channel.split();
        let input = async {
            while let Ok(data) = self.input.recv().await {
                if writer.data_bytes(data).await.is_err() {
                    break;
                }
            }
        };
        let resize = async {
            while self.size.changed().await.is_ok() {
                let (cols, rows) = *self.size.borrow_and_update();
                if writer
                    .window_change(cols.into(), rows.into(), 0, 0)
                    .await
                    .is_err()
                {
                    break;
                }
            }
        };
        let output = receive(reader, &self.events);
        tokio::pin!(output);
        tokio::select! {
            end = &mut output => return end,
            _ = input => {},
            _ = resize => {},
            _ = files::serve(connection, &self.files, &self.transfers) => {},
            _ = forward::serve(connection, &mut self.forwards) => {},
        }
        // A send can fail after the peer closed the channel but before the
        // reader delivered the queued final data and exit status to the UI.
        timeout(Duration::from_secs(2), output)
            .await
            .unwrap_or(ShellEnd::Disconnected)
    }

    async fn open(
        &mut self,
        connection: &client::Handle<HostCheck>,
    ) -> Result<Channel<client::Msg>, ShellEnd> {
        let mut channel = connection
            .channel_open_session()
            .await
            .map_err(|err| match err {
                russh::Error::ChannelOpenFailure(_) => ShellEnd::ShellDenied,
                _ => ShellEnd::Disconnected,
            })?;
        let (cols, rows) = *self.size.borrow_and_update();
        channel
            .request_pty(true, "xterm-256color", cols.into(), rows.into(), 0, 0, &[])
            .await
            .map_err(|_| ShellEnd::Disconnected)?;
        self.confirm(&mut channel, ShellEnd::PtyDenied).await?;
        channel
            .request_shell(true)
            .await
            .map_err(|_| ShellEnd::Disconnected)?;
        self.confirm(&mut channel, ShellEnd::ShellDenied).await?;
        Ok(channel)
    }

    async fn confirm(
        &self,
        channel: &mut Channel<client::Msg>,
        denied: ShellEnd,
    ) -> Result<(), ShellEnd> {
        while let Some(message) = channel.wait().await {
            match message {
                ChannelMsg::Success => return Ok(()),
                ChannelMsg::Failure => return Err(denied),
                ChannelMsg::Close | ChannelMsg::Eof => break,
                ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. } => {
                    self.events
                        .send(ShellEvent::Data(data.to_vec()))
                        .await
                        .map_err(|_| ShellEnd::Disconnected)?;
                }
                _ => {}
            }
        }
        Err(ShellEnd::Disconnected)
    }
}

async fn receive(mut reader: ChannelReadHalf, events: &Sender<ShellEvent>) -> ShellEnd {
    let mut end = ShellEnd::Disconnected;
    let mut eof = false;
    // SSH exit-status may precede the last bytes or follow EOF. Drain through
    // CHANNEL_CLOSE, but do not wait forever for an optional status after EOF.
    loop {
        let message = if eof {
            timeout(Duration::from_secs(2), reader.wait())
                .await
                .unwrap_or(None)
        } else {
            reader.wait().await
        };
        match message {
            Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. }) => {
                if events.send(ShellEvent::Data(data.to_vec())).await.is_err() {
                    break;
                }
            }
            Some(ChannelMsg::ExitStatus { exit_status }) => end = ShellEnd::Exited(exit_status),
            Some(ChannelMsg::Eof) => eof = true,
            Some(ChannelMsg::Close) | None => break,
            _ => {}
        }
        if eof && matches!(end, ShellEnd::Exited(_)) {
            break;
        }
    }
    end
}
