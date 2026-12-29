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
| Jump host | Reach a destination through one SSH jump host. Verify each host and sign in separately, then use the shell and SFTP as usual. |
| Local port forwarding | Forward local TCP ports through the current SSH session. View listeners or stop individual forwards from the status bar. |
| Host bookmarks | Organize hosts in nested groups and click a search result to connect. Automatically log in to a jump host and destination and open a specific SFTP folder. |
| Credentials and migration | Import Electerm hosts and groups, remember logins in an optional vault, merge bookmark JSON or move your full profile between devices using an encrypted `.tem` backup. Logs stay on the original device. |
| Remote shell | Use Vim in full screen with automatic terminal resizing. After a disconnect, reconnect manually or return to the local shell. |
| Tabs and split panes | Split a tab into up to eight panes. Run a local shell or connect over SSH in each pane, with separate search results and transfer queues. |
| File explorer | Browse local and remote folders in one sidebar. Choose a local drive or folder and refresh each listing independently. |
| SFTP transfers | Upload or download files and folders together, including nested and empty folders. Track progress by relative path, confirm overwrites, verify results and retry individual files. |
| Settings | Search in English or Chinese. Choose the language, startup view, local shell and working directory, exit confirmation and last-tab behavior. |

Windows is the first installer target. CI builds the preview on Windows, macOS and Linux.

## Windows installer

The preview targets Windows 11 x64 with Windows PowerShell 5.1 and Direct3D 11.
Run `TEM-0.1.0-x64.msi` to install for the current user, then open **TEM** from Start.
The installer is unsigned. Check the package source and SHA-256 before running it.
The installed app does not need Rust. Uninstall from **Settings → Apps → Installed apps**.
Your bookmarks, credential vault, trusted host keys and settings remain in `%LOCALAPPDATA%\TEM`.

To build the MSI from source, install the Windows build tools below and run these commands
in PowerShell at the repository root. The installer and third-party notices go to `target/installer`.

```powershell
cargo fetch --locked --target x86_64-pc-windows-msvc
cargo build --release --locked
./packaging/windows/notices.ps1
./packaging/windows/build-msi.ps1
```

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
local shell exits, the last screen stays visible until you close its pane.

## Settings

Click the gear at the bottom of the activity bar or press `Ctrl+,`. If the shortcut
is intercepted, use `Ctrl+Shift+,`. In narrow windows the gear moves to the status bar. Search in English
or Chinese, filter by category, or choose **Modified** to review changes. A blue
line marks each modified setting. Changes save automatically to `settings.json`.
Reset one setting, a category or all settings. Press `Esc` to close the Settings tab.

- **Display Language** — Choose Simplified Chinese (default), English or System. System uses Simplified Chinese for Chinese locales and English otherwise. The status bar still switches languages directly.
- **On Startup** — Start with a local terminal (default), the bookmarks panel beside a terminal, or the Welcome page. Welcome opens without starting a shell.
- **Default Local Shell** — Windows offers Windows PowerShell (default), PowerShell 7 if installed, and CMD. macOS and Linux use the system shell by default. On any platform, choose a custom executable without arguments.
- **Starting Directory** — Use your home folder (default) or select a folder. The shell and directory apply to new local terminals and split panes. Existing sessions keep running.
- **Confirm Before Exit** — By default, TEM asks before quitting if any pane has an active SSH connection or transfer. Choose Always or Never to change this. Closing an individual pane still ends its session immediately.
- **When the Last Tab Closes** — Open a new terminal (default), show Welcome, or exit TEM using the exit confirmation policy.

## First connection and transfer

1. Choose **EN** at the bottom right if TEM opens in Chinese. Choose **中文** to switch back.
2. Press `Ctrl+Shift+H`, enter the server address and press Enter. Compare the full fingerprint with the one provided by your administrator before choosing **Trust and Save**.
3. Choose **Continue to Login**, enter your username, then use a password or select a private key. Choose **Log In**. Check the account and host in the status bar.
4. Press `Ctrl+Shift+E`. Choose a writable destination in the remote section of the Explorer. Select a small test file in the local section and choose **Upload**. When it finishes, download it into a different local folder and compare the contents.

