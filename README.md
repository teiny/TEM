<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/tem-on-dark.svg">
    <img src="assets/brand/tem-on-light.svg" width="112" height="112" alt="TEM">
  </picture>
</p>

<p align="center">
  <strong>English</strong> · <a href="README.zh-CN.md" lang="zh-CN">简体中文</a>
</p>

# TEM

TEM is an open-source desktop terminal built with Rust and [GPUI](https://gpui.rs/).
Run commands on a remote host over SSH and transfer files over SFTP in the
same window. You can keep typing in the shell while files transfer.

## Features

| Feature | What you can do in the current preview |
| --- | --- |
| Local terminal | Use Windows PowerShell on Windows or your default shell on macOS and Linux. Type Chinese text, drag to select, and copy and paste. |
| SSH login | Verify the host fingerprint and sign in with a password or private key. TEM blocks connections if the host key differs from the saved key. |
| Host bookmarks | Save, edit and delete connections. Search by name, host or username and reopen a saved connection after restarting TEM. |
| Remote shell | Use Vim in full screen with automatic terminal resizing. After a disconnect, reconnect manually or return to the local shell. |
| Tabs and search | Switch between local terminals and SSH hosts. Each tab keeps its own output, search results and transfer queue. |
| File explorer | Browse local and remote folders in one sidebar. Choose a local drive or folder and refresh each listing independently. |
| SFTP transfers | Upload or download a batch of regular files, track progress and cancel remaining transfers. Choose which files to overwrite, verify uncertain results and retry individual failures. |

Windows is the first release target. CI builds the preview on Windows, macOS and Linux.

## Build and run

Install [rustup](https://rustup.rs/) and the prerequisites for your platform.
Rustup selects the Rust version pinned in [rust-toolchain.toml](rust-toolchain.toml).

- [Windows](https://gpui.rs/docs/platforms/windows/) — Use the MSVC toolchain,
  Visual Studio Build Tools with Desktop development with C++, and a Windows SDK.
  The window requires Direct3D 11.
- [macOS](https://gpui.rs/docs/platforms/macos/) — Install Xcode and select
  its developer tools.
- [Linux](https://gpui.rs/docs/platforms/linux/) — Install the GPUI build
  dependencies. On Ubuntu, run the following commands.

```sh
sudo apt-get update
sudo apt-get install -y build-essential pkg-config libfontconfig-dev \
  libwayland-dev libxkbcommon-dev libxcb1-dev libxkbcommon-x11-dev libvulkan1
```

From the repository root, run `cargo run --locked`. Close the window to exit.
To compile without launching the application, run `cargo build --locked`.

Drag to select output. Use `Ctrl+Shift+C` to copy and `Ctrl+Shift+V` to paste.
`Ctrl+C` interrupts the foreground command when no text is selected. After the
shell exits, the last screen stays visible until you close the window.

## Save a host

In the local terminal, choose the bookmark icon on the activity bar or press
`Ctrl+Shift+B`. Choose **新建** (New), enter a name, host and username, then
choose **保存** (Save). Use **选择私钥** (Choose private key) for key login.
Otherwise TEM prompts for a password when connecting.

Search the list, use ↑ or ↓ to pick a host and press Enter. Confirm the
address with Enter to start host verification. Editing the address clears the
prefilled login details. Use **编辑** (Edit) or **删除** (Delete) on a row
to update or remove it. Deleting a bookmark does not remove the trusted host key.

TEM stores only the name, address, username and optional private key path
in `TEM/bookmarks.json` under the local application data directory.

## Verify an SSH host

Choose **连接到 SSH 主机** (Connect to SSH host) in the title bar or **SSH**
in the status bar. You can also press `Ctrl+Shift+H`. Enter a hostname or
IP address, optionally followed by a port, for example `example.org:2222` or
`[::1]:2222`. The default port is 22. Press Enter to start the handshake.

On first use, compare the full SHA-256 fingerprint with one obtained from
the server administrator through a trusted channel. Choose **信任并保存**
(Trust and save) or press `Ctrl+Enter` only if the fingerprints match.
Choose **拒绝** (Reject) or press `Esc` to leave the host untrusted.

TEM stores one public key per host and port under `TEM/host-keys` in your
local application data directory. It leaves OpenSSH's `known_hosts` untouched.
A changed key blocks the connection. TEM shows both fingerprints and keeps
the original record. Contact the administrator before trying again.

## Log in over SSH

After verifying the host, choose **继续登录** (Continue to login) or press
Enter. Enter your username, then choose a method.

- **密码** (Password) — Enter your SSH account password.
- **私钥** (Private key) — Choose **选择私钥** (Select private key) to open a
  local key file up to 1 MiB. Enter its passphrase, or leave the field empty
  for an unencrypted key.

Use Tab to switch between the username and password or passphrase fields.
Choose **登录** (Log in) or press Enter in the password or passphrase field.
TEM checks the saved host key again before sending each authentication request.
If authentication fails, check the username and method, re-enter the password
or passphrase and try again.
TEM does not save passwords, passphrases or copies of private keys.

## Work in a remote shell

After login, TEM opens an interactive shell on the authenticated connection.
The status bar shows the remote account, host and port. The local session
continues running separately. Choose **断开** (Disconnect) to return to it.

TEM requests an `xterm-256color` terminal and sends updated rows and columns
when you resize the window. In Vim, use Esc to leave insert mode and
`Ctrl+V` for visual block mode. Use `Ctrl+Shift+V` to paste.

If the shell exits or the connection drops, the last remote screen stays
visible and stops accepting input. Choose **返回本地** (Return to local)
to use the local terminal. To authenticate again, choose **重新连接**
(Reconnect) or press `Ctrl+Shift+H`. TEM checks the host key and starts a new
session with an empty terminal. It never replays commands from the previous
session.

## Switch sessions and search output

- Choose **+** in the tab bar or press `Ctrl+Shift+T` to open a local terminal. Connect to another SSH host from there.
- Click a tab or use `Ctrl+Tab` and `Ctrl+Shift+Tab` to cycle forward and backward. Check the account and host in the status bar before typing.
- Press `Ctrl+Shift+F` to find literal text in the active terminal and its scrollback. Search ignores case. Enter and Shift+Enter move between matches. Esc returns focus to the terminal.
- Choose **×** on a tab or press `Ctrl+Shift+W` to close the active tab. Its session and transfers stop. Other tabs keep running. Closing the last tab closes the window.

## Browse local and remote files

Toggle the Explorer with the sidebar button in the title bar, the files
icon on the left, or `Ctrl+Shift+E`. In a narrow window, choose **文件** (Files) in
the status bar. Press `Esc` to dismiss the overlay before typing into the
terminal.

The upper section starts in your home directory. Use the open-folder button
to choose another local folder or drive. The lower section shows the SFTP
working directory after SSH login. Click a directory to enter it, the up
arrow to visit its parent, or the circular arrow to refresh. Click either
section heading to collapse it.

The panel uses a separate SFTP channel on the current SSH connection.
If the server rejects SFTP, limits additional channels or denies access to
a directory, the error appears in the panel and the shell stays available.
Closing the panel releases the channel after any active batch finishes.
Reconnecting starts a fresh remote listing. TEM skips invalid UTF-8 names
and unsafe path components and shows how many were skipped.

## Transfer files over SFTP

Open both the local and remote directories in the Explorer. Click a file
to select it. Use Ctrl-click (Cmd-click on macOS) to toggle individual files
or Shift-click to select a range. Directories and symbolic links are excluded.

- Choose **上传** (Upload) in the local section to send files to the current remote directory.
- Choose **下载** (Download) in the remote section to save files in the current local directory.

TEM processes one batch at a time. The bottom panel shows the destination,
byte counts and status for each file. Click its heading to collapse it and
keep using the terminal. Browsing elsewhere does not change the destination.
Choose **取消传输** (Cancel transfer) to cancel the remaining work.
Completed files stay in place.

### Resolve conflicts and recover interrupted transfers

- **目标已存在** (Target exists) — On the highlighted row, choose **跳过** (Skip) to keep the existing file or **覆盖** (Overwrite) to replace just that file. Overwriting a remote file requires the server's `posix-rename@openssh.com` extension. If it is unavailable, TEM leaves the original in place.
- **待核实** (Needs verification) — If the server's final reply is lost, TEM tries to read back the destination and compare its SHA-256 digest with the bytes transferred. If the result is still uncertain, choose **核实** (Verify) to check again without writing. A matching size alone is insufficient.
- **重试** (Retry) — Once the batch finishes and you have fixed the problem, choose Retry on the failed row. TEM uses the original directories and asks again before overwriting. It does not resend successful files or automatically retry uncertain ones.

TEM writes to a temporary file in the destination directory first. Cancelling
or losing the connection before the final rename leaves the original intact.
An interrupted upload may leave a `.tem-*.part` file on the server.
After a disconnect, use **重新连接** (Reconnect) with the same host, port and
username to keep the queue. Closing the queue or starting a new batch discards
its results.

## Tests

Run `cargo test --locked` for terminal and isolated SSH/SFTP tests. Host
verification and authentication tests use a loopback listener, ephemeral
keys, generated credentials and a temporary store. An in-memory SFTP tree
and an echo shell exercise concurrent directory reads, batch round trips,
overwrite decisions, cancellation, disconnects, lost replies, permission
errors and channel restrictions without requiring an external server.

On a Windows desktop, use the following command to check PowerShell and GPUI.

```sh
cargo test --locked --bin tem -- --ignored --skip vim_over_ssh --test-threads=1
```

For the full-screen editor test, install Vim on PATH or set `TEM_TEST_VIM`
to its executable path. Then run the following command.

```sh
cargo test --locked --bin tem ssh::vim_tests::vim_over_ssh -- --ignored --exact
```

The test runs Vim in a temporary directory behind a loopback SSH connection,
edits a file, resizes the terminal and verifies the saved contents.

## License

TEM is licensed under the [GNU Affero General Public License v3.0](LICENSE).
