# 阶段记录

## 2026-12-11 · M0 工程起点通过本机验收

在项目根目录检出无父提交的 `rewrite/rust`，建立独立 Cargo 包。此次交付提供版本窗口、构建详情和可复现的验收入口。开发包标识为 `ztermy 0.1.0-dev.0`。

| 检查 | 环境、复现方式与结果 |
| --- | --- |
| 工具链 | Windows 11 Pro x64，系统构建 26300。rustc 与 Cargo 均为 1.100.1，目标 `x86_64-pc-windows-msvc`。 |
| 质量检查 | 根目录运行 `pwsh -NoProfile -File ./scripts/check.ps1 -Native`。格式、全部目标的 Clippy 零警告、5 个测试和 Release 构建通过。3 个 CLI 测试覆盖版本、帮助和错误参数。 |
| 动效与键盘 | 两个视图测试使用实际窗口内容。标准模式采样进场起点、中间帧、结束帧，确认退场期间再点背景无法重开。减少动态效果模式验证 Tab → Enter → Escape、立即关闭和焦点还原。 |
| Windows 桌面 | 将 Release EXE 单独复制到临时空目录。通过 Windows UI Automation 读取版本，连续两次打开构建详情并返回，点击关闭窗口。再次启动后走 Windows 系统关闭路径。两次进程退出码均为 0。另已观察主窗口和模态框的实际渲染，中文、控件边界、圆角和浮层阴影在本机可见。 |
| 依赖版本 | 对照 crates.io 和上游 Git refs，确认官方 GPUI 0.3.0 与 Kit 的固定提交。在线 `cargo update --dry-run --verbose` 解析出 0 项兼容更新。Windows Release 的正常及构建依赖为 383 个，另有应用自身。 |
| 依赖审查 | cargo-audit 0.23.0，RustSec 公告库 `b6bd079d7ce4e1ea314929f0f34728f9a4bef488`。完整锁文件 865 个包，已知漏洞命中 0，停止维护提示 5 项。Windows Release 图含 `paste 1.0.15`、`ttf-parser 0.25.1`。其余提示为 `zbus_names`、`zvariant`、`zvariant_derive`。 |
| 编辑器 | 在已安装的 Even Better TOML 0.21.2 语言服务器复现默认 schema 对 `[lints.rust]` 的误报。改用与本机 Cargo 同提交的官方 schema 后，真实清单诊断为 0。将 `unsafe_code` 临时设为数值的对照样本仍被拒绝。 |
| 交付物 | 默认路径 `target/x86_64-pc-windows-msvc/release/ztermy.exe`。本次本机构建大小 17,531,392 字节，SHA-256 为 `fbd1fa3ffb38d1455bd65dee6fd75c3503db27423eaf3fe2e3594563ac6d79e6`。PE 导入表含 `VCRUNTIME140.dll`。 |

**本阶段的修正。** Kit 会在模态框退场开始时恢复背景命中。实测在动画中重复点击详情入口会让窗口重开。现在由详情视图的实际生命周期控制背景按钮，卸载后恢复交互。回归测试同时覆盖普通和减少动态效果。

**待验证环境。** 已配置 GitHub Actions 的 Windows 工作流。本次在本机执行了工作流使用的脚本。托管 CI、干净 Windows 安装、跨屏 DPI、真实中文输入法组合、读屏器播报和完整明暗主题矩阵均待对应阶段验收。

**下一阶段。** M1 将选定第一条日常终端任务，写出成功、取消、失败与恢复的验收场景。产品范围和交付节奏见 [阶段目标](ROADMAP.md)。