## Manage host bookmarks

In a local terminal or SSH session, press `Ctrl+Shift+B` or click the bookmark
icon to open the host tree. In a wide window, keep the sidebar open as you work
in the terminal. Use the files and bookmark icons to switch panels.

- **Create** — Click **+** to add a bookmark. Enter a name, host and username, choose password or private key login and click **Save**. Use the folder icon with a **+** to create a group. Enter `Beijing/Production` to create two levels at once.
- **Find and connect** — Separate keywords with spaces, for example `Beijing admin`, to search across groups, names, addresses and usernames. Click a host or select it with ↑ and ↓ and press Enter. The connection opens in a new tab while your existing SSH session and transfers keep running.
- **Organize** — Click **…** on a row or right-click it to duplicate a bookmark, edit, move or delete an item. Press `F2` to edit the selection. Drag a bookmark or group onto another group to move it, or onto **ALL HOSTS** to return it to the top level. Only empty groups can be deleted.

Choose **Via Jump Host** in a bookmark to specify the address, username and login
method for one SSH jump host. Set **SFTP folder** to an absolute remote path
such as `/srv/app` to start there in the Explorer without running shell commands.

Opening a bookmark starts verification immediately. For trusted hosts, TEM
logs in with a matching credential from the unlocked vault or an unencrypted
local private key. On a jump route it connects to the destination as soon
as the jump login succeeds. Check each new host's fingerprint before choosing
**Trust and Save**. A changed host key blocks the connection. If a password
or passphrase is missing, enter it when prompted. You can retry a failed login manually.

TEM stores bookmarks in `TEM/bookmarks.json` under the local application data
directory. Deleting a bookmark leaves the trusted host key in place.

### Remember login credentials

Saving is off by default. Choose **Vault** in the sidebar to create or unlock
`TEM/credentials.temvault` with a master password of at least 12 characters.
When connecting from a bookmark, choose **Save to Vault** to store a password
or key passphrase after successful authentication. Keep the vault unlocked
to use the matching credential automatically the next time you open the bookmark.

Jump hosts and destinations have separate entries. A match requires the same host,
account, authentication method, key path and route. Identical profiles can share a credential.
To use a different credential or manage a saved one, right-click the bookmark and
choose **Log In Manually…**. This skips automatic filling and submission for this
connection. Use **Fill from Vault** or **Forget** on the corresponding login screen.
Choose **Lock Vault** or quit TEM to lock it.
Keep your master password safe. TEM cannot recover it.

### Import and export

Choose **Import** at the bottom of the sidebar. Select a TEM bookmarks JSON or Electerm
JSON file, preview the merge and click **Confirm Import**. TEM imports SSH
bookmarks, nested groups and supported single-hop routes from Electerm.
It skips connections with proxies,
multiple hops, missing usernames or unsupported protocols. It ignores passwords,
private keys and commands in Electerm files.

Choose **Export** and pick one of the following options. Both require a new filename.

- **Full encrypted export** — Unlock an existing vault first. Set a separate backup password and choose **Export Encrypted…** to save a `.tem` file. It contains bookmarks, groups, connection settings, saved credentials, trusted host keys and app settings. Logs, terminal output, transfer records, caches and temporary files are excluded. Only external key paths are included by default. Choose **Include Keys…** to add specific private key files referenced by bookmarks, up to 1 MiB each.
- **Bookmarks Only · Unencrypted JSON** — Choose **Import** on another device to merge these bookmarks. Check host addresses, usernames and key paths before sharing. This file excludes passwords, passphrases and key contents.

The vault and the full export use Argon2id and AES-256-GCM independently of the
OS account. The payload limit before encryption is 64 MiB. Keep the backup
password safe. Transfers are offline, with no online sync.

### Restore a .tem backup on another device

