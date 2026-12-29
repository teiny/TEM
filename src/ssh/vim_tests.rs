//! Real Vim and a real PTY behind a single-use, loopback-only SSH endpoint.
//! No sshd, interactive system shell, user keys or Vim configuration required.
use super::*;
use crate::screen::{GridSize, Screen};
use portable_pty::{Child, CommandBuilder, PtySize, native_pty_system};
use russh::{
    Channel, ChannelMsg,
    keys::{Algorithm, PrivateKey},
    server,
};
use std::io::{Read, Write};
use tokio::net::TcpListener;
use zeroize::Zeroizing;

struct Server {
    password: Zeroizing<String>,
    opened: Option<oneshot::Sender<Channel<server::Msg>>>,
}

impl server::Handler for Server {
    type Error = russh::Error;

    async fn auth_password(
        &mut self,
        user: &str,
        password: &str,
    ) -> Result<server::Auth, Self::Error> {
        Ok(
            if user == "tem-test" && password == self.password.as_str() {
                server::Auth::Accept
            } else {
                server::Auth::reject()
            },
        )
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<server::Msg>,
        reply: server::ChannelOpenHandle,
        _: &mut server::Session,
    ) -> Result<(), Self::Error> {
        assert!(self.opened.take().unwrap().send(channel).is_ok());
        reply.accept().await;
        Ok(())
    }
}

// A failed assertion or timeout must also reap the editor.
struct Editor(Box<dyn Child + Send + Sync>);

