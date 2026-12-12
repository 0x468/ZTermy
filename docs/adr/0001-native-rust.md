# ADR 0001 · Windows 原生 Rust 基线

2026-12-11，M0 采用。适用于 Windows 11 x64。

## 决定

使用 Rust 2024、工具链 `1.100.1`、`x86_64-pc-windows-msvc`。GUI 通过 GPUI Kit 的公开入口创建应用、加载资源、打开窗口。M0 的运行时只直接依赖 Kit，后续工作流的依赖记录在各自的决策中。`Cargo.lock` 和 Rust 版本一起入库。

| 项目 | 选择与依据 |
| --- | --- |
| GPUI | M0 起点为官方 [GPUI 0.3.0](https://crates.io/crates/gpui)。2026-12-13 改用 [GPUI Fast 0.1.22](https://github.com/longbridge/gpui-fast/releases/tag/v0.1.22)，见 [Windows 按需刷新](0013-window-refresh.md)。 |
| GPUI Kit | 固定上游提交 `38686fcff7d9c1224bfe327c2cf4c4c9d9bd337f`，包含 0.13.0 发布后的 [Root 重绘修复](https://github.com/longbridge/gpui-kit/pull/4596) 和 [CRLF 粘贴修复](https://github.com/longbridge/gpui-kit/pull/4589)。[发布记录](https://github.com/longbridge/gpui-kit/releases) · [依赖清单](https://github.com/longbridge/gpui-kit/blob/38686fcff7d9c1224bfe327c2cf4c4c9d9bd337f/Cargo.toml) |
| Features | 关闭默认开关，显式启用 `gpui-fast`、`component`、`assets`。开发测试额外开启 `test-support`。[Kit 清单](https://github.com/longbridge/gpui-kit/blob/38686fcff7d9c1224bfe327c2cf4c4c9d9bd337f/crates/kit/Cargo.toml) |
| 授权 | GPUI 与 Kit 代码采用 Apache-2.0，Kit 的 Lucide 图标有独立授权。M3 随分发物整理实际包含的依赖和资源告知。[Kit 代码许可](https://github.com/longbridge/gpui-kit/blob/38686fcff7d9c1224bfe327c2cf4c4c9d9bd337f/LICENSE-APACHE) · [图标许可](https://github.com/longbridge/gpui-kit/blob/38686fcff7d9c1224bfe327c2cf4c4c9d9bd337f/crates/assets/LICENSE-LUCIDE) |

## Windows 字体与主题

2026-12-12，Kit 初始化时先指定系统 UI 字体，随后从 GPUI 的系统字体集合中一次选定等宽字体。按 Consolas、Cascadia Mono、Courier New 的顺序选取，均缺失时使用系统 UI 字体。终端网格、中文预编辑和 SSH 指纹共用该选择。Windows 切换外观时应用 Kit 内置配置并同步 Base 控件。

固定版本的 [Kit 字体检查](https://github.com/longbridge/gpui-kit/blob/38686fcff7d9c1224bfe327c2cf4c4c9d9bd337f/crates/component/src/theme/mono_font.rs#L89-L96) 会解析一个不存在的字体作对照。GPUI 0.3.0 的 Windows 后端遇到缺失字体会要求 [DirectWrite 检查字体集合更新](https://learn.microsoft.com/en-us/windows/win32/api/dwrite_3/nf-dwrite_3-idwritefactory3-getsystemfontcollection)。升级 Kit 或 GPUI 时复测首窗与明暗切换，负探测开销消失后恢复 Kit 默认初始化和外观同步。

输入框沿用 Kit 的闪烁节奏，静置 5 秒后保持插入点可见。复用 [Kit 的空闲计时](https://github.com/longbridge/gpui-kit/blob/38686fcff7d9c1224bfe327c2cf4c4c9d9bd337f/crates/base/src/input/base/blink_cursor.rs)，避免各页面自行管理计时器。终端光标继续由会话控制。

## 复核与退出条件

1. 查 crates.io、上游发布记录、变更和维护公告。用 `cargo update --dry-run --verbose` 预览兼容更新，用 `cargo tree --locked --target x86_64-pc-windows-msvc` 复核目标依赖。
2. 当 Kit 发布版纳入上述修复并支持选定的引擎时，在独立变更中将正常依赖和开发依赖一起切回 crates.io。重建锁文件，复测窗口、粘贴和静置资源，保留结果并更新此决定。
3. 如新版本引发回归，回退固定版本与锁文件所在的同一变更。涉及 UI 时应重测动效、键盘、可访问性与原生窗口。

2026-12-11 的完整锁文件中有两项上游精确约束。Linux 可选链上的 `crypto-common 0.1.7` 指定 `generic-array = 0.14.7`，Web 平台的 `gpui_platform_web 0.3.0` 指定 `unicode-properties = 0.1.3`。对更高版本分别执行定向 Cargo 解析预演，均确认版本冲突。本项目的 Windows Release 依赖图未启用这两条链。

Windows 依赖图有 `paste` 和 `ttf-parser` 两项停止维护提示。每次交付前对当时的锁文件和最新公告库重新检查。M0 的工具版本、公告库提交和验收范围见[阶段记录](../PROGRESS.md)。[RustSec 公告库](https://rustsec.org/advisories/)