> **Restoring overwrites this device's TEM profile.** Back it up first. The
> restore replaces bookmarks, groups, connection settings, the vault, SSH host
> trust, TEM-managed private keys and app settings. It removes local entries missing
> from the backup, including the existing vault if the backup has none.
> Use bookmark JSON to merge hosts instead.

1. In **Bookmarks → Import**, choose the `.tem` file and enter the password used
   to export it. Choose **Decrypt and Preview**. Check the source and counts.
   TEM will trust the SSH host keys in the backup. Cancel to leave local data untouched.
2. TEM saves bundled keys in its own `restored-keys` folder and updates both
   destination and jump host references. For a path-only entry, choose the
   corresponding local key if its location changed. Incompatible paths require
   a selection. TEM leaves external key files untouched.
3. If the backup contains a vault, enter and confirm a new master password
   of at least 12 characters. Choose **Overwrite and Restore**. Reopen the
   vault with this new password to use the restored credentials.

Older backups restore the language and reset the other settings to their defaults.
New backups use profile format v2. Restore them with a version of TEM that supports
Settings. If a shell or folder is unavailable, TEM falls back to local defaults.
A custom executable path is kept for reference only. Select the program again
on this device before using it.

The next encrypted export automatically includes TEM-managed keys referenced
by bookmarks. External keys still require explicit selection. Restore leaves
local logs, terminal output, transfer records, caches and temporary files alone.

## Verify an SSH host

Choose **Connect to SSH Host** in the title bar or **SSH**
in the status bar. You can also press `Ctrl+Shift+H`. Enter a hostname or
IP address, optionally followed by a port, for example `example.org:2222` or
`[::1]:2222`. The default port is 22. Press Enter to start the handshake.

On first use, compare the full SHA-256 fingerprint with one obtained from
the server administrator through a trusted channel. Choose **Trust and Save** or press `Ctrl+Enter` only if the fingerprints match.
Choose **Reject** or press `Esc` to leave the host untrusted.

TEM stores one public key per host and port under `TEM/host-keys` in your
local application data directory. It leaves OpenSSH's `known_hosts` untouched.
A changed key blocks the connection. TEM shows both fingerprints and keeps
the original record. Contact the administrator before trying again.

## Log in over SSH

When connecting manually with `Ctrl+Shift+H`, verify the host and choose
**Continue to Login** or press Enter. Enter your username, then choose a method.

- **Password** — Enter your SSH account password.
- **Private Key** — Choose **Choose Key** to open a
  local key file up to 1 MiB. Enter its passphrase, or leave the field empty
  for an unencrypted key.

Use Tab to switch between the username and password or passphrase fields.
Choose **Log In** or press Enter in the password or passphrase field.
TEM checks the saved host key again before sending each authentication request.
If authentication fails, check the username and method, re-enter the password
or passphrase and try again.

## Connect through a jump host

1. In a local terminal, press `Ctrl+Shift+H`. Choose **Via Jump Host**. In the initial address field, `Ctrl+J` switches between this mode and **Direct**.
2. Enter the jump host, for example `gateway.example.org:22`. Verify its fingerprint and log in. TEM does not request a shell on this host.
3. Enter the destination, for example `app.internal:2222`. Check the destination's own fingerprint and log in with its credentials.

The jump host resolves the destination name and must allow SSH `direct-tcpip` channels.
TEM never falls back to a direct connection. Each host can use a different password or private key.
Reconnecting starts with the jump host and checks both host keys again.
If you use the same route often, save the jump host settings in the destination bookmark.

## Forward a local TCP port

1. In a pane connected over SSH, click **Ports** in the status bar or press `Ctrl+Shift+P`.
2. Set **Destination** to a host and port reachable from the final SSH host. For example, `localhost:8080` means port 8080 on that host. Use brackets for IPv6, as in `[::1]:8080`.
3. Enter `18080` as the **Local port**, or leave it blank to pick a free port. Click **Forward Port** or press Enter. Connect your local client to the displayed address, for example `127.0.0.1:18080`.
4. Press Esc to close the panel while forwarding continues. Open it again and click **Stop** to release the port and close its active connections.

