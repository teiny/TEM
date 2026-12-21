# TEM

TEM is an open-source desktop terminal built with Rust and [GPUI](https://gpui.rs/).

The preview starts a local terminal with Windows PowerShell on Windows and the
default shell on macOS and Linux. Windows is the first release target. CI builds
all three platforms. SSH and SFTP are currently exercised only by isolated tests.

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

## Tests

Run `cargo test --locked` for terminal and isolated SSH/SFTP tests. The SSH
fixture uses an in-memory connection, a temporary host key and an echo-only
shell. It needs no credentials or network listener.
On a Windows desktop, also run the PowerShell and GPUI checks with
`cargo test --locked --bin tem -- --ignored --test-threads=1`.

## License

TEM is licensed under the [GNU Affero General Public License v3.0](LICENSE).
