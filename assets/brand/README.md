# TEM logo and application icon

<p align="center">
  <strong>English</strong> · <a href="README.zh-CN.md" lang="zh-CN">简体中文</a>
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="tem-on-dark.svg">
  <img src="tem-on-light.svg" width="128" height="128" alt="TEM logo">
</picture>

The tilted T doubles as a terminal prompt (`>`). The short bar is the cursor.
Choose the artwork by where it appears.

| Use | Artwork | Lettering and cursor |
| --- | --- | --- |
| README, website, splash screen or About view on a light background | [tem-on-light.svg](tem-on-light.svg) | Navy `EM` (#112848) and teal cursor (#008795) |
| The same surfaces on a dark background | [tem-on-dark.svg](tem-on-dark.svg) | White `EM` (#F2F8FF) and cyan cursor (#26E6EB) |
| Desktop, taskbar, title bar and favicon at any size | [tem-compact.svg](tem-compact.svg) | Tilted T and cursor only |

Use the full logo that matches the surface behind it. When the page follows
the system theme, use the `<picture>` pattern in the [project README](../../README.md).
Keep the background transparent and preserve the square aspect ratio.

The compact icon stays the same on light and dark backgrounds. The title
bar displays the name **TEM** beside it. Check the icon at 16, 24, 32 and
48 px on both white and #181818 backgrounds.

## Updating the artwork

Edit the SVG sources here. The title bar embeds `tem-compact.svg` directly.
The [build script](../../build.rs) generates the Windows executable's multi-size
icon and the Linux X11 window icon from that same file. Cargo keeps those
generated files in its build output directory.