**Listening** means the local port is open. The SSH server connects to the destination for each incoming client.
Each SSH session allows up to 16 forwards with 32 active clients per forward. Disconnecting or closing its pane stops that session's forwards.
Reconnecting does not recreate them. TEM currently supports local TCP forwarding on `127.0.0.1` only.

## Work in a remote shell

After login, TEM opens an interactive shell on the authenticated connection.
The status bar shows the remote account, host and port. The local session
continues running separately. Choose **Disconnect** to return to it.

TEM requests an `xterm-256color` terminal and sends updated rows and columns
when you resize the window or pane. In Vim, use Esc to leave insert mode and
`Ctrl+V` for visual block mode. Use `Ctrl+Shift+V` to paste.

If the shell exits or the connection drops, the last remote screen stays
visible and stops accepting input. Choose **Local Terminal**
to use the local terminal. To authenticate again, choose **Reconnect** or press `Ctrl+Shift+H`. TEM checks the host key and starts a new
session with an empty terminal. It never replays commands from the previous
session.

## Use tabs, split panes and search

Choose **+** in the tab bar or press `Ctrl+Shift+T` to open a new tab. Click a tab
or use `Ctrl+Tab` and `Ctrl+Shift+Tab` to cycle forward and backward.

To see two terminals at once, choose **Split Right** (`Ctrl+Shift+D`) or
**Split Down** (`Ctrl+Shift+S`) in the tab bar. TEM opens and focuses a new local
terminal to the right of or below the active pane. Press `Ctrl+Shift+H` there to
start a separate SSH connection. You can split any pane again, up to eight panes
per tab. Drag a divider to resize the panes.

- Click a pane or cycle through panes with `Ctrl+Alt+Left` (previous) and `Ctrl+Alt+Right` (next). The title bar, status bar, Explorer and transfer queue follow the active pane. Check the account and host before typing.
- Press `Ctrl+Shift+F` to find literal text in the active pane and its scrollback. Search ignores case. Enter and Shift+Enter move between matches. Esc returns focus to the terminal.
- Click **×** in a pane's header to close just that pane, or press `Ctrl+Shift+W` to close the active pane. Its session, forwards and transfers stop. Closing the last pane closes the tab.
- Click **×** on a tab to close all its panes. Closing the last tab opens a new terminal by default. Change this in **Settings → General**.

## Browse local and remote files

Click the files icon on the left or press `Ctrl+Shift+E` to toggle the Explorer.
In narrow windows the Explorer and bookmarks open as overlays. When the activity
bar is hidden, use the corresponding icons in the status bar. Press `Esc` to
dismiss the overlay before typing into the terminal.

The upper section starts in your home directory. Use the open-folder button
to choose another local folder or drive. After SSH login, the lower section opens
at the bookmark's starting folder or the default SFTP working directory.
Click a directory to enter it, the up arrow to visit its parent, or the circular
arrow to refresh. Click either
section heading to collapse it.

The panel uses a separate SFTP channel on the current SSH connection.
If the server rejects SFTP, limits additional channels or denies access to
a directory, the error appears in the panel and the shell stays available.
Closing the panel releases the channel after any active batch finishes.
Reconnecting starts a fresh remote listing. TEM skips invalid UTF-8 names
and unsafe path components and shows how many were skipped.

## Transfer files and folders over SFTP

Open both the local and remote directories in the Explorer. Click a file
to select it. **Click a folder name** to open it or **check the box on the right**
to select the entire folder. Ctrl-click (Cmd-click on macOS) toggles individual
items. Shift-click selects a range. You can select files and folders together.

- Choose **Upload** in the local section to send the selection to the current remote directory.
- Choose **Download** in the remote section to save the selection in the current local directory.

For example, uploading `项目资料` to `/work` puts `项目资料/子目录/data.txt` at
`/work/项目资料/子目录/data.txt`. TEM creates empty folders and merges existing
folders, keeping unrelated contents. It asks about each file conflict and
skips symbolic links and special files. When downloading `Data` and `data` to a
case-insensitive file system, TEM reports **Name conflict** on the second item
to keep their contents separate.

