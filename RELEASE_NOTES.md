# TEM 0.1.0 · Release candidate · 发布候选版

[English](#english) · [简体中文](#简体中文)

## English

**0.1.0 is a candidate for testing. It has not been released.**

### Platform support

The unsigned `TEM-0.1.0-x64.msi` targets Windows 11 x64 with Windows PowerShell 5.1 and Direct3D 11. It installs for the current user and adds a Start menu shortcut. Uninstalling TEM leaves your bookmarks, trusted host keys and language setting in `%LOCALAPPDATA%\TEM`.

macOS and Linux have CI builds and automated tests only. This candidate includes no installers for those platforms.

### What to try

- Switch between English and Simplified Chinese in the status bar. Follow the [first connection and transfer guide](README.md#first-connection-and-transfer).
- Connect over SSH using a password or private key. TEM blocks the connection if the host key changes. Save a host bookmark to reuse its connection settings.
- Open another tab with `Ctrl+Shift+T`. Each tab keeps its own shell, search results and transfer queue. Use `Ctrl+Shift+F` to search terminal history.
- Open the Explorer with `Ctrl+Shift+E`. Upload or download several files while using the terminal. Choose whether to overwrite each conflict and retry individual failures.

### Known limitations

- SSH reconnection is manual and starts a fresh shell. TEM does not save passwords or key passphrases. Private key files are limited to 1 MiB.
- SFTP transfers regular files only. Folders and symbolic links are excluded. Remote overwrite requires `posix-rename@openssh.com`.
- An interrupted upload may leave a `.tem-*.part` file. If a lost reply leaves a file marked **Needs verification**, choose **Verify** before closing the queue. Closing a tab stops its transfers.

See [SECURITY.md](SECURITY.md) for security reports.

## 简体中文

**0.1.0 是供测试的候选版，尚未正式发布。**

### 平台支持

`TEM-0.1.0-x64.msi` 尚未签名，面向支持 Windows PowerShell 5.1 和 Direct3D 11 的 Windows 11 x64 设备。安装包仅为当前用户安装 TEM，并添加开始菜单快捷方式。卸载后，书签、已信任的主机公钥和语言设置仍保留在 `%LOCALAPPDATA%\TEM`。

macOS 和 Linux 仅进行持续集成构建和自动化测试。本候选版暂不提供这两个平台的安装包。

### 建议体验

- 在状态栏切换简体中文和英文。按照[首次连接与传输指南](README.zh-CN.md#首次连接与传输)完成一次文件传输。
- 用密码或私钥登录 SSH 主机。TEM 会核验主机公钥，公钥有变化时阻止连接。保存主机书签后，下次可复用连接参数。
- 按 `Ctrl+Shift+T` 新建标签。每个标签独立保留终端会话、查找结果和传输队列。按 `Ctrl+Shift+F` 查找终端历史。
- 按 `Ctrl+Shift+E` 打开资源管理器，批量上传或下载文件时仍可使用终端。遇到同名文件可逐个确认覆盖，失败项可单独重试。

### 已知限制

- SSH 断线后需手动重连，重连会启动新的 Shell。TEM 不保存密码或私钥口令。私钥文件大小上限为 1 MiB。
- SFTP 仅传输普通文件，暂不支持文件夹和符号链接。覆盖远程文件需要服务器支持 `posix-rename@openssh.com`。
- 上传中断后，服务器上可能留有 `.tem-*.part` 临时文件。若回执丢失且文件显示 **待核实**，请在关闭队列前点击 **核实**。关闭标签会停止该标签下的传输。

安全问题请参阅 [SECURITY.md](SECURITY.md)。