impl Drop for Editor {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

const INITIAL: GridSize = GridSize { cols: 80, rows: 24 };
const RESIZED: GridSize = GridSize {
    cols: 107,
    rows: 32,
};

fn size(cols: u32, rows: u32) -> PtySize {
    PtySize {
        cols: cols.try_into().unwrap(),
        rows: rows.try_into().unwrap(),
        ..PtySize::default()
    }
}

async fn serve_vim(
    mut channel: Channel<server::Msg>,
    handle: server::Handle,
    dir: &std::path::Path,
) {
    let Some(ChannelMsg::RequestPty {
        term,
        col_width,
        row_height,
        ..
    }) = channel.wait().await
    else {
        panic!("expected SSH PTY request");
    };
    assert_eq!(term, "xterm-256color");
    assert_eq!((col_width, row_height), (80, 24));
    let pair = native_pty_system()
        .openpty(size(col_width, row_height))
        .unwrap();
    handle.channel_success(channel.id()).await.unwrap();
    assert!(matches!(
        channel.wait().await,
        Some(ChannelMsg::RequestShell { .. })
    ));
    let mut command =
        CommandBuilder::new(std::env::var_os("TEM_TEST_VIM").unwrap_or_else(|| "vim".into()));
    command.cwd(dir);
    command.env("TERM", term);
    command.env_remove("COLUMNS");
    command.env_remove("LINES");
    command.args([
        "-N",
        "-u",
        "NONE",
        "-U",
        "NONE",
        "-i",
        "NONE",
        "--noplugin",
        "-n",
        "-X",
        "-Z",
        "-c",
        "set laststatus=2 statusline=TEM-%{&columns}x%{&lines}",
        "edit.txt",
    ]);
    let mut input = pair.master.take_writer().unwrap();
    let mut output = pair.master.try_clone_reader().unwrap();
    let mut editor = Editor(pair.slave.spawn_command(command).expect("cannot start Vim"));
    drop(pair.slave);
    let (tx, rx) = async_channel::unbounded();
    let reader = tokio::task::spawn_blocking(move || {
        let mut buf = [0; 8192];
        while let Ok(n) = output.read(&mut buf) {
            if n == 0 || tx.try_send(buf[..n].to_vec()).is_err() {
                break;
            }
        }
    });
    handle.channel_success(channel.id()).await.unwrap();
    let mut poll = tokio::time::interval(Duration::from_millis(20));
    let status = loop {
        tokio::select! {
            _ = poll.tick() => {
                if let Some(status) = editor.0.try_wait().unwrap() { break status; }
            }
            Ok(data) = rx.recv() => channel.data_bytes(data).await.unwrap(),
            msg = channel.wait() => match msg {
                Some(ChannelMsg::Data { data }) => input.write_all(&data).unwrap(),
                Some(ChannelMsg::WindowChange { col_width, row_height, .. }) => {
                    assert_eq!((col_width, row_height), (107, 32));
                    pair.master.resize(size(col_width, row_height)).unwrap();
                    let applied = pair.master.get_size().unwrap();
                    assert_eq!((applied.cols, applied.rows), (RESIZED.cols, RESIZED.rows));
                }
                None | Some(ChannelMsg::Close | ChannelMsg::Eof) => panic!("SSH closed before Vim exited"),
                _ => {}
            },
        }
    };
    drop(input);
    drop(pair.master);
    reader.await.unwrap();
    while let Ok(data) = rx.try_recv() {
        channel.data_bytes(data).await.unwrap();
    }
    assert!(status.success(), "Vim exited with {status}");
    channel.exit_status(status.exit_code()).await.unwrap();
    channel.eof().await.unwrap();
    channel.close().await.unwrap();
}

async fn edit(shell: RemoteShell, events: Receiver<ShellEvent>) {
    let mut screen = Screen::new(INITIAL);
    assert!(matches!(events.recv().await, Ok(ShellEvent::Ready)));
    let mut stage = 0;
    let mut redrawn = false;
    loop {
        // Git for Windows Vim can stay blocked reading input after ConPTY
        // has resized. Exercise Vim's normal-mode redraw once if idle. Unix
        // must repaint on the resize alone. Never set Vim's rows or columns.
        let redraw = cfg!(windows) && stage == 2 && !redrawn;
        let wait = if redraw {
            Duration::from_millis(500)
        } else {
            Duration::from_secs(8)
        };
        let event = match timeout(wait, events.recv()).await {
            Ok(event) => event.unwrap(),
            Err(_) if redraw => {
                println!("Requesting a Vim redraw after ConPTY resize");
                redrawn = true;
                shell.write(b"\x0c");
                continue;
            }
            Err(_) => panic!("Vim stopped responding at stage {stage}"),
        };
        let bytes = match event {
            ShellEvent::Data(data) => data,
            ShellEvent::Closed(ShellEnd::Exited(0)) => break,
            _ => panic!("unexpected SSH event during Vim stage {stage}"),
        };
        let reply = screen.feed(&bytes);
        if !reply.is_empty() {
            shell.write(&reply);
        }
        let page: String = screen
            .term
            .grid()
            .display_iter()
            .map(|cell| cell.c)
            .collect();
        match stage {
            0 if page.contains("TEM-80x24") => {
                #[cfg(unix)]
                assert!(
                    screen
                        .term
                        .mode()
                        .contains(alacritty_terminal::term::TermMode::ALT_SCREEN)
                );
                println!("Vim reported 80x24");
                // Echoed insert text can arrive before Vim has consumed Esc.
                // Wait for a computed marker that cannot match the command echo.
                shell.write(b"iSSH-VIM\x1b:echo 'TEM-' . 'NORMAL'\r");
                stage = 1;
            }
            1 if page.contains("SSH-VIM") && page.contains("TEM-NORMAL") => {
                screen.term.resize(RESIZED);
                shell.resize(RESIZED.cols, RESIZED.rows);
                stage = 2;
            }
            2 if page.contains("TEM-107x32") && page.contains("SSH-VIM") => {
                println!("Vim preserved edited text and reported 107x32");
                shell.write(b"A!\x1b:wq\r");
                stage = 3;
            }
            _ => {}
        }
    }
    assert_eq!(stage, 3);
}

#[tokio::test]
#[ignore = "requires Vim on PATH or TEM_TEST_VIM"]
async fn vim_over_ssh() {
    timeout(Duration::from_secs(30), async {
        let dir = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = Endpoint::parse(&listener.local_addr().unwrap().to_string()).unwrap();
        let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
        let store = HostStore::new(dir.path().join("hosts"));
        store.save(&endpoint, key.public_key()).unwrap();
        let password = Zeroizing::new(rand::random::<u128>().to_string());
        let login = Login {
            username: "tem-test".into(),
            credentials: Credentials::Password(password.clone()),
        };
        let attempt = LoginAttempt::with_store(endpoint, store, login).unwrap();
        let (stream, _) = listener.accept().await.unwrap();
        drop(listener);
        let (opened, channel) = oneshot::channel();
        let server = Server {
            password,
            opened: Some(opened),
        };
        let config = server::Config {
            keys: vec![key],
            ..Default::default()
        };
        let session = server::run_stream(Arc::new(config), stream, server)
            .await
            .unwrap();
        attempt.events.recv().await.unwrap().unwrap();
        let (shell, events) = attempt.open_shell(INITIAL.cols, INITIAL.rows).unwrap();
        let bridge = serve_vim(channel.await.unwrap(), session.handle(), dir.path());
        tokio::join!(bridge, edit(shell, events));
        let _ = session.await;
        let saved = std::fs::read_to_string(dir.path().join("edit.txt")).unwrap();
        assert_eq!(saved.trim_end(), "SSH-VIM!");
        dir.close().unwrap();
    })
    .await
    .expect("real Vim SSH round trip timed out");
}