Each pane processes one batch at a time. The queue grows as TEM discovers items.
It shows relative paths, byte counts and status. Hover over a row for the full
destination path. **Folder ready** means the destination folder exists.
Check individual file rows for their results. Click the queue heading to collapse it and
keep using the terminal. Browsing elsewhere does not change the destination.
Choose **Cancel** to cancel the remaining work.
Completed files and folders already created stay in place.

Recursive transfers support up to 64 folder levels. TEM reports a limit if the
queue reaches 100,000 entries or exhausts its 32 MiB path tracking budget.
If a folder fails, check permissions or select smaller subfolders separately.
If just one file fails, retry that file.

### Resolve conflicts and recover interrupted transfers

- **File exists** — On the highlighted row, choose **Skip** to keep the existing file or **Overwrite** to replace just that file. Overwriting a remote file requires the server's `posix-rename@openssh.com` extension. If it is unavailable, TEM leaves the original in place.
- **Needs verification** — If the server's final reply is lost, TEM tries to read back the destination and compare its SHA-256 digest with the bytes transferred. If the result is still uncertain, choose **Verify** to check again without writing. A matching size alone is insufficient.
- **Retry** — Once the batch finishes and you have fixed the problem, choose Retry on the failed row. TEM uses the original directories and asks again before overwriting. It does not resend successful files or automatically retry uncertain ones.

TEM writes to a temporary file in the destination directory first. Cancelling
or losing the connection before the final rename leaves the original intact.
An interrupted upload may leave a `.tem-*.part` file on the server.
After a disconnect, use **Reconnect** with the same host, port and
username to keep the queue. Closing the queue or starting a new batch discards
its results.

## Troubleshooting

| Message | What to do |
| --- | --- |
| Authentication failed | Check the username and authentication method. For key login, select the matching private key and use its passphrase. |
| Host Key Changed | Stop and check both fingerprints with the administrator. TEM blocks the connection and keeps the saved key. |
| SFTP is unavailable | The SSH terminal still works. Ask the administrator whether the SFTP subsystem is enabled and another channel is allowed, then refresh the remote file list. |
| Local port in use | Stop the existing forward or leave the local port blank to request a free port. |
| Forwarding refused | Check the SSH server's forwarding policy and destination. A failed forwarded connection leaves the shell and listener available. |

## Tests

Run `cargo test --locked` for terminal and isolated SSH/SFTP tests. Host
verification and authentication tests use a loopback listener, ephemeral
keys, generated credentials and a temporary store. An in-memory SFTP tree
and an echo shell exercise concurrent directory reads, batch round trips,
overwrite decisions, cancellation, disconnects, lost replies, permission
errors and channel restrictions without requiring an external server.
Folder tests cover round trips with empty folders, Chinese names and individual file retries.
Loopback tests also exercise jump host login, concurrent TCP clients, rejected channels and port reuse after shutdown.

On a Windows desktop, use the following command to check PowerShell and GPUI.

```sh
cargo test --locked --bin tem -- --ignored --skip vim_over_ssh --skip installed_desktop_round_trip --test-threads=1
```

For the full-screen editor test, install Vim on PATH or set `TEM_TEST_VIM`
to its executable path. Then run the following command.

```sh
cargo test --locked --bin tem ssh::vim_tests::vim_over_ssh -- --ignored --exact
```

The test runs Vim in a temporary directory behind a loopback SSH connection,
edits a file, resizes the terminal and verifies the saved contents.

## Project resources

[0.1.0 candidate notes](RELEASE_NOTES.md#english) · [Contributing](CONTRIBUTING.md#english) · [Report a security issue](SECURITY.md#english)

## License

TEM is licensed under the [GNU Affero General Public License v3.0](LICENSE).
See the [Windows x64 dependency licenses](packaging/windows/THIRD-PARTY.csv) for package names,
versions and declared licenses. The MSI includes the full `THIRD-PARTY-NOTICES.txt` alongside `tem.exe`.
