<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/tem-on-dark.svg">
    <img src="assets/brand/tem-on-light.svg" width="112" height="112" alt="TEM">
  </picture>
</p>

<p align="center">
  <a href="README.md" lang="en">English</a> · <strong>简体中文</strong>
</p>

# TEM

TEM 是一个用 Rust 和 [GPUI](https://gpui.rs/) 开发的开源桌面终端。
你可以在同一窗口使用 SSH 和 SFTP，传输文件时也能继续执行远程命令。

## 功能概览

| 功能 | 当前预览版支持的操作 |
| --- | --- |
| 本地终端 | Windows 默认打开 Windows PowerShell，macOS 和 Linux 使用系统默认的 Shell。支持中文输入、鼠标选取文本和复制粘贴。 |
| SSH 登录 | 核验主机指纹，使用密码或私钥登录。如果主机密钥与已保存的记录不符，TEM 会阻止连接。 |
| 主机书签 | 新建、编辑或删除书签，按名称、主机或用户名搜索。重启后可以从书签重新连接。 |
| 远程 Shell | 全屏使用 Vim 编辑文件，调整窗口时同步远程终端的行列数。断线后可手动重连或返回本地终端。 |
| 会话标签与查找 | 在多个本地终端或 SSH 主机间切换，各自保留终端输出、查找结果和文件传输队列。 |
| 文件浏览 | 在同一侧栏浏览本地和远程目录，选择本地驱动器或文件夹，分别刷新两端的文件列表。 |
| SFTP 传输 | 批量上传或下载普通文件，逐个查看进度，取消剩余任务。遇到同名文件可逐个确认覆盖，传输中断后可核实结果或单独重试失败项。 |
| 界面语言 | 在状态栏切换简体中文和英文，TEM 会在本机记住选择。 |

首版优先提供 Windows 安装包。持续集成（CI）会在 Windows、macOS 和 Linux 上构建预览版。

## Windows 安装包

预览版的最低支持环境为 Windows 11 x64、Windows PowerShell 5.1 和 Direct3D 11。
运行 `TEM-0.1.0-x64.msi` 为当前用户安装，然后从开始菜单打开 **TEM**。
安装包尚未签名，运行前请核对来源和 SHA-256。运行 TEM 无需安装 Rust。
如需卸载，打开 **设置 → 应用 → 已安装的应用**。卸载后，书签、信任的主机公钥和语言偏好仍保留在 `%LOCALAPPDATA%\TEM`。

从源码构建 MSI 时，请先安装下文所列的 Windows 构建工具，再在仓库根目录通过 PowerShell 执行以下命令。
安装包与第三方许可清单会生成在 `target/installer`。

```powershell
cargo fetch --locked --target x86_64-pc-windows-msvc
cargo build --release --locked
./packaging/windows/notices.ps1
./packaging/windows/build-msi.ps1
```

## 构建与运行

安装 [rustup](https://rustup.rs/) 和对应平台的构建工具。rustup 会自动使用
[rust-toolchain.toml](rust-toolchain.toml) 指定的 Rust 版本。

- [Windows](https://gpui.rs/docs/platforms/windows/) — 使用 MSVC 工具链。安装 Visual Studio Build Tools，
  勾选“使用 C++ 的桌面开发”工作负载和 Windows SDK。运行窗口需要 Direct3D 11。
- [macOS](https://gpui.rs/docs/platforms/macos/) — 安装 Xcode，并将其设为当前使用的开发工具。
- [Linux](https://gpui.rs/docs/platforms/linux/) — 安装 GPUI 所需的构建依赖。在 Ubuntu 上运行以下命令。

```sh
sudo apt-get update
sudo apt-get install -y build-essential pkg-config libfontconfig-dev \
  libwayland-dev libxkbcommon-dev libxcb1-dev libxkbcommon-x11-dev libvulkan1
```

在仓库根目录执行 `cargo run --locked` 启动 TEM，关闭窗口即可退出。只需编译时，执行 `cargo build --locked`。

拖动鼠标选中终端输出，按 `Ctrl+Shift+C` 复制，按 `Ctrl+Shift+V` 粘贴。
未选中文本时，按 `Ctrl+C` 可中断前台命令。Shell 退出后，最后一屏内容会保留到窗口关闭。

## 首次连接与传输

1. 如果当前界面是英文，点击右下角的 **中文** 切换为简体中文。点击 **EN** 可切回英文。
2. 按 `Ctrl+Shift+H`，输入服务器地址并回车。将完整指纹与管理员提供的指纹逐一核对，确认一致后点击 **信任并保存**。
3. 点击 **继续登录**，输入用户名，填写密码或选择私钥，再点击 **登录**。在状态栏核对账号和主机。
4. 按 `Ctrl+Shift+E`，在远程分区打开可写目录。在本地分区选一个小文件，点击 **上传**。传输完成后，将它下载到另一个本地目录，核对文件内容。

## 保存主机书签

在本地终端点击左侧活动栏的书签图标，或按 `Ctrl+Shift+B`。点击 **新建**，
填写名称、主机和用户名，然后点击 **保存**。使用私钥登录时，先点击 **选择私钥**。
未选择私钥时，TEM 会在连接时要求输入密码。

搜索书签后用 ↑ 或 ↓ 选择主机，按 Enter 打开连接窗口。确认地址后再次按 Enter 核验主机。
修改地址会清除预填的登录信息。点击对应行的 **编辑** 或 **删除** 可以修改或移除书签。
删除书签不会删除已信任的主机公钥。

书签保存在本机应用数据目录下的 `TEM/bookmarks.json`，只记录名称、地址、用户名和可选的私钥路径。

## 核验 SSH 主机身份

点击标题栏的 **连接到 SSH 主机** 或状态栏的 **SSH**，也可以按 `Ctrl+Shift+H`。
输入主机名或 IP 地址，可附带端口，例如 `example.org:2222` 或 `[::1]:2222`。默认端口为 22。按 Enter 开始握手。

首次连接时，请通过可信渠道向服务器管理员获取完整的 SHA-256 指纹，与 TEM 显示的指纹逐一核对。
仅在指纹完全一致时，点击 **信任并保存** 或按 `Ctrl+Enter`。点击 **拒绝** 或按 `Esc` 可取消核验，不保存主机公钥。

TEM 按主机和端口分别保存公钥，位置为本机应用数据目录下的 `TEM/host-keys`，不会修改 OpenSSH 的 `known_hosts`。
如果主机密钥发生变化，TEM 会阻止连接，显示新旧指纹并保留原记录。请先联系管理员确认原因，再尝试连接。

## 登录 SSH 主机

核验通过后，点击 **继续登录** 或按 Enter。输入用户名，选择认证方式。

- **密码** — 输入 SSH 账号的密码。
- **私钥** — 点击 **选择私钥**，打开不超过 1 MiB 的本地私钥文件。输入私钥口令，未加密的私钥可留空。

按 Tab 在用户名和密码或私钥口令输入框之间切换。点击 **登录**，或在密码或口令输入框中按 Enter。
每次登录时，TEM 都会在发送认证请求前重新核对已保存的主机公钥。
如果认证失败，请检查用户名和认证方式，重新输入密码或口令后再试。TEM 不保存密码、私钥口令或私钥副本。

## 使用远程 Shell

登录成功后，TEM 会在已认证的连接上打开交互式 Shell。状态栏显示远程账号、主机和端口。
本地会话在后台独立运行，点击 **断开** 即可返回本地终端。

TEM 向服务器请求 `xterm-256color` 终端，并在窗口大小变化时同步行数和列数。
在 Vim 中，按 Esc 退出插入模式，按 `Ctrl+V` 进入可视块模式，按 `Ctrl+Shift+V` 粘贴。

远程 Shell 退出或连接中断后，TEM 会保留最后一屏远程输出并停止接收输入。
点击 **返回本地** 可切回本地终端。点击 **重新连接** 或按 `Ctrl+Shift+H` 可重新认证。
重连时，TEM 会再次核验主机公钥，并在空白终端中启动新会话，不会重放上次会话的命令。

## 切换会话与查找输出

- 点击标签栏的 **+** 或按 `Ctrl+Shift+T` 新建本地终端，在其中连接另一台 SSH 主机。
- 点击标签、按 `Ctrl+Tab` 切到下一个标签，或按 `Ctrl+Shift+Tab` 切到上一个。输入前可在状态栏核对当前账号和主机。
- 按 `Ctrl+Shift+F` 在当前终端及滚动历史中查找文本。查找不区分大小写，按 Enter 或 Shift+Enter 跳转到下一处或上一处，按 Esc 返回终端。
- 点击标签的 **×** 或按 `Ctrl+Shift+W` 关闭当前标签。该标签的会话和传输会结束，其他标签继续运行。关闭最后一个标签会关闭窗口。

## 浏览本地和远程文件

点击标题栏的侧栏按钮或左侧的文件图标，或按 `Ctrl+Shift+E`，即可展开或收起资源管理器。
窗口较窄时，点击状态栏的 **文件** 打开浮层。按 `Esc` 关闭浮层后即可继续在终端中输入。

上半区默认显示本地用户主目录。点击打开文件夹按钮，可选择其他文件夹或驱动器。
登录 SSH 后，下半区显示 SFTP 工作目录。点击目录即可进入，点击向上箭头返回上级目录，点击环形箭头刷新列表。
点击分区标题可以折叠该分区。

文件面板在当前 SSH 连接上使用独立的 SFTP 通道。如果服务器拒绝 SFTP、限制新增通道或禁止访问某个目录，
面板会显示相应错误，远程 Shell 仍可使用。关闭面板会释放 SFTP 通道。如果有正在传输的批次，TEM 会等该批次结束后再释放通道。
重新连接后，TEM 会重新读取远程目录。遇到无效的 UTF-8 文件名或不安全的路径分量时，TEM 会跳过并显示跳过的数量。

## 通过 SFTP 传输文件

在资源管理器中分别打开本地目录和远程目录。单击选中文件，按住 Ctrl（macOS 上为 Cmd）单击可逐个选中或取消选中，
按住 Shift 单击可连续选择多个文件。目录和符号链接不参与传输。

- 在本地分区点击 **上传**，将所选文件发送到当前远程目录。
- 在远程分区点击 **下载**，将所选文件保存到当前本地目录。

TEM 每次处理一个批次。底部面板显示目标目录、各文件已传输的字节数和状态。
点击面板标题可以折叠队列，继续使用终端。切换浏览目录不会改变当前批次的目标目录。
点击 **取消传输** 可取消剩余任务，已完成的文件会保留。

### 处理同名文件与传输中断

- **目标已存在** — 同名文件所在行会高亮。点击 **跳过** 保留原件，或点击 **覆盖** 只替换当前文件。覆盖远程文件需要服务器支持 `posix-rename@openssh.com` 扩展。服务器不支持时，TEM 会保留原件。
- **待核实** — 如果服务器的最终回执丢失，TEM 会尝试读回目标文件，将其 SHA-256 摘要与本次传输内容的摘要比对。仍无法确认时，点击 **核实** 可再次只读检查。仅文件大小相同不足以确认成功。
- **重试** — 批次结束并排除故障后，点击失败项右侧的 **重试**。TEM 会使用该批次原来的目录，遇到同名文件会再次询问。已成功的文件不会重传，待核实的文件也不会自动重试。

TEM 先将内容写入目标目录中的临时文件。最终改名前取消或断网，原件会保留。
上传中断后，服务器上可能留有 `.tem-*.part` 临时文件。
断线后，点击 **重新连接** 并使用相同的主机、端口和用户名，可以保留队列。
关闭队列或开始新批次会清除上一次的结果。

## 常见问题

| 提示 | 处理方法 |
| --- | --- |
| 认证未通过 | 核对用户名和认证方式。使用私钥时，确认选择了对应的私钥文件，并输入该文件的口令。 |
| 主机密钥已变化 | 停止连接，请管理员核对新旧指纹。TEM 会阻止连接并保留原记录。 |
| 服务器未启用 SFTP | SSH 终端仍可使用。请管理员确认已启用 SFTP 子系统并允许额外通道，然后刷新远程分区。 |

## 测试

执行 `cargo test --locked` 运行终端测试和隔离的 SSH/SFTP 测试。
主机核验和认证测试使用本机回环监听、临时密钥、动态生成的凭据和临时存储目录。
测试通过内存中的 SFTP 文件树和回显 Shell 验证并发目录读取、批量上传下载、覆盖确认、取消传输、断网、回执丢失、权限错误和通道限制，无需外部服务器。

在 Windows 桌面环境中，执行以下命令验证 PowerShell 和 GPUI 交互。

```sh
cargo test --locked --bin tem -- --ignored --skip vim_over_ssh --skip installed_desktop_round_trip --test-threads=1
```

要测试全屏编辑器，请将 Vim 加入 PATH，或将 `TEM_TEST_VIM` 设为 Vim 可执行文件的路径，然后执行以下命令。

```sh
cargo test --locked --bin tem ssh::vim_tests::vim_over_ssh -- --ignored --exact
```

测试通过本机回环 SSH 连接在临时目录中运行 Vim，编辑文件、调整终端大小，并核对保存的内容。

## 项目资料

[0.1.0 候选版说明](RELEASE_NOTES.md#简体中文) · [贡献指南](CONTRIBUTING.md#简体中文) · [私密反馈安全问题](SECURITY.md#简体中文)

## 开源协议

TEM 采用 [GNU Affero 通用公共许可证第 3 版（AGPL-3.0）](LICENSE)。
[Windows x64 第三方许可清单](packaging/windows/THIRD-PARTY.csv)列出了依赖包、版本和声明的许可证。
安装后可在 `tem.exe` 所在目录查看含许可正文的 `THIRD-PARTY-NOTICES.txt`。
