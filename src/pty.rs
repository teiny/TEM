use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use async_channel::{Receiver, Sender};
use portable_pty::{CommandBuilder, PtySize, native_pty_system};

use crate::{
    i18n::tr,
    preferences::{self, Settings, Shell},
};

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

pub(crate) fn shell_name() -> String {
    let settings = preferences::current();
    match settings.shell {
        Shell::Default if cfg!(windows) => "Windows PowerShell",
        Shell::Default => "Local shell",
        Shell::PowerShell7 => "PowerShell 7",
        Shell::Cmd => "CMD",
        Shell::Custom => Path::new(&settings.custom_shell)
            .file_stem()
            .and_then(|name| name.to_str())
            .unwrap_or("Shell"),
    }
    .to_owned()
}

#[cfg(windows)]
fn windows_shell(shell: Shell) -> Result<CommandBuilder> {
    let root = std::env::var_os("SystemRoot").context("SystemRoot is missing")?;
    let system = PathBuf::from(root).join("System32");
    let program = match shell {
        Shell::Default => system.join(r"WindowsPowerShell\v1.0\powershell.exe"),
        Shell::Cmd => system.join("cmd.exe"),
        Shell::PowerShell7 => {
            // Resolve before setting the PTY's working directory. Never search
            // the terminal's current folder or relative PATH entries for pwsh.
            let path = std::env::var_os("PATH").unwrap_or_default();
            std::env::var_os("ProgramFiles")
                .map(|p| PathBuf::from(p).join(r"PowerShell\7"))
                .into_iter()
                .chain(std::env::split_paths(&path))
                .filter(|dir| dir.is_absolute())
                .map(|dir| dir.join("pwsh.exe"))
                .find(|exe| exe.is_file())
                .context(tr("未找到 PowerShell 7", "PowerShell 7 was not found"))?
        }
        Shell::Custom => unreachable!(),
    };
    ensure!(
        program.is_absolute() && program.is_file(),
        "{}",
        tr("未找到 Shell 程序", "Shell program was not found")
    );
    let mut command = CommandBuilder::new(program);
    if shell == Shell::Cmd {
        command.arg("/D");
    } else {
        command.args(["-NoLogo", "-NoProfile"]);
    }
    Ok(command)
}

fn custom_shell(program: &Path) -> Result<CommandBuilder> {
    ensure!(
        program.is_absolute() && program.is_file(),
        "{}",
        tr(
            "请选择可执行文件的绝对路径",
            "Choose an absolute path to an executable"
        )
    );
    #[cfg(windows)]
    ensure!(
        program
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe")),
        "{}",
        tr("请选择 .exe 程序", "Select an .exe file")
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        ensure!(
            program.metadata()?.permissions().mode() & 0o111 != 0,
            "{}",
            tr("文件不可执行", "File is not executable")
        );
    }
    Ok(CommandBuilder::new(program))
}

fn shell(settings: &Settings) -> Result<CommandBuilder> {
    let mut command = match settings.shell {
        Shell::Custom => custom_shell(Path::new(&settings.custom_shell))?,
        #[cfg(windows)]
        preset => windows_shell(preset)?,
        #[cfg(not(windows))]
        Shell::Default => CommandBuilder::new_default_prog(),
        #[cfg(not(windows))]
        Shell::PowerShell7 | Shell::Cmd => anyhow::bail!(
            "{}",
            tr(
                "不支持此 Windows Shell",
                "Windows shell unavailable on this system"
            )
        ),
    };
    #[cfg(not(windows))]
    command.env("TERM", "xterm-256color");
    let directory = if settings.directory.is_empty() {
        dirs::home_dir().context(tr("未找到用户主目录", "Home directory unavailable"))?
    } else {
        PathBuf::from(&settings.directory)
    };
    ensure!(
        directory.is_absolute() && directory.is_dir(),
        "{}",
        tr(
            "请选择有效的绝对目录路径",
            "Choose a valid absolute directory path"
        )
    );
    command.cwd(directory);
    Ok(command)
}

pub(crate) fn validate(settings: &Settings) -> Result<()> {
    shell(settings).map(drop)
}

