# TEM 1.0.0 · First public release · 首个公开版本

[English](#english) · [简体中文](#简体中文)

## English

TEM 1.0 brings local terminals, SSH and SFTP together in a desktop workspace.

### Platform support

The Windows packages support Windows 11 x64 with Windows PowerShell 5.1 and Direct3D 11. They run without Rust.

| Asset | Use |
| --- | --- |
| `TEM-1.0.0-x64.msi` | Install for the current user and launch from Start. |
| `TEM-1.0.0-windows-x64-portable.zip` | Extract the ZIP and open `tem.exe` without installing. |
| `TEM-1.0.0-source.zip` | Browse or build the source for this release. |
| `SHA256SUMS.txt` | Verify the download before running the unsigned Windows binaries. |

Both Windows packages store user data in `%LOCALAPPDATA%\TEM`. This includes settings, bookmarks, the credential vault and trusted host keys. That data remains after uninstalling the MSI or deleting the extracted files.

macOS and Linux release packages are planned for future versions.

### What’s included

- Connect over SSH using a password or private key, directly or through one jump host. Verify host fingerprints, reuse bookmarks and forward local TCP ports.
- Run local or SSH shells in tabs and split panes. Search terminal output and optionally restore your layout on startup.
- Browse local and remote files together. Use SFTP to transfer files and folders in batches, resolve conflicts and retry individual failures.
- Import Electerm bookmarks and groups, optionally save credentials in a vault and move your profile with an encrypted `.tem` backup.
- Use TEM in English or Simplified Chinese and customize the terminal theme, fonts and connection settings.

### Known limitations

- Reconnecting after an SSH disconnect starts a fresh shell. Private key files are limited to 1 MiB.
- File transfers skip symbolic links and special files. Remote overwrite requires `posix-rename@openssh.com`.
- An interrupted upload may leave a `.tem-*.part` file. If a lost reply leaves a file marked **Needs verification**, choose **Verify** before closing the queue. Closing a tab stops its transfers.

Follow the [first connection and transfer guide](https://github.com/teiny/TEM/blob/v1.0.0/README.md#first-connection-and-transfer). For security reports, see [SECURITY.md](https://github.com/teiny/TEM/blob/v1.0.0/SECURITY.md#english).

## 简体中文

TEM 1.0 将本地终端、SSH 和 SFTP 集成到同一个桌面工作区。

### 平台支持

Windows 发布包支持 Windows 11 x64，需要 Windows PowerShell 5.1 和 Direct3D 11。运行 TEM 无需 Rust。

| 发布文件 | 用途 |
| --- | --- |
| `TEM-1.0.0-x64.msi` | 为当前用户安装，从开始菜单启动。 |
| `TEM-1.0.0-windows-x64-portable.zip` | 解压后打开 `tem.exe`，无需安装。 |
| `TEM-1.0.0-source.zip` | 查看或构建本版本的源码。 |
| `SHA256SUMS.txt` | 运行未签名的 Windows 程序前，用清单核对下载文件。 |

安装版和便携版均在 `%LOCALAPPDATA%\TEM` 保存应用设置、书签、凭据库和已信任的主机公钥。卸载安装版或移除便携版解压目录后，这些数据仍会保留。

macOS 和 Linux 的正式发布包列入后续计划。

### 主要功能

- 使用密码或私钥直连 SSH 主机，也可经一台跳板机连接。支持主机指纹核验、书签直连和本地 TCP 端口转发。
- 在标签页和分屏中使用本地或 SSH 终端，查找终端输出，也可在启动时恢复布局。
- 同时浏览本地和远程文件，通过 SFTP 批量传输文件及文件夹，处理冲突并重试失败项。
- 导入 Electerm 书签和分组，可选用凭据库记住登录信息，也可通过加密的 `.tem` 备份迁移用户数据。
- 支持简体中文和英文界面，可调整终端配色、字体和连接设置。

### 已知限制

- SSH 断线重连会启动新的 Shell。私钥文件大小上限为 1 MiB。
- 文件传输会跳过符号链接和特殊文件。覆盖远程文件需要服务器支持 `posix-rename@openssh.com`。
- 上传中断后，服务器上可能留有 `.tem-*.part` 临时文件。若回执丢失且文件显示 **待核实**，请在关闭队列前点击 **核实**。关闭标签会停止该标签下的传输。

使用方法请参阅[首次连接与传输指南](https://github.com/teiny/TEM/blob/v1.0.0/README.zh-CN.md#首次连接与传输)。安全问题请参阅 [SECURITY.md](https://github.com/teiny/TEM/blob/v1.0.0/SECURITY.md#简体中文)。
