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

## Quick setup for portable mode

Close TEM, create a folder named `.tem` next to `tem.exe`, then open `tem.exe` again.

```text
TEM/
├── tem.exe
└── .tem/
```

TEM detects the folder at startup and uses it as the profile. Move `tem.exe` and
`.tem` together to take your configuration with you.

## Features

| Feature | What you can do in TEM 1.1 |
| --- | --- |
| Local terminal | Open Windows PowerShell from Welcome. Type Chinese text, drag to select, and copy and paste. |
| SSH login | Search open tabs and saved bookmarks, or enter `ssh://user@host:port` in the address bar to connect or create a bookmark. Verify the host fingerprint and sign in with a password or private key. TEM blocks connections if the host key differs from the saved key. |
| Jump host | Reach a destination through one SSH jump host. Verify each host and sign in separately, then use the shell and SFTP as usual. |
| Local port forwarding | Forward local TCP ports through the current SSH session. View listeners or stop individual forwards from the status bar. |
| Host bookmarks | Organize hosts in nested groups and connect with a single or double click. Automatically log in to a jump host and destination. Set the bell, timeout, keepalives, panel after login and SFTP starting folder per bookmark. |
| Credentials and migration | Import Electerm hosts and groups, remember logins in an optional vault, merge bookmark JSON or move your full profile between devices using an encrypted `.tem` backup. Logs stay on the original device. |
| Remote shell | Use Vim in full screen with automatic terminal resizing. After a disconnect, reconnect manually or return to the local shell. |
| Tabs and split panes | Split a tab into up to eight panes. Run local shells or SSH sessions with separate search results and transfer queues. Optionally restore your layout at startup. |
| File explorer | Browse local and remote folders in one sidebar. Select highlighted rows and right-click to act on the selection. Double-click remote files to download, preview or edit them. |
| SFTP transfers | Drag and drop to upload, or transfer files and folders in batches, including nested and empty folders. Track progress by relative path, resolve conflicts, verify results and retry individual files. |
| Settings | Search 43 settings in English or Chinese. Terminal colors follow the interface theme by default, or you can choose a fixed scheme. Adjust fonts, paste protection, SSH keepalives and vault locking. |
| Portable profiles | TEM automatically uses `.tem` beside the executable. In standard mode, choose a parent folder for `.tem` in Settings. |

## Windows downloads

TEM 1.1.0 supports Windows 11 x64 with Windows PowerShell 5.1 and Direct3D 11. Both Windows packages run without Rust.

