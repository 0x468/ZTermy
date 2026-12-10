# 阶段记录

## 2026-12-11 · M1 远端会话工作区

首个工作流选为连接一台 SSH 主机、操作 Shell、传输文件并恢复到下一次连接。工作区支持独立标签页、主机指纹确认、密码与私钥、终端网格和按会话打开的文件面板。范围及失效行为见 [SSH 工作区决定](adr/0002-ssh-workspace.md)。

| 检查 | Windows 11 x64 本机结果 |
| --- | --- |
| 工程与桌面 | `scripts/check.ps1 -Native` 通过源码大小、格式、全部目标 Clippy、8 项常规测试和 Release 构建。从临时空目录启动，通过 Windows UI Automation 验证表单错误、标签页隔离、最后一页关闭和系统关闭。 |
| 实际 SSH 与 SFTP | `scripts/ssh-lab.ps1` 使用独立记录的服务器公钥。两个账号均完成登录、PTY 尺寸回传、正常退出和 524,295 字节二进制往返。覆盖目标冲突、取消上传、临时文件清理、首次信任复用和指纹不匹配时拒绝连接。 |
| 实际桌面工作流 | 从 Release 表单分别完成私钥和受保护密码登录。私钥会话中 `stty size` 返回 24 行、111 列。通过 Windows“打开”和“另存为”对话框完成 524,295 字节的上传、下载，双方 SHA-256 一致。收起文件面板后可直接输入，远端退出码 17 显示在窗口中，可返回连接表单。远端测试文件已清理。 |
| 持续输出 | 密码会话连续输出 32,768 行、每行 64 个 ASCII 字符再换行。Windows 辅助技术接口读到了末尾标记，随后执行另一条命令也收到独立回显。此项验证完成性，输入延迟仍需计时。 |
| 启动与空闲资源 | 同一台机器、同一 Release 程序连续启动 5 次。启动请求至 UI Automation 能读到“连接”按钮，中位 452.2 ms，范围 427.9–518.8 ms。连接表单空闲时，私有内存中位 71.0 MiB，工作集中位 67.5 MiB。每次采样 3 秒，进程 CPU 折算为一个逻辑核的中位占比 1.04%，范围 0–2.57%。 |
| 依赖审查 | cargo-audit 0.23.0、RustSec 数据库 `b6bd079d7ce4e1ea314929f0f34728f9a4bef488`。全锁文件 951 项，已知漏洞命中 0，停止维护提示与 M0 相同。 |

后续日常使用验收覆盖持续高输出下的输入响应、长连接与断网恢复、真实中文输入法、跨屏 DPI 和读屏器。安装升级、干净系统、同机同任务对照及长期使用仍是产品成熟度的独立依据。

资源采样命令为 `powershell.exe -NoProfile -MTA -File scripts/native-smoke.ps1 -Executable target/x86_64-pc-windows-msvc/release/ztermy.exe -Measure`。测量保留系统缓存，UI Automation 每 40 ms 检查一次就绪。较早一次复测在已出现标题栏后等待表单超时，随后改为每次重新定位包含表单的窗口，复测五次全部成功。系统重启后的冷启动另行测量。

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