impl Session {
    pub fn spawn(cols: u16, rows: u16) -> Result<(Self, Receiver<Output>)> {
        let hint = tr("Ctrl+, 修改终端设置", "Ctrl+, to edit terminal settings");
        let command = shell(&preferences::current()).context(hint)?;
        let pair = native_pty_system().openpty(size(cols, rows))?;
        let mut reader = pair.master.try_clone_reader()?;
        let mut writer = pair.master.take_writer()?;
        let mut child = pair.slave.spawn_command(command).context(hint)?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn validates_shell_and_directory_without_interpreting_arguments() {
        let program = std::env::current_exe().unwrap();
        let mut settings = Settings {
            shell: Shell::Custom,
            custom_shell: program.to_str().unwrap().to_owned(),
            ..Default::default()
        };
        let command = shell(&settings).unwrap();
        assert_eq!(command.get_argv().as_slice(), [program.as_os_str()]);
        assert_eq!(
            command.get_cwd().unwrap(),
            dirs::home_dir().unwrap().as_os_str()
        );
        settings.directory = ".".into();
        assert!(validate(&settings).is_err());
        settings.directory = settings.custom_shell.clone();
        assert!(validate(&settings).is_err());
        settings.directory.clear();
        settings.custom_shell.push_str(" --help");
        assert!(validate(&settings).is_err());
        let data = tempfile::NamedTempFile::new().unwrap();
        settings.custom_shell = data.path().to_str().unwrap().to_owned();
        assert!(validate(&settings).is_err());
        settings.custom_shell = "shell.exe".into();
        assert!(validate(&settings).is_err());
    }

    #[test]
    #[cfg_attr(windows, ignore = "requires local CMD and ConPTY")]
    fn configured_shell_starts_in_selected_directory() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("TEM test");
        std::fs::create_dir(&path).unwrap();
        std::fs::write(path.join("marker"), b"TEM-CWD-OK\n").unwrap();
        preferences::set_for_test(Settings {
            #[cfg(windows)]
            shell: Shell::Cmd,
            #[cfg(unix)]
            shell: Shell::Custom,
            #[cfg(unix)]
            custom_shell: "/bin/sh".into(),
            directory: path.to_str().unwrap().to_owned(),
            ..Default::default()
        });
        #[cfg(windows)]
        let (name, prompt, script) = ("CMD", ">", "type marker & exit\r");
        #[cfg(unix)]
        let (name, prompt, script) = ("sh", "", "cat marker; exit\n");
        assert_eq!(shell_name(), name);
        let (session, events) = Session::spawn(120, 24).unwrap();
        preferences::set_for_test(Settings::default());
        let output = run(&session, events, prompt, script);
        assert!(output.contains("TEM-CWD-OK"), "{output}");
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires a local Windows PowerShell and ConPTY"]
    fn powershell_round_trip() {
        let (session, events) = Session::spawn(80, 24).unwrap();
        for cols in 60..=190 {
            session.resize(cols, 24);
        }
        session.resize(113, 31);
        let output = run(
            &session,
            events,
            "PS ",
            "Write-Output ('TEM:'+'中'+'文:'+[Console]::WindowWidth); exit 0\r",
        );
        // The command echo alone cannot produce this contiguous string.
        assert!(output.contains("TEM:中文:113"));
    }

    fn run(session: &Session, events: Receiver<Output>, prompt: &str, script: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut output = Vec::new();
        let mut sent = prompt.is_empty();
        if sent {
            session.write(script.as_bytes());
        }
        loop {
            assert!(Instant::now() < deadline, "PTY timed out");
            match events.try_recv() {
                Ok(Output::Data(bytes)) => {
                    let start = output.len().saturating_sub(3);
                    output.extend(bytes);
                    // ConPTY asks for the inherited cursor position before startup.
                    if output[start..].windows(4).any(|w| w == b"\x1b[6n") {
                        session.write(b"\x1b[1;1R");
                    }
                    if !sent && output.windows(prompt.len()).any(|w| w == prompt.as_bytes()) {
                        session.write(script.as_bytes());
                        sent = true;
                    }
                }
                Ok(Output::Exit(status)) => {
                    assert_eq!(status, "Success");
                    return String::from_utf8_lossy(&output).into_owned();
                }
                Err(async_channel::TryRecvError::Empty) => thread::sleep(Duration::from_millis(10)),
                Err(async_channel::TryRecvError::Closed) => panic!("PTY closed without status"),
            }
        }
    }
}