| Download | How to use it |
| --- | --- |
| [Windows installer (.msi)](https://github.com/teiny/TEM/releases/download/v1.1.0/TEM-1.1.0-x64.msi) | Install for the current user, then open **TEM** from Start. Uninstall from **Settings → Apps → Installed apps**. |
| [Windows portable (.zip)](https://github.com/teiny/TEM/releases/download/v1.1.0/TEM-1.1.0-windows-x64-portable.zip) | Extract the ZIP, keeping the included `.tem` folder next to `tem.exe`, and open `tem.exe`. |
| [Source code (.zip)](https://github.com/teiny/TEM/archive/refs/tags/v1.1.0.zip) | Extract GitHub's archive for the `v1.1.0` tag to build TEM locally. |

The Windows binaries are unsigned. Use `Get-FileHash -Algorithm SHA256 <file>` and compare the result with the SHA-256 digest shown next to the file on the [GitHub release page](https://github.com/teiny/TEM/releases/tag/v1.1.0).
TEM normally uses `%LOCALAPPDATA%\TEM\.tem` for bookmarks, the credential vault, trusted host keys and settings. To use a different folder, see [Choose a profile directory](#choose-a-profile-directory).

### Build the Windows packages

Install the Windows build tools below and run these commands in PowerShell at the repository root.
The MSI, portable ZIP and third-party notices go to `target/installer`.

```powershell
cargo fetch --locked --target x86_64-pc-windows-msvc
cargo build --release --locked
./packaging/windows/notices.ps1
./packaging/windows/build-msi.ps1
./packaging/windows/build-portable.ps1
```

## Linux and macOS packages for 1.1.1

The [releases page](https://github.com/teiny/TEM/releases) lists published packages. The 1.1.1 release targets the following desktop systems. Neither package requires Rust to run.

| Package | Target systems | How to install |
| --- | --- | --- |
| `TEM-1.1.1-linux-amd64.deb` | Ubuntu Desktop 24.04 LTS and 26.04 LTS, x86-64 (amd64), with Vulkan support | In the download directory, run `sudo apt install ./TEM-1.1.1-linux-amd64.deb`, then open **TEM** from the applications menu. Uninstall with `sudo apt remove tem`. |
| `TEM-1.1.1-macos-universal.dmg` | macOS 15 and 26 on Apple Silicon and Intel, and macOS 27 on Apple Silicon | Open the disk image, drag **TEM.app** to **Applications**, then open it from Applications. |

Compare the downloaded package’s SHA-256 hash with the digest shown under **Assets** on the release page. Use `sha256sum <file>` on Linux or `shasum -a 256 <file>` on macOS.

**macOS first launch.** The 1.1.1 app has an ad hoc signature. It has no Developer ID signature or Apple notarization. If macOS blocks the first launch because it cannot verify the developer, check the source and digest first. Only if you trust the app, go to **System Settings → Privacy & Security → Open Anyway**. See [Apple’s guidance](https://support.apple.com/en-us/102445).

The [packaging workflow](.github/workflows/packages.yml) shows the build commands and produces test packages. For macOS distribution, the [DMG build script](packaging/macos/build-dmg.sh) accepts `TEM_MACOS_SIGNING_IDENTITY` and `TEM_MACOS_NOTARY_PROFILE` for Developer ID signing and Apple notarization.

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

TEM opens the Welcome page on first launch. Press `Ctrl+Shift+T` to open a local
terminal or enter an SSH address in the address bar at the top.
Drag to select output. Use `Ctrl+Shift+C` to copy and `Ctrl+Shift+V` to paste.
`Ctrl+C` interrupts the foreground command when no text is selected. After the
local shell exits, the last screen stays visible until you close its pane.

### Choose a profile directory

Open **Settings → General → Profile Directory** to see which folder TEM is
using. When TEM detects `.tem` next to the executable, this setting shows the
fixed portable profile path.

In standard mode, click **Choose Parent Folder…** and select the folder that will
contain `.tem`. For example, choose `D:\TEM Data` to use `D:\TEM Data\.tem`.
TEM creates the `.tem` folder if needed and uses it after restart. **Use
Automatic** clears the saved directory choice.

Without a portable profile beside the executable, TEM checks
`--profile-dir <parent-folder>` first, then the saved selection, then the
platform default. For example, run `./tem.exe --profile-dir "D:\TEM Data"` in
PowerShell. Relative arguments are resolved from the launch working directory.
The Windows default is `%LOCALAPPDATA%\TEM\.tem`.
The selected directory holds settings, saved layouts, bookmarks, trusted host
keys and the credential vault. Existing configuration files stay where they
were. After relocating a profile, reselect any private keys, custom shell or
working directory whose absolute path has changed.

## Settings

Click the gear at the bottom of the activity bar or press `Ctrl+,`. If the shortcut
is intercepted, use `Ctrl+Shift+,`. In narrow windows the gear moves to the status bar. Search in English
or Chinese, filter by category, or choose **Modified** to review changes. A blue
line marks each modified setting. Changes save automatically to `settings.json`.
Reset one setting, a category or all settings. Press `Esc` to close the Settings tab.

- **Display Language** — System is the default. TEM uses Simplified Chinese for Chinese locales and English otherwise. Choose a language in **Settings → General → Display Language**.
- **Profile Directory** — View the active `.tem` path. In standard mode, choose its parent folder for the next launch.
- **On Startup** — By default, TEM opens the Welcome page without starting a shell. You can start with a local terminal alone or with the bookmarks panel beside it.
- **Restore Previous Session** — Off by default. Enable this to save the layout of up to 32 terminal tabs and 64 panes in total on normal exit. The saved layout takes precedence at startup. When a pane gains focus, TEM tries to reconnect only if its bookmark is unchanged. Host verification and authentication still apply. TEM leaves out one-off SSH connections, commands, output and transfers.
- **Default Local Shell** — Windows offers Windows PowerShell (default), PowerShell 7 if installed, and CMD. macOS and Linux use the system shell by default. On any platform, choose a custom executable without arguments.
- **Starting Directory** — Use your home folder (default) or select a folder. The shell and directory apply to new local terminals and split panes. Existing sessions keep running.
- **Confirm Before Exit** — By default, TEM asks before quitting if any pane has an active SSH connection or transfer. Choose Always or Never to change this. Closing an individual pane still ends its session immediately.
- **When the Last Tab Closes** — Open a new terminal (default), show Welcome, or exit TEM using the exit confirmation policy.

### Appearance

In **Settings → Appearance**, choose Dark (default), Light or System. Terminal colors
default to **Follow Theme**, which uses **VS Code Dark** with a dark interface and
**GitHub Light** with a light interface. To keep a fixed scheme, select either
one directly or choose **One Dark**, **Dracula** or **Solarized Dark**.
TEM maps **VS Code Dark** saved by older versions to **Follow Theme**. To keep
the dark terminal with a light interface, select **VS Code Dark** again.

- **Terminal font** — Open **Choose Font…** to search all installed families. Windows also matches localized names, such as `Sarasa Mono SC` and `等距更纱黑体 SC`. **Monospace only** is an optional width check. Turn it off if your font is missing. If there are no matches, enter the full family name and press Enter to try loading it.
- **Preview and apply** — Click a row or use ↑ and ↓ to preview. Double-click, press Enter, or click **Apply** to save. Esc returns to your previous settings search without saving. TEM places variable-width characters on a fixed grid and falls back to the platform default if a saved font is unavailable.
- **Size and line height** — Choose a size of 10–36 logical pixels and a line height of 100–200% of that size. The defaults are 16 and 130%.
- **Cursor** — The default cursor is a bar that blinks only in the focused terminal. You can disable blinking or choose a block or underline.
- **Zoom and opacity** — Interface zoom scales both the workspace and terminal from 80% to 200%. Window opacity ranges from 50% to 100% (fully opaque) and depends on system compositor support.

### Input & Scrolling

**Settings → Input & Scrolling** applies to local and SSH terminals.

- **Copy and right-click** — Turn on **Copy on Selection** to copy when you release the mouse. Right-click opens a menu by default. You can instead paste or pass the click to the terminal program. Programs such as Vim and tmux receive mouse events when requested. Hold Shift to select text or use the local right-click action.
- **Paste shortcuts** — By default, `Ctrl+V` pastes only in local terminals. You can set it to always paste or pass through to the program. `Ctrl+Shift+V` always pastes.
- **Paste protection** — Multiline text prompts for preview and confirmation by default. You can instead paste directly, which may run commands, or combine lines into one. TEM also asks before pasting more than 5,000 characters. Set the threshold to 500–100,000 characters or disable this warning separately. If both warnings apply, you see one prompt. Cancelling sends nothing.
- **Scrolling and bell** — Each terminal keeps 10,000 scrollback lines by default. Choose 1,000–100,000 lines. Lowering the limit discards older output. Wheel speed ranges from 1 to 10 lines per step and defaults to 3. The bell is off by default. Choose a system sound or a visual flash.

### SSH & Bookmarks

- **Connection and keepalives** — New TCP connections and jump channels time out after 10 seconds by default (range 1–120). New idle sessions send keepalives every 10 seconds and allow 3 consecutive missed replies. Choose an interval of 1–300 seconds or set it to 0 to disable keepalives. The missed reply limit ranges from 1 to 30.
- **Titles and sidebar** — SSH tabs show the bookmark name by default. You can choose the host, `user@host` or a combined title instead. Bookmark and combined titles fall back to `user@host` without a bookmark name. Login keeps the sidebar layout by default. Choose to open SFTP or collapse the sidebar automatically.
- **Hide host addresses** — Mask hosts in the address bar, bookmark list, tabs and status bar. When you click the address bar, TEM leaves hidden addresses out of the input field. Addresses remain visible as you type, edit bookmarks or verify host keys. Terminal output and exported files may also contain them. Check before sharing.

## Connect using the SSH address bar

From Welcome or a terminal, click the address bar at the top or press `Ctrl+Alt+L` (also `⌘L` on macOS).
Once connected, the bar shows the active pane's SSH address, such as `ssh://alice@example.org:2222`.
When the title bar is hidden, the shortcut opens the address bar over the workspace.

- **Search** — Type a keyword to see matching tabs and bookmarks as you type. Click a result or use ↑ and ↓, then Enter. A tab result switches to that tab. A bookmark result uses the selected profile and opens a tab once the remote shell is ready.
- **Enter an address** — You can omit `ssh://`, the username or the port. Examples include `alice@example.org`, `example.org:2222` and `ssh://alice@[2001:db8::1]:22`. The default port is 22. TEM rejects passwords, paths, query strings and protocols other than SSH.
- **Connect** — Press Enter with an SSH address to start connecting. TEM opens a new tab once the remote shell is ready. If the connection fails or you cancel, the current tab stays in place. To connect within the current local terminal pane, open the address bar using `Ctrl+Shift+H`, then enter the address. If exactly one bookmark matches the host, port and username, TEM uses it to connect. Otherwise, sign in manually. Verify the fingerprint on first use. Press Esc to cancel editing or close the connection dialog.
- **Create a bookmark** — After entering an address or while connected to SSH, click the bookmark icon at the right of the address bar. While editing, you can also press `Tab` to select the bookmark button, then `Enter`. Review the prefilled connection details, fill in any missing fields and choose **Save**. If the full configuration matches an existing bookmark, TEM opens it for editing.

## First connection and transfer

1. If TEM opens in Chinese, press `Ctrl+,` and choose **通用 (General) → 界面语言 (Display Language) → English**. Press Esc to return.
2. In the address bar, enter the server address and press Enter. Compare the full fingerprint with the one provided by your administrator before choosing **Trust and Save**.
3. Enter your username if needed, then use a password or select a private key. Choose **Log In**. Check the account and host in the status bar.
4. Press `Ctrl+Shift+E`. Choose a writable destination in the remote section of the Explorer. Select a small test file in the local section and choose **Upload**. When it finishes, download it into a different local folder and compare the contents.

## Manage host bookmarks

From Welcome or a terminal, press `Ctrl+Shift+B` or click the bookmark icon in
the activity bar to open the host tree. In a wide window, keep the sidebar open
as you work in the terminal. Use the files and bookmark icons in the activity
bar to switch panels or collapse the sidebar.

- **Create** — Click **+** to add a bookmark. Enter a name, host and username, choose password or private key login and click **Save**. Use the folder icon with a **+** to create a group. Enter `Beijing/Production` to create two levels at once.
- **Find and connect** — Separate keywords with spaces, for example `Beijing admin`, to search across groups, names, addresses and usernames. A single click connects by default. Set **Settings → SSH & Bookmarks → Open bookmarks** to **Double click** to select with one click. In either mode, use ↑ and ↓ and press Enter to connect. TEM opens the session in a new tab after the shell is ready. Existing sessions and transfers keep running.
- **Organize** — Click **…** on a row or right-click it to duplicate a bookmark, edit, move or delete an item. Press `F2` to edit the selection. Drag a bookmark or group onto another group to move it, or onto **ALL HOSTS** to return it to the top level. Only empty groups can be deleted.

Choose **Via Jump Host** in a bookmark to specify the address, username and login
method for one SSH jump host. Set **SFTP folder** to an absolute remote path
such as `/srv/app` to start there in the Explorer without running shell commands.

Expand the terminal parameters in the bookmark editor to set the bell, connection
timeout, keepalive interval, number of consecutive missed replies allowed and
panel after login. Each option inherits the global setting by default. For example,
you can extend the timeout for one host and let the remaining options follow
future changes to global settings. Saved changes apply to new connections.
Existing sessions keep their current settings.

Opening a bookmark starts verification immediately. For trusted hosts, TEM
logs in with a matching credential from the unlocked vault or an unencrypted
local private key. On a jump route it connects to the destination as soon
as the jump login succeeds. Check each new host's fingerprint before choosing
**Trust and Save**. A changed host key blocks the connection. If a password
or passphrase is missing, enter it when prompted. You can retry a failed login manually.

TEM stores bookmarks in `bookmarks.json` inside the active `.tem` profile
directory. Deleting a bookmark leaves the trusted host key in place.

### Remember login credentials

Saving is off by default. Choose **Vault** in the sidebar to create or unlock
`credentials.temvault` in the active profile with a master password of at least
12 characters.
When connecting from a bookmark, choose **Save to Vault** to store a password
or key passphrase after successful authentication. Keep the vault unlocked
to use the matching credential automatically the next time you open the bookmark.

Jump hosts and destinations have separate entries. A match requires the same host,
account, authentication method, key path and route. Identical profiles can share a credential.
To use a different credential or manage a saved one, right-click the bookmark and
choose **Log In Manually…**. This skips automatic filling and submission for this
connection. Use **Fill from Vault** or **Forget** on the corresponding login screen.
The vault locks after 30 minutes of inactivity in TEM. Existing sessions stay connected.
In **Settings → SSH & Bookmarks**, choose 5, 15 or 60 minutes instead or disable automatic locking.
Choose **Lock Vault** or quit TEM to lock it immediately.
Keep your master password safe. TEM cannot recover it.

### Import and export

Choose **Import** at the bottom of the sidebar. Select a TEM bookmarks JSON or Electerm
JSON file, preview the merge and click **Confirm Import**. TEM imports SSH
bookmarks, nested groups and supported single-hop routes from Electerm.
It skips connections with proxies,
multiple hops, missing usernames or unsupported protocols. It ignores passwords,
private keys and commands in Electerm files.

Choose **Export** and pick one of the following options. Both require a new filename.

- **Full encrypted export** — Unlock an existing vault first. Set a separate backup password and choose **Export Encrypted…** to save a `.tem` file. It contains bookmarks, groups, connection settings, saved credentials, trusted host keys, app settings and the last saved terminal layout. Logs, terminal output, transfer records, caches and temporary files are excluded. Only external key paths are included by default. Choose **Include Keys…** to add specific private key files referenced by bookmarks, up to 1 MiB each.
- **Bookmarks Only · Unencrypted JSON** — Choose **Import** on another device to merge these bookmarks. Check host addresses, usernames and key paths before sharing. This file excludes passwords, passphrases and key contents.

The vault and the full export use Argon2id and AES-256-GCM independently of the
OS account. The payload limit before encryption is 64 MiB. Keep the backup
password safe. Transfers are offline, with no online sync.

### Restore a .tem backup on another device

> **Restoring overwrites this device's TEM profile.** Back it up first. The
> restore replaces bookmarks, groups, connection settings, the vault, SSH host
> trust, TEM-managed private keys, app settings and the saved layout. It removes local entries missing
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

Backups in v1 format restore the language and reset other settings to their defaults.
The v2 format includes settings and the saved layout. Older releases may reject
new fields, so restore with the same version of TEM or a newer one.
If a shell or folder is unavailable, TEM falls back to local defaults.
A custom executable path is kept for reference only. Select the program again
on this device before using it.

The next encrypted export automatically includes TEM-managed keys referenced
by bookmarks. External keys still require explicit selection. Restore leaves
local logs, terminal output, transfer records, caches and temporary files alone.

## Verify an SSH host

Choose **Connect to SSH Host** on the Welcome page or click **SSH** in the
status bar to focus the address bar. Enter a hostname or IP address, optionally
followed by a port, as in `example.org:2222` or `[::1]:2222`. The default port
is 22. Press Enter to start the handshake.

On first use, compare the full SHA-256 fingerprint with one obtained from
the server administrator through a trusted channel. Choose **Trust and Save** or press `Ctrl+Enter` only if the fingerprints match.
Choose **Reject** or press `Esc` to leave the host untrusted.

TEM stores one public key per host and port in the `host-keys` folder of the
active profile. OpenSSH continues to use its own `known_hosts` file.
A changed key blocks the connection. TEM shows both fingerprints and keeps
the original record. Contact the administrator before trying again.

## Log in over SSH

When connecting directly from the address bar, the login form appears after
host verification. Enter your username if needed, then choose a method.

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

1. In the address bar, enter the destination, such as `app.internal:2222`, and press `Ctrl+J`.
2. Enter the jump host, such as `gateway.example.org:22`. Verify its fingerprint, then choose **Continue to Login** and sign in. TEM uses the jump host to forward the connection.
3. TEM starts verification for the destination you entered. Check its fingerprint separately and sign in with the destination credentials.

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
By default, the status bar shows the remote account, host and port. The local session
continues running separately. Choose **Disconnect** to return to it.

TEM requests an `xterm-256color` terminal and sends updated rows and columns
when you resize the window or pane. In remote Vim, use Esc to leave insert mode.
With the default settings, `Ctrl+V` enters visual block mode and `Ctrl+Shift+V` pastes.

If the shell exits or the connection drops, the last remote screen stays
visible and stops accepting input. Choose **Local Terminal**
to use the local terminal. To authenticate again, choose **Reconnect** or press `Ctrl+Shift+H`. TEM checks the host key and starts a new
session with an empty terminal. It never replays commands from the previous
session.

## Use tabs, split panes and search

Choose **+** in the tab bar or press `Ctrl+Shift+T` to open a new tab. Click a tab
or use `Ctrl+Tab` and `Ctrl+Shift+Tab` to cycle forward and backward.

To see two terminals at once, use **Split Right** (`Ctrl+Shift+D`) or
**Split Down** (`Ctrl+Shift+S`) at the far right of the tab bar. TEM opens and focuses a new local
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

The upper section shows local files. Use the open-folder button to choose another
folder or drive. After SSH login, the lower section shows remote files.
Double-click a directory to enter it. Use the up arrow to visit its parent or
the circular arrow to refresh. Click either section heading to collapse or expand it.

Use **Settings → Files & SFTP** to customize both listings.

- **Starting folders** — The local view starts in Home. Choose Downloads or a custom folder instead. TEM falls back to Home if the folder is unavailable. A bookmark's remote folder takes precedence over the global setting, which defaults to the login folder. Choose Root, paste an absolute path or click **Set as default remote folder** in the remote section.
- **Visibility and refresh** — TEM shows hidden files by default and refreshes when you switch tabs or panes, reopen the panel or expand a section. You can hide those files or switch to manual refresh. Folder transfers still include hidden items.
- **Columns and sorting** — Name and size are visible by default. Hide size or add modification time (UTC) and permissions. Keep file size units on Auto or select B, KB, MB or GB, with 1,024 units per step. Sort by name (ascending by default), size or modification time in either direction. Folders always come first. Refresh to apply visibility and sorting changes.

The panel uses a separate SFTP channel on the current SSH connection.
If the server rejects SFTP, limits additional channels or denies access to
a directory, the error appears in the panel and the shell stays available.
Closing the panel releases the channel after any active batch finishes.
Reconnecting starts a fresh remote listing. TEM skips invalid UTF-8 names
and unsafe path components and shows how many were skipped.

### Double-click a remote file

Double-clicking downloads the file to the current local folder by default.
Under **Settings → Files & SFTP → Double-click remote files**, choose **Open** for
a read-only preview in TEM or **Edit** to change a temporary copy in a text editor.
Both actions support UTF-8 text up to 2 MiB.

TEM uses Notepad on Windows and TextEdit on macOS. Linux requires one of
`gnome-text-editor`, `gedit`, `kate` or `mousepad` in `/usr/bin`.
Save the copy, then choose **Send back** in the transfer queue. TEM still asks
before replacing the remote original. Closing the queue deletes the temporary
copy and discards any changes you have yet to send back.

## Transfer files and folders over SFTP

Open both the local and remote directories in the Explorer. Single-click a file
or folder to select it. The row background shows the selection. Ctrl-click
(Cmd-click on macOS) toggles individual items and Shift-click selects a range.
Right-click a highlighted row to act on the whole selection. Right-click a
different row to select that item and open its menu. The menu also lets you
open one selected folder or use the configured preview or edit action on one remote file.

- Choose **Upload** in the local section or **Upload to Remote Folder** in its menu to send the selection to the current remote directory.
- Choose **Download** in the remote section or **Download to Local Folder** in its menu to save the selection in the current local directory.
- Drag regular files or folders from a single directory in your system file manager onto the open remote section. TEM asks you to confirm the destination by default. To skip this prompt, choose **Upload directly** in **Settings → Files & SFTP → Drag and drop uploads**.

For example, uploading `项目资料` to `/work` puts `项目资料/子目录/data.txt` at
`/work/项目资料/子目录/data.txt`. TEM creates empty folders and merges existing
folders, keeping unrelated contents. It skips symbolic links and special files.
With the default settings, when downloading `Data` and `data` to a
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

By default, TEM asks about each file conflict on upload and download.
In **Settings → Files & SFTP → File conflicts**, choose Skip, Auto rename
(for example, `data (1).txt`) or Overwrite instead.
**Automatic overwrites permanently replace existing files.**

- **File exists** — On the highlighted row, choose **Skip** to keep the existing file or **Overwrite** to replace just that file. Overwriting a remote file requires the server's `posix-rename@openssh.com` extension. If it is unavailable, TEM leaves the original in place.
- **Needs verification** — If the server's final reply is lost, TEM tries to read back the destination and compare its SHA-256 digest with the bytes transferred. If the result is still uncertain, choose **Verify** to check again without writing. A matching size alone is insufficient.
- **Retry** — Once the batch finishes and you have fixed the problem, choose Retry on the failed row. TEM uses the original directories and the current file conflict policy. It does not resend successful files or automatically retry uncertain ones.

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

[1.1.1 release notes](RELEASE_NOTES.md#english) · [Contributing](CONTRIBUTING.md#english) · [Report a security issue](SECURITY.md#english)

## License

TEM is licensed under the [GNU Affero General Public License v3.0](LICENSE).
See the [Windows x64 dependency licenses](packaging/windows/THIRD-PARTY.csv) for package names,
versions and declared licenses. The MSI includes the full `THIRD-PARTY-NOTICES.txt` alongside `tem.exe`.
