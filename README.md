# TEM

TEM is an open-source desktop terminal built with Rust and [GPUI](https://gpui.rs/).

The current preview opens a native window. Local shell sessions, SSH and SFTP
are planned. Windows is the first release target. CI also builds the application
on macOS and Linux.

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

## License

TEM is licensed under the [GNU Affero General Public License v3.0](LICENSE).
