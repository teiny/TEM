# TEM 1.1.0

[English](#english) · [简体中文](#简体中文)

## English

TEM 1.1.0 makes SSH connections easier to start, updates file selection and lets you take your profile with the portable app.

- **SSH address bar** — Search open tabs and saved bookmarks or type an SSH address. The hover hint shows an address example, and the input colors follow the interface theme. TEM opens a new tab once the remote shell is ready. A failed or canceled connection keeps you in the current tab.
- **File explorer** — Selection is shown with highlighted rows. Use the right-click menu to act on the selected local or remote items.
- **Profile directory** — TEM uses `.tem` beside `tem.exe` automatically in portable mode. In standard mode, choose a parent folder under **Settings → General → Profile Directory** or pass it with `--profile-dir`. TEM stores the profile in its `.tem` subfolder. The Windows default is `%LOCALAPPDATA%\TEM\.tem`. Settings and files from previous locations stay in their original folders.
- **Display language** — Change the interface language under **Settings → General → Display Language**.

### Windows downloads

Both packages support Windows 11 x64 with Windows PowerShell 5.1 and Direct3D 11. They run without Rust.

| Asset | Use |
| --- | --- |
| `TEM-1.1.0-x64.msi` | Install for the current user and launch from Start. |
| `TEM-1.1.0-windows-x64-portable.zip` | Extract the ZIP and open `tem.exe` with the included `.tem` folder beside it. |
| Source code (ZIP or TAR.GZ) | Download the archive GitHub generates from the `v1.1.0` tag. |

The Windows binaries are unsigned. Compare your download’s SHA-256 hash with the digest shown next to the file under **Assets**.

Read the [first connection and transfer guide](https://github.com/teiny/TEM/blob/v1.1.0/README.md#first-connection-and-transfer) or the [profile directory guide](https://github.com/teiny/TEM/blob/v1.1.0/README.md#choose-a-profile-directory).

## 简体中文

TEM 1.1.0 简化了 SSH 连接入口和文件选取操作，并支持配置随便携版一起移动。

- **SSH 地址栏** — 可搜索已打开的标签和书签，也可直接输入 SSH 地址。鼠标悬停提示包含地址示例，输入文字颜色跟随界面主题。远程 Shell 就绪后才打开新标签，连接失败或取消时会留在当前标签。
- **资源管理器** — 选中行以背景色标示。通过右键菜单可以操作选中的本地或远程项目。
- **配置目录** — TEM 自动使用 `tem.exe` 旁的 `.tem` 作为固定的便携配置目录。普通模式下，可在 **设置 → 通用 → 配置目录** 或通过启动参数 `--profile-dir` 指定上级目录，TEM 会使用其中的 `.tem`。Windows 默认目录为 `%LOCALAPPDATA%\TEM\.tem`，旧位置中的设置和文件留在原处。
- **界面语言** — 在 **设置 → 通用 → 界面语言** 切换。

### Windows 下载

安装版和便携版支持 Windows 11 x64，需要 Windows PowerShell 5.1 和 Direct3D 11。运行 TEM 无需 Rust。

| 发布文件 | 用途 |
| --- | --- |
| `TEM-1.1.0-x64.msi` | 为当前用户安装，从开始菜单启动。 |
| `TEM-1.1.0-windows-x64-portable.zip` | 解压后保留随包的 `.tem` 文件夹，直接打开 `tem.exe`。 |
| 源码（ZIP 或 TAR.GZ） | 下载 GitHub 根据 `v1.1.0` 标签生成的源码归档。 |

Windows 程序尚未签名。请将下载文件的 SHA-256 哈希与 **Assets** 中对应附件旁的摘要核对。

使用方法请参阅[首次连接与传输指南](https://github.com/teiny/TEM/blob/v1.1.0/README.zh-CN.md#首次连接与传输)和[配置目录说明](https://github.com/teiny/TEM/blob/v1.1.0/README.zh-CN.md#选择配置目录)。
