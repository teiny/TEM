use std::io::{Read, Write};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result};
use async_channel::{Receiver, Sender};
use portable_pty::{CommandBuilder, PtySize, native_pty_system};

pub(crate) enum Output {
    Data(Vec<u8>),
    Exit(String),
}

pub(crate) struct Session {
    input: Sender<Vec<u8>>,
    resize: mpsc::Sender<PtySize>,
    output: Sender<Output>,
    done: mpsc::Receiver<()>,
}

fn size(cols: u16, rows: u16) -> PtySize {
    PtySize {
        cols: cols.clamp(1, i16::MAX as u16),
        rows: rows.clamp(1, i16::MAX as u16),
        ..PtySize::default()
    }
}

#[cfg(windows)]
fn shell() -> Result<CommandBuilder> {
    let root = std::env::var_os("SystemRoot").context("SystemRoot is missing")?;
    let path =
        std::path::PathBuf::from(root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let mut command = CommandBuilder::new(path);
    command.args(["-NoLogo", "-NoProfile"]);
    Ok(command)
}

#[cfg(not(windows))]
fn shell() -> Result<CommandBuilder> {
    let mut command = CommandBuilder::new_default_prog();
    command.env("TERM", "xterm-256color");
    Ok(command)
}

impl Session {
    pub fn spawn(cols: u16, rows: u16) -> Result<(Self, Receiver<Output>)> {
        let pair = native_pty_system().openpty(size(cols, rows))?;
        let mut reader = pair.master.try_clone_reader()?;
        let mut writer = pair.master.take_writer()?;
        let mut child = pair
            .slave
            .spawn_command(shell()?)
            .context("starting shell")?;
        drop(pair.slave);

        let (input, writes) = async_channel::bounded::<Vec<u8>>(256);
        let (resize, sizes) = mpsc::channel();
        let (output, events) = async_channel::bounded(64);
        let (finished, done) = mpsc::channel();
        let session = Self {
            input: input.clone(),
            resize,
            output: output.clone(),
            done,
        };

        // Keep both pipes serviced independently. Closing ConPTY may wait for
        // pending output to drain, even when the window is already gone.
        let data = output.clone();
        let read_thread = thread::spawn(move || {
            let mut buf = [0; 16 * 1024];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if !data.is_closed() {
                            let _ = data.send_blocking(Output::Data(buf[..n].to_vec()));
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
        });
        let write_thread = thread::spawn(move || {
            while let Ok(bytes) = writes.recv_blocking() {
                if writes.is_closed() || writer.write_all(&bytes).is_err() {
                    break;
                }
            }
        });

        thread::spawn(move || {
            let result = loop {
                match child.try_wait() {
                    Ok(Some(status)) => break status.to_string(),
                    Err(e) => break e.to_string(),
                    Ok(None) => {}
                }
                if input.is_closed() || output.is_closed() || read_thread.is_finished() {
                    break String::from("Terminal I/O closed");
                }
                match sizes.recv_timeout(Duration::from_millis(50)) {
                    Ok(request) => {
                        let latest = sizes.try_iter().last().unwrap_or(request);
                        if let Err(error) = pair.master.resize(latest) {
                            break error.to_string();
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break String::from("Closed"),
                }
            };
            input.close();
            if matches!(child.try_wait(), Ok(None)) {
                let _ = child.kill();
                let _ = child.wait();
            }
            drop(pair.master);
            let _ = write_thread.join();
            let _ = read_thread.join();
            let _ = output.send_blocking(Output::Exit(result));
            let _ = finished.send(());
        });
        Ok((session, events))
    }

    pub fn write(&self, bytes: &[u8]) {
        // Do not silently skip characters and then execute a truncated command.
        if !bytes.is_empty() && self.input.try_send(bytes.to_vec()).is_err() {
            self.input.close();
        }
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        let _ = self.resize.send(size(cols, rows));
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.input.close();
        self.output.close();
        let _ = self.done.recv_timeout(Duration::from_secs(2));
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    #[ignore = "requires a local Windows PowerShell and ConPTY"]
    fn powershell_round_trip() {
        let (session, events) = Session::spawn(80, 24).unwrap();
        for cols in 60..=190 {
            session.resize(cols, 24);
        }
        session.resize(113, 31);
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut output = Vec::new();
        let mut sent = false;
        loop {
            assert!(Instant::now() < deadline, "PowerShell timed out");
            match events.try_recv() {
                Ok(Output::Data(bytes)) => {
                    let start = output.len().saturating_sub(3);
                    output.extend(bytes);
                    // ConPTY asks for the inherited cursor position before startup.
                    if output[start..].windows(4).any(|w| w == b"\x1b[6n") {
                        session.write(b"\x1b[1;1R");
                    }
                    if !sent && output.windows(3).any(|w| w == b"PS ") {
                        session.write(
                            "Write-Output ('TEM:'+'中'+'文:'+[Console]::WindowWidth); exit 0\r"
                                .as_bytes(),
                        );
                        sent = true;
                    }
                }
                Ok(Output::Exit(status)) => {
                    assert_eq!(status, "Success");
                    break;
                }
                Err(async_channel::TryRecvError::Empty) => thread::sleep(Duration::from_millis(10)),
                Err(async_channel::TryRecvError::Closed) => panic!("PTY closed without status"),
            }
        }
        // The command echo alone cannot produce this contiguous string.
        assert!(String::from_utf8_lossy(&output).contains("TEM:中文:113"));
    }
}
