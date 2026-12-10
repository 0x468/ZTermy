# 阶段记录

## 2026-12-11 · M2 反复开关标签的资源留存

在同一窗口反复打开 PowerShell，写入 512 行滚屏，关闭标签后返回原连接表单。每次通过 Windows 进程句柄确认对应 Shell 已退出。独立启动两个 Release 进程，各预热 5 次，分别测 40 轮和 160 轮。每 10 轮返回同一个表单，静置 900 ms，再采集 3 秒的进程 CPU 和结束时的句柄与内存。CPU 以一个逻辑核为 100%。私有提交量按 Windows Private Bytes 计，工作集含驻留的共享页。[Windows 私有字节](https://learn.microsoft.com/en-us/dotnet/api/system.diagnostics.process.privatememorysize64) · [工作集](https://learn.microsoft.com/en-us/dotnet/api/system.diagnostics.process.workingset64)

| 独立运行 | 私有提交量，MiB | 工作集，MiB | 句柄 | 各检查点空闲 CPU |
| --- | --- | --- | --- | --- |
| 40 轮，最终采样脚本 | 73.44 → 74.57 | 72.45 → 73.73 | 620 → 622 | 0.52%–2.07% |
| 160 轮 | 72.56 → 75.86 | 71.78 → 75.35 | 618 → 606 | 0%–3.12% |

两个进程均使用提交 `8d7caff` 的 Release。每一轮都读到了本轮 Shell 的 PID，关页后等待该进程退出成功。在另一组 160 轮对照中，每个检查点主动回收测试驱动自身的托管对象，应用私有提交量仍从 72.43 增至 75.11 MiB。

另起进程用 Windows SDK 调试器只读比较 80 轮前后的地址空间。`!address -summary` 中 Heap 总范围均为 36.965 MiB，已提交的可读写页从 29.590 增至 30.738 MiB。进程计数无法区分堆内活对象和分配器保留的空闲块，连续增长的归属留待分配栈对照。

一次桌面验收收到 UI Automation 的 `Unsupported Pattern`。驱动现在等到按钮提供 `Invoke` 后才执行一次，并直接读取终端值属性。相同发行版复测，空闲时单字符和命令提交的 P95 分别为 32.78 和 17.28 ms，另一标签持续输出时分别为 35.43 和 18.81 ms，四项均在 50 ms 预算内。

`scripts/native-smoke.ps1 -Measure` 与上述采样共用同一计数方法。保留系统文件缓存、从临时空目录启动五次，表单就绪中位 493.1 ms（433.0–538.3 ms）。空闲表单的私有提交量中位 71.06 MiB、工作集中位 67.64 MiB、句柄均为 604，三秒空闲 CPU 中位 1.56%。最终版本通过 `scripts/check.ps1 -Native` 和 `scripts/ssh-lab.ps1 -Native`。

```powershell
powershell.exe -NoProfile -MTA -File scripts/local-window.ps1 -Executable target/x86_64-pc-windows-msvc/release/ztermy.exe -ResourceCycles 160
```

## 2026-12-11 · M2 本机 Shell

用户在同一窗口打开本机 PowerShell、命令提示符和 SSH，随时切回原会话。从标签栏选择 Shell，复用现有终端网格、输入与绘制。正常退出保留最后一屏和退出码，可以原地重新打开。关闭标签须回收该会话的进程，其他标签继续工作。验收包括 Windows 真进程、交互回显、调整尺寸和关闭时仍有子进程的场景。[本机会话决定](adr/0003-local-shell.md)

本机交互的初始性能预算为 P95 50 ms。按 60 Hz 的三个刷新周期给 Windows 消息、Shell 行编辑和显示更新留出时间。分别测单字符和提交命令，在空闲与另一标签持续输出时各预热 10 次、采样 40 次。计时从向应用窗口投递输入到 UI Automation 首次读到结果。真实键盘到显示器发光的延迟需独立测量。

Windows 11 x64 构建 26300、i5-13600K、PowerShell 7.6.10、Rust 1.100.1，使用同一份 Release。下表单位为毫秒。采样期间另一 CMD 标签持续输出，读取到的行号从 576 增至 57,933。

| 前台 PowerShell 操作 | 空闲 P50 | 空闲 P95 | 另一标签持续输出 P50 | 另一标签持续输出 P95 |
| --- | ---: | ---: | ---: | ---: |
| 输入单字符到行编辑器回显 | 30.87 | 32.12 | 30.47 | 33.78 |
| 按 Enter 到出现计算结果 | 15.54 | 16.58 | 15.50 | 20.24 |

```powershell
powershell.exe -NoProfile -MTA -File scripts/local-window.ps1 -Executable target/x86_64-pc-windows-msvc/release/ztermy.exe -Measure
```

- `scripts/check.ps1 -Native` 通过格式、全部目标 Clippy、10 项常规测试、Release 构建与桌面验收。缩小窗口后 PowerShell 回报 111×26 → 89×21。CMD 最后一行与退出码 29 均保留，重新打开后获得新提示符。关闭标签后，PowerShell 及仍在运行的子进程均在 5 秒内退出。
- 用损坏的 `pwsh.exe` 复现启动失败，提示中的错误码与 Windows 返回的 216 一致。移除损坏文件，在原标签重试进入系统 Windows PowerShell 5，随后关闭窗口也收回了该进程。
- 在前台窗口用 Ctrl+Shift+Space 打开菜单、方向键和 Enter 选中 Shell，Escape 返回原输入位置。Ctrl+C 中断了一个 90 秒的等待，同一 PowerShell 随即执行 `7*7` 并返回 49。菜单按钮可通过 Windows UI Automation 激活，各菜单项可读取名称并用键盘选择。菜单项单独的 `Invoke` 和真实读屏器体验仍待处理。
- `scripts/ssh-lab.ps1 -Native` 单独通过两种认证、PTY 尺寸和二进制文件往返，并从发行版窗口验证私钥登录和 SFTP 目录。新增的 ConPTY 依赖使锁文件增加两个包。同一 RustSec 公告库检查 953 个包，已知漏洞命中 0，停止维护提示仍为 5 项。

前台本身持续刷屏时的输入、长期资源占用、真实中文输入法、跨屏 DPI 和同任务的商业工具对照仍待验收。

## 2026-12-11 · M2 终端刷新与响应

全屏程序可请求终端暂缓绘制整帧。若程序在结束标记前退出或停住，用户仍需看到已到达的输出。验收分别检查正常提交和缺少结束标记时的自动恢复，并验证恢复期间的终端查询回复。

在 M1 Release 通过远端 Shell 发送开始标记和文字，保留连接且不发送结束标记。Windows 终端画面在 919 ms 的观察窗口内未显示文字，补发结束标记后才出现。修复改为使用 VT 解析器给出的截止时间。每个会话只在等待同步帧时持有单次定时器，收到结束标记即撤销，超时则提交已收到的内容并发送终端查询回复。[VTE 同步更新](https://docs.rs/vte/0.15.0/vte/ansi/struct.Processor.html)

SSH 返回的不可变字节缓冲区直接交给解析器。有输出积压时，每批最多处理约 256 KiB，再将执行权交回事件循环。直接引用的是锁文件中已有的 `bytes 1.12.2`（MIT），此次变更没有引入新的第三方包。[bytes 变更记录](https://github.com/tokio-rs/bytes/blob/v1.12.2/CHANGELOG.md)

同机、同一 SSH 端点和相同命令复测，新 Release 在相同的 900 ms 检查窗口内自行显示了文字。随后连续输出 32,768 行，再次接收键盘命令，都读到了各自的回显。可控时钟测试覆盖静默超时、延迟的光标位置查询回复及正常帧立即提交。共 9 项常规测试、Windows 原生窗口验收和独立的实机 SSH/SFTP 验收通过。此项记录只覆盖同步刷新恢复。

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
