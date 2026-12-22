# Contributing to TEM · 贡献指南

[English](#english) · [简体中文](#简体中文)

## English

**Report a bug.** Open an [issue](https://github.com/teiny/TEM/issues) with your operating system, TEM version or commit, steps to reproduce, and expected and actual results. Use sample hosts and files. Remove credentials, private keys and identifying details from screenshots and logs.

For security reports, follow [SECURITY.md](SECURITY.md).

**Make a change.** Follow the [build instructions](README.md#build-and-run) and run `cargo run --locked` from the repository root. Keep each pull request focused on one change. Add a regression test for a fix. For interface changes, check both languages and narrow windows. Update the [English](README.md) and [Chinese](README.zh-CN.md) guides together when usage changes.

**Check your work.** Run these commands from the repository root.

```sh
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

The SSH and SFTP tests use local fixtures. For Windows desktop or Vim changes, also run the relevant [interactive tests](README.md#tests). In your pull request, describe what changed, which platforms you tested and anything you could not verify.

When Windows dependencies change, follow the [MSI build steps](README.md#windows-installer).
Review the notices and copy the regenerated `target/installer/THIRD-PARTY.csv` to `packaging/windows/THIRD-PARTY.csv`.
The supplement for seahash 4.1.0 comes from the [Debian copyright record](packaging/windows/licenses/seahash/LICENSE).

TEM uses the [GNU AGPL v3.0](LICENSE).

## 简体中文

**报告问题。** 请在 [Issues](https://github.com/teiny/TEM/issues) 中提供操作系统、TEM 版本或提交编号、复现步骤、预期结果和实际结果。使用示例主机和文件，移除截图与日志中的凭据、私钥及可识别个人或主机的信息。

安全问题请按 [SECURITY.md](SECURITY.md) 中的指引反馈。

**提交改动。** 按照[构建说明](README.zh-CN.md#构建与运行)准备环境，在仓库根目录执行 `cargo run --locked`。每个拉取请求聚焦一项改动。修复问题时请补充回归测试。修改界面时检查中英文显示和窄窗口布局。使用方式发生变化时，同步更新[中文](README.zh-CN.md)和[英文](README.md)说明。

**验证改动。** 在仓库根目录执行以下命令。

```sh
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

SSH 和 SFTP 测试使用本机隔离环境。涉及 Windows 桌面或 Vim 的改动，请额外运行对应的[交互测试](README.zh-CN.md#测试)。在拉取请求中说明改动内容、已验证的平台和未能验证的部分。

更新 Windows 依赖后，请按 [MSI 构建步骤](README.zh-CN.md#windows-安装包)生成并核对许可清单，
再将 `target/installer/THIRD-PARTY.csv` 复制到 `packaging/windows/THIRD-PARTY.csv`。
seahash 4.1.0 的补充许可来自 [Debian 版权记录](packaging/windows/licenses/seahash/LICENSE)。

TEM 采用 [GNU AGPL v3.0](LICENSE)。
