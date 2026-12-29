# TEM 品牌标志与应用图标

<p align="center">
  <a href="README.md" lang="en">English</a> · <strong>简体中文</strong>
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="tem-on-dark.svg">
  <img src="tem-on-light.svg" width="128" height="128" alt="TEM 品牌标志">
</picture>

倾斜的字母 T 同时勾勒出终端提示符（`>`），短横线代表光标。请根据使用场景选择图标文件。

| 使用场景 | 图标文件 | 字母与光标 |
| --- | --- | --- |
| 浅色背景的 README、官网、启动画面或“关于”页面 | [tem-on-light.svg](tem-on-light.svg) | 深蓝色 `EM`（#112848）和青绿色光标（#008795） |
| 上述场景使用深色背景时 | [tem-on-dark.svg](tem-on-dark.svg) | 白色 `EM`（#F2F8FF）和亮青色光标（#26E6EB） |
| 各种尺寸的桌面、任务栏、标题栏和网站图标（favicon） | [tem-compact.svg](tem-compact.svg) | 仅保留斜 T 和光标 |

使用完整标志时，按所在区域的实际背景选择配色。如果页面跟随系统主题切换，可参考[项目 README](../../README.zh-CN.md) 中的 `<picture>` 写法。缩放时请保留透明背景和正方形画布比例。

简化图标在深浅色背景上使用同一套配色。标题栏在图标旁显示应用名称 **TEM**。检查 16、24、32 和 48 px 这四种尺寸时，请分别使用纯白和 #181818 两种背景。

## 更新图标

修改本目录中的 SVG 源文件即可。标题栏直接嵌入 `tem-compact.svg`。[构建脚本](../../build.rs)使用同一份 SVG 生成 Windows 可执行文件的多尺寸图标和 Linux X11 窗口图标。Cargo 将生成的文件保存在构建输出目录中。
