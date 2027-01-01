# TEM 1.1.1

[English](#english) · [简体中文](#简体中文)

## English

TEM 1.1.1 introduces desktop packages for Linux and macOS. Both packages run without installing Rust.

| Asset | Target systems | Installation |
| --- | --- | --- |
| `TEM-1.1.1-linux-amd64.deb` | Ubuntu Desktop 24.04 LTS and 26.04 LTS on x86-64 (amd64), with Vulkan support | Run `sudo apt install ./TEM-1.1.1-linux-amd64.deb`, then open **TEM** from the applications menu. Uninstall with `sudo apt remove tem`. |
| `TEM-1.1.1-macos-universal.dmg` | macOS 15 and 26 on Apple Silicon and Intel, and macOS 27 on Apple Silicon | Open the disk image and drag **TEM.app** to **Applications**. |
| Source code (ZIP or TAR.GZ) | GitHub archive for the `v1.1.1` tag | Extract the archive to build from source. |

Compare the downloaded package’s SHA-256 hash with the digest shown under **Assets**. Use `sha256sum <file>` on Linux or `shasum -a 256 <file>` on macOS.

The macOS app has an ad hoc signature, with no Developer ID signature or Apple notarization. If macOS cannot verify the developer, first check the download source and digest. Only if you trust the app, follow [Apple’s instructions for opening it](https://support.apple.com/en-us/102445).

See the [first connection and transfer guide](https://github.com/teiny/TEM/blob/v1.1.1/README.md#first-connection-and-transfer) or download the [TEM 1.1.0 Windows packages](https://github.com/teiny/TEM/releases/tag/v1.1.0).

## 简体中文

TEM 1.1.1 增加了 Linux 和 macOS 桌面发布包，两个包运行时均无需安装 Rust。

| 发布文件 | 目标系统 | 安装方式 |
| --- | --- | --- |
| `TEM-1.1.1-linux-amd64.deb` | Ubuntu Desktop 24.04 LTS 和 26.04 LTS，x86-64（amd64），需支持 Vulkan | 运行 `sudo apt install ./TEM-1.1.1-linux-amd64.deb`，然后从应用菜单打开 **TEM**。用 `sudo apt remove tem` 卸载。 |
| `TEM-1.1.1-macos-universal.dmg` | macOS 15、26 支持 Apple Silicon 和 Intel，macOS 27 支持 Apple Silicon | 打开磁盘映像，将 **TEM.app** 拖入 **应用程序**。 |
| 源码（ZIP 或 TAR.GZ） | GitHub 根据 `v1.1.1` 标签生成的归档 | 解压归档后可自行构建。 |

请将下载文件的 SHA-256 与 **Assets** 中对应附件的摘要核对。Linux 可用 `sha256sum <文件>`，macOS 可用 `shasum -a 256 <文件>`。

macOS 应用仅使用临时签名，未经 Developer ID 签名和 Apple 公证。如果系统提示无法验证开发者，请先核对下载来源和摘要。仅在信任该应用时，按照 [Apple 的说明](https://support.apple.com/zh-cn/102445) 打开。

使用方法请参阅[首次连接与传输指南](https://github.com/teiny/TEM/blob/v1.1.1/README.zh-CN.md#首次连接与传输)。Windows 用户可以下载 [TEM 1.1.0 发布包](https://github.com/teiny/TEM/releases/tag/v1.1.0)。
