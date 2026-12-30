# ztermy

Windows 11 x64 原生终端。PowerShell、命令提示符、WSL 和 SSH 可以分标签使用，也可以在同一标签中并排操作。远端会话支持密码或私钥登录，以及文件浏览、上传和下载。

`main` 现为 Rust 版，与旧 Qt 版没有共同提交。旧版源码归档在 `legacy/qt`。如果本地仍是 Qt 版，请保留原工作目录，另行克隆仓库，不要直接拉取合并。

## 在 Windows 上从源码运行

准备 x64 MSVC 工具链、Windows SDK、CMake、rustup 和 PowerShell 7。Visual Studio Build Tools 的“使用 C++ 的桌面开发”工作负载提供本机编译工具。rustup 根据仓库中的 `rust-toolchain.toml` 选择 Rust、rustfmt 和 Clippy。[微软的环境说明](https://learn.microsoft.com/en-us/windows/dev-environment/rust/setup)

从包含 `Cargo.toml` 的项目根目录运行。

```powershell
./scripts/prepare-conpty.ps1
cargo run --locked --release --features bundled-conpty --target x86_64-pc-windows-msvc
```

第一条命令准备微软控制台宿主。离线时可传入 `-ConPtyPackage <nupkg 路径>`。默认生成的程序位于 `target/x86_64-pc-windows-msvc/release/ztermy.exe`，双击可打开原生窗口。读取版本时可在 PowerShell 中使用输出管道。

```powershell
./target/x86_64-pc-windows-msvc/release/ztermy.exe --version | Out-String
```

## 验证

```powershell
pwsh -NoProfile -File ./scripts/check.ps1
pwsh -NoProfile -File ./scripts/check.ps1 -Native
```

第一条与 Windows CI 使用同一入口，检查源码大小、格式、Clippy、测试和 Release 构建。第二条在已登录的 Windows 桌面验收表单、独立标签页、本机 Shell 输入与尺寸、历史查找、退出码、多窗口离线恢复、异常退出和进程回收。

安装微软拼音并启用中文模式的桌面可追加 `-Ime`。测试在前台专用窗口输入拼音，核对系统候选、取消、行末选词与缩放后的定位。

单独运行 `scripts/saved-list-window.ps1 -Executable <exe> -Clipboard` 可验证粘贴 SSH 地址和焦点去向。此开关会将测试地址写入系统剪贴板。

终端字体的桌面用例使用 Windows 的 Consolas 和 Courier New。额外运行 `powershell.exe -NoProfile -STA -File ./scripts/settings-window.ps1 -Executable <exe> -Clipboard` 可检查右键复制、清除选区和始终菜单。该项使用空白或纯文本剪贴板，完成后还原。

用 `powershell.exe -NoProfile -MTA -File ./scripts/settings-motion.ps1 -Executable <exe>` 在前台采样设置滑块、开关和重启后的动画偏好。可加 `-ScreenshotDirectory <空目录>` 保存明暗主题与紧凑布局截图。

大目录性能复测在 Windows 桌面运行。脚本使用独立的合成主机目录，测量搜索、新建与切换标签、保存改名和进程私有内存。输出 JSON，包含每次搜索与切回的原始样本。

```powershell
powershell.exe -NoProfile -MTA -File ./scripts/host-load.ps1 -Executable ./target/x86_64-pc-windows-msvc/release/ztermy.exe -Count 30000 -Rounds 50
```

配置了专用测试主机的开发机可运行 `scripts/ssh-lab.ps1` 验证两种认证、文件往返、中断传输和三种端口转发。追加 `-Native` 验证桌面上的重连、文件选择器和原生拖放。回溯定位用例在测试机上调用 `python3`。测试接收窗口会核对文件名、内容、取消和中途断线。`-Vim` 在安装了 Vim（`vi`）与 less 的远端验证鼠标定位、拖选和滚动。`-SilentLink` 另测空闲会话和网络持续丢包，需要数分钟。

单独检查文件管理可用 `powershell.exe -NoProfile -MTA -File ./scripts/ssh-window.ps1 -Executable <exe> -Lab ./.local/ssh-lab -SftpOnly`。将 `-SftpOnly` 换成 `-NavigationOnly` 可验证 SSH 侧栏排序、路径导航与文件定位。

测试机使用未配置 OSC 7 的 Bash 时，用 `powershell.exe -NoProfile -MTA -File ./scripts/ssh-follow-window.ps1 -Executable <exe> -Lab ./.local/ssh-lab` 检查普通 SSH 文件栏跟随。加 `-DefaultOn` 检查新文件栏默认跟随和 Vim，`-Mux` 改测临时 tmux 会话，`-Mux -DefaultOn` 另测双窗格和重新接回。`-Delayed` 模拟查询超时及取消后的迟到回复。普通 SSH 可加 `-NestedZsh /usr/bin/zsh` 检查从 Bash 进入 zsh 和退出后的连续切换目录，`-ProbeTerm` 检查开启 Sixel 描述时实际协商的 TERM。

在已装 tmux 的测试主机上，运行 `powershell.exe -NoProfile -STA -File ./scripts/ssh-mux.ps1 -Executable <exe> -Lab ./.local/ssh-lab` 验证单侧断网后重连、重启后接管、取消和远端行列数。加 `-Clipboard` 检查 Bash 接回后的首次多行粘贴，要求剪贴板为空或仅有纯文本。

运行 `powershell.exe -NoProfile -MTA -File ./scripts/ssh-mux-workspace.ps1 -Executable <exe> -Lab ./.local/ssh-lab` 验证单窗与单窗格接回、接管时占用者变更、远端管理、混排重启、跨窗口导航、实时分屏、历史搜索、Vim 和输出压力。测试机需提供 Bash 和 vi。

`scripts/ssh-lab.ps1 -MeasureTransfer` 使用 Release 构建，在直连和模拟延迟下测量 16 MiB 文件传输、上传期间的终端回显，以及 PNG 路径送达远端的耗时。

Linux 测试机使用独立 `sftp-server` 且 `/proc/<pid>/fd` 提供描述符计数时，可在 Release 构建后测量 3,000 项目录加载和取消后的资源释放。

```powershell
powershell.exe -NoProfile -MTA -File scripts/ssh-window.ps1 -Executable (Resolve-Path target/x86_64-pc-windows-msvc/release/ztermy.exe).Path -Lab (Resolve-Path .local/ssh-lab).Path -DirectoryLoad
```

`scripts/ssh-lab.ps1 -Saved` 验证保存两个账号、离线编辑与移除、重启后分别连接 SSH 和独立 SFTP。已有加密测试私钥时，可运行 `scripts/ssh-saved-window.ps1`，另外传入 `-ProtectedKey` 与 `-PassphraseFile`。后者是当前用户用 `Export-Clixml` 保存的测试用 PSCredential。

已装 WSL 及默认发行版时，可在 Windows PowerShell 5.1 中用 `-NoProfile -MTA -File ./scripts/desktop-window.ps1 -Executable <发行版路径> -Wsl` 检查托盘恢复前后的同一 Linux 终端。

用 Windows PowerShell 5.1 的 `-MTA` 运行 `scripts/native-smoke.ps1 -Executable <发行版路径> -CompareSaved`，交替测量空列表及一千条常用连接下的启动时间和空闲资源。

同一环境运行 `scripts/find-window.ps1 -Executable <发行版路径> -Measure`，可测量查找 8,000 行的响应时间，以及打开、关闭查找前后的进程资源。

`scripts/local-window.ps1 -Executable <发行版路径> -MeasureIdle` 依次测量连接页、静止 PowerShell 和最小化后的 ztermy 进程。每次先静置 6 秒再采样 16 秒，记录单核 CPU、每秒百万处理器周期、内存和句柄。仅在同机同环境下对比周期数。静置后由 PowerShell 自行输出色块，采集屏幕像素确认无键鼠输入也能刷新。随后在最小化时写入 16,384 行，恢复后核对最后一行和进程号。运行期间让脚本控制窗口。

`scripts/local-window.ps1 -Executable <发行版路径> -ResourceCycles 100` 在查询 UI 自动化树之前，反复打开 PowerShell，输出 512 行，关闭标签并等待原进程退出。预热 5 轮后每 10 轮和末轮记录 ztermy 的私有内存、工作集、句柄及空闲 CPU。测试窗口需能收到 Ctrl+Shift+Space 和 Ctrl+Shift+W。

`scripts/local-window.ps1 -Executable <发行版路径> -MeasureTabs Paced` 打开 12 个 PowerShell。11 个后台每写 64 行等待 15 ms，改用 `-MeasureTabs Saturated` 可连续写入。脚本记录前台字符、命令和 Ctrl+Tab 切换延迟，核对每路进度、末行与进程退出。字符和命令的 P95 预算均为 50 ms。

`cargo bench --locked --bench history_find --target x86_64-pc-windows-msvc` 单独测量一百万字符软折行记录的建索引、定位及可见匹配计算，并对照连续补入四个字符时重读和复用历史文本的总耗时。

`cargo bench --locked --bench terminal_paths --target x86_64-pc-windows-msvc` 测量 SSH 路径与诊断定位，并对照带目录与无目录时的网格写入。

在装有 Windows Terminal 的桌面运行 `scripts/compare-terminal.ps1 -Executable <发行版路径>` 可复测同机性能。传入 `-BaselineExecutable <另一份 ztermy 路径>` 可直接比较两个构建。用 Windows PowerShell 5.1 的 `-MTA` 启动脚本，测量期间让测试窗口保持前台。结果含原始延迟上下界、P50、P95，并分别记录终端和本次会话的控制台宿主资源。

`-BeforeIdle` 在静置前增测一轮连续输入。静置后首键单独记在 `echo.first_ms`，连续输入统计从预热结束后开始。`-CadenceMs 89` 按固定周期另测一组，`-EchoSamples` 指定样本数，`cadence.dispatch_lag_ms` 记录每次发键偏离计划的毫秒数。

默认测到桌面取色返回。`-DesktopProbe` 改测目标颜色所在的桌面帧更新时间，需单独编译[测试探针](docs/PROGRESS.md#2026-12-14--m4-按键回显的提交和显示时机)。`desktop_updates` 大于 1 表示该次取色合并了多次桌面更新。

用 `-MottyExecutable <motty.exe 路径>` 对照 Motty 0.4.77。此模式另需 Python 3（含 sqlite3），脚本在独立临时目录生成空白配置，退出后移除。桌面需容纳 1520 × 825 像素客户区。两端行列数不同会停止采样。[本机参数和结果](docs/PROGRESS.md#2026-12-14--m4-同机终端交互对照)。

`-Paced` 在连续按键之外，再测每次回显后停 90 毫秒再按键的延迟，停顿不计入延迟。`-Stream` 追加连续输出 65,536 行的耗时、CPU 和输出结束后的空闲内存。用 `-StreamSamples` 指定每轮的测量次数。

## 常用操作

| 操作 | 入口 |
| --- | --- |
| 标题栏 | Ctrl+Shift+M 打开“会话”，用 ← → 在菜单间切换。Esc 返回原处。拖动空白处移动窗口，双击最大化或还原，右键可选择窗口操作。 |
| 关于 | “关于 → 关于 ztermy”显示应用图标和版本号。点击图标可重播字符显影。“版本信息”在同一弹窗内打开，可复制应用版本、项目提交、构建、目标平台、编译器和 ConPTY 选择策略。 |
| 设置 | 标题栏齿轮或 Ctrl+, 打开。Ctrl+F 查找，Enter 聚焦结果，Esc 先清空搜索再返回。“已修改”显示数量，可逐项重置。分类随滚动高亮，点击可跳转。窄窗导航在顶部。所有窗口立即同步。 |
| 外观与动画 | “常规”可设置程序主题和界面动画，默认采用系统偏好。“终端”可实时预览字体、字号和配色。终端默认跟随程序，也可固定深色。 |
| 会话结束 | 本地 Shell 退出或 SSH 断开后默认保留窗格和内容。在原窗格重启或重连同一主机后，上滚可复制旧输出。设置中可关闭内容保留，或改为自动关闭该窗格。退出应用后不存储输出。 |
| 窗口位置 | 正常退出会记住最后关闭的窗口所在的屏幕、位置、大小和最大化状态。原屏幕不可用时回到主屏，尽量保留大小。 |
| 恢复工作区 | “设置 → 常规 → 恢复工作区”默认关闭，可选询问或自动恢复。下次打开时，窗口、标签和分屏按原布局离线显示。点“启动”或“连接”只打开当前窗格。跳过或切回“不恢复”会清除会话记录。 |
| 新建和关闭 | 双击标签栏空白处、点击加号或 Ctrl+Shift+T 打开首页，登录前关闭可回到来源标签。Ctrl+Shift+W 关闭当前窗格，重命名时关闭正在编辑的标签。点击标签上的 ×、中键单击或从右键菜单关闭整个标签。多窗格或正在传输文件时先确认。 |
| 最后一个标签页 | 默认返回首页，可在“设置 → 常规”改为关闭窗口。拖出最后一个标签后关闭空源窗口。 |
| 窗口置顶 | 点标题栏图钉，或右击标题栏空白处选择“窗口置顶”。仅对当前窗口生效，收至托盘再恢复时保留。新窗口和重启后默认不置顶。 |
| 后台运行 | 在“设置 → 常规”打开“关闭窗口时收至托盘”。左击托盘图标恢复后台窗口，右键可关闭后台窗口。 |
| 关闭窗口 | 未启用托盘时，按 Alt+F4 或点击窗口上的 ×。本窗口有多个运行中的终端或正在传输文件时先确认。Escape 取消。 |
| 再开一个终端 | Ctrl+Shift+D，或右击来源标签选择“再开一个终端”。本机启动同类 Shell，SSH 复用当前连接，免重复登录。新标签有独立的输入和输出，关闭后回到来源标签。 |
| 打开本机 Shell | 从首页选择 PowerShell、命令提示符或 WSL。WSL 从已安装的默认发行版主目录启动。会话中也可从标签栏的下拉按钮或 Ctrl+Shift+Space 打开菜单，用上下键选取，Enter 打开，Escape 返回。 |
| 切换标签页 | 点击标签或按 Ctrl+Tab、Ctrl+Shift+Tab。滚轮只横向滚动标签栏。 |
| 查看窗格 | 悬停分屏标签，或点标签左侧的下拉箭头。位置图标出每个窗格，已知时显示工作目录。点击任一行直接进入该窗格。 |
| [待处理任务](docs/adr/0022-pane-activity.md) | 实心点表示未读，空心点表示已查看、仍在等待。点铃铛跳到对应窗格或文件面板。数字按未读标签计数。程序需主动报告状态，普通终端输出不触发提醒。 |
| 批量关闭 | 右击任一标签，关闭它左侧、右侧、其他或全部标签。范围限于当前窗口。 |
| 排列标签页 | 拖到标签边缘排序，停在栏边可滚动。按 Esc 或点右键取消拖动。Ctrl+Alt+Shift+← / → 移动一位。 |
| 分屏 | Alt+Shift+= 向右、Alt+Shift+- 向下新开同类终端，也可从“自定义布局”选择。拖到另一个终端标签中央松手，直接在右侧并排。停留片刻可展开目标标签，再拖到指定窗格的上、下、左、右侧。 |
| 切换窗格 | 在终端或查找框按 Ctrl+Alt+方向键，切到相邻窗格。到边界停下，反向可原路返回。单窗格时按键交给终端程序。 |
| 放大或还原窗格 | 双击窗格标题、点击标题上的放大按钮或按 Ctrl+Shift+Enter。放大后仍可用 Ctrl+Alt+方向键切换，还原时保留原分屏比例。单窗格按放大键不会提交命令。 |
| 移动窗格 | 拖动窗格标题调整位置，拖回标签栏空白处或按 Ctrl+Alt+Shift+T 成为独立标签。拖动分隔线调整比例，双击恢复均分。 |
| 移到别的窗口 | 把标签或窗格标题拖到桌面，按预览框的位置松手新开窗口。拖回原窗、按 Esc 或右击可撤去预览。也可用“移至新窗口”或 Ctrl+Alt+Shift+N 移出整个标签。拖回同一进程的另一窗口时，放在标签边缘插入，放在终端内按预览分屏。 |
| 工具面板 | 远端文件默认在左，主机目录在右，文件传输在下。已保存的布局优先。从“自定义布局”打开。拖标题到工作区边缘停靠，拖到另一栏的正文合组。拖到标题之间按插入线排序，Esc 或右键取消。 |
| 窄窗 | 有工具打开时，「终端」和各工具临时合在一排。点击切换。点「终端」保留工具和状态栏，拉宽后恢复原来的停靠布局。 |
| 区域和状态栏 | 宽屏可用右上角的区域按钮收起整组。双击分隔条只恢复这一栏的默认尺寸。Ctrl+Shift+B 收起辅助区域或恢复。通过“自定义布局”单独控制状态栏、保存或恢复新标签的默认布局。 |
| 打开主机 | 单击或 Enter 按当前页的协议连接，停靠目录默认 SSH。按 Alt+Enter 在新标签打开另一协议，搜索框中直接使用首个匹配。右键可选 SSH、SFTP 或编辑连接。 |
| 编辑主机 | 选中主机行按 F2。新建页就地编辑，工作区目录新开编辑标签，关闭后回到原会话。 |
| 查找标签页和窗格 | Ctrl+Shift+P，或点标题栏中间的放大镜。用空格组合类型、任务名、账号、主机、目录、状态、消息和退出码，例如 `ssh /var/log`、`等待确认 构建` 或 `cmd 23`。↑↓ 选择，Enter 直达窗格。Esc 先清空搜索，再返回原处。 |
| 快速连接主机 | Ctrl+Shift+H，或在标题栏的搜索面板选「主机」。用名称、账号、分组或 `#标签` 搜索，↑↓ 选择。Enter 新开 SSH，Alt+Enter 或点击文件夹新开独立 SFTP。切回「标签页」保留搜索词。 |
| 区分同一主机上的任务 | 同一账号或 Shell 从第二个会话起编号。双击标签、从右键菜单选择“重命名标签页”，或按 Ctrl+Shift+R 编辑名称。Enter 保存，Escape 撤销，清空恢复默认名称。改名后，分屏标题仍显示登录来源和编号，悬停可看全称。 |
| 核对 SSH 登录目标 | 底栏显示登录账号、主机和非默认端口。分屏时远端文件栏也显示当前连接和编号，悬停可看全名。底栏绿色对勾表示服务器已接受这个标签的 Shell 请求。 |
| [复用会话](docs/adr/0019-native-mux.md)（实验） | 已连接 SSH 后按 Ctrl+Shift+U，或点击底栏的复用图标。每条会话的名称旁显示复用器和版本。输入名称点击新建，选中已分离的会话可接回。F5 刷新，↑↓ 选择。也可在登录前填写“终端选项 → tmux 会话”。 |
| 复用导航 | 当前会话默认展开。可切换布局图和列表，用窗口名、前台程序或 `窗口号.窗格号` 搜索。单击缩略图、双击条目或按 Enter，打开对应窗口并定位到窗格。已打开时直接跳转。“恢复其余”补齐本地缺失的视图。 |
| 复用管理 | 右击或点“…”可单独打开窗格、移至新窗口、隐藏、重命名或管理远端分屏。菜单中新建窗口与拆分只更新远端，Ctrl+Shift+D、Alt+Shift+= 和 Alt+Shift+- 会创建并直接打开新窗口、右侧或下方窗格。 |
| 分离与结束 | 隐藏和分离保留远端进程。“结束远端窗格”或“结束远端窗口”会终止其中的程序。整组结束需先分离。 |
| 端口转发 | 从 SSH 底栏或“会话”菜单打开。选本地、远程或动态（SOCKS5），监听端口留空可自动分配。启动后可复制监听地址。关闭弹窗会继续转发，退出所属终端或断线后停止。 |
| 选取文字 | 拖过终端的上下边缘可跨屏选取，松开即停。Shift+单击延长选区，Alt+拖动可只选表格中的一列。 |
| 回看长日志 | 点击或拖动终端右侧的滚动条。Ctrl+Shift+Page Up / Page Down 翻页，Ctrl+Shift+Home / End 到达首尾，继续输入即回到提示符。备用屏幕或接管鼠标的程序自行处理这些按键。 |
| Shell 补全 | 终端内按 Tab 或 Shift+Tab，由当前程序处理。Ctrl+Tab、Ctrl+Shift+Tab 切换工作区标签。 |
| 终端复制、粘贴 | Ctrl+Shift+C 复制，Ctrl+Shift+V 或 Shift+Insert 粘贴。Ctrl+Insert 有选区时复制，无选区时交给前台程序。Ctrl+C、Ctrl+V 和 Insert 由前台程序处理。 |
| 文本框编辑 | Ctrl+C 或 Ctrl+Insert 复制，Ctrl+X 或 Shift+Delete 剪切。Ctrl+V、Ctrl+Shift+V 和 Shift+Insert 都可粘贴。Ctrl+Z 撤销，Ctrl+Y 或 Ctrl+Shift+Z 重做。 |
| 粘贴资源管理器中的文件 | 每条路径作为一个参数插入。PowerShell 和 CMD 使用各自的引号，WSL 按默认的 `/mnt` 挂载点转换盘符。SSH 仅插入本机路径文字，传文件请通过 SFTP。 |
| [终端按键](docs/adr/0021-keyboard-input.md) | 普通 Shell 可用 Ctrl+/、Ctrl+? 和 Ctrl+2 至 Ctrl+8 发送传统控制字符。前台程序启用 Kitty 键盘消歧后，可区分 Enter、Shift+Enter 和 Ctrl+Enter，具体操作由程序决定。 |
| 右键 | 默认复制选区，无选区时打开菜单。“设置 → 终端”可改为始终菜单或无选区时粘贴，也可开启选中即复制、关闭手动复制后清除选区。 |
| 终端菜单 | 按 Shift+F10 可复制、粘贴、全选或查找。全选包含当前缓冲区的历史。程序接管鼠标时按住 Shift 使用本地选择和右击。 |
| 复制远端程序的文字 | 支持 OSC 52 的程序可以把文字复制到 Windows。若程序接管鼠标，可按住 Shift 拖选，再按 Ctrl+Shift+C。 |
| 粘贴截图到远端 | 在 SSH 标签按 Ctrl+Shift+V 或 Shift+Insert，剪贴板有文字时优先粘贴文字。Alt+V 优先取图片，没有图片时交给前台程序。ztermy 上传图片并粘贴远端路径，Codex 等支持图片路径的输入框会显示附件。 |
| 查找终端内容 | Ctrl+Shift+F、Ctrl+Shift+F3 或点击放大镜。可区分大小写、匹配全字。Enter 或 F3 下一项，加 Shift 上一项。Ctrl+Shift+C 复制匹配原文。点击终端继续输入，查找栏保留。拖动手柄调整位置，更多菜单可开启闲置淡化。查找框内按 Esc 关闭。 |
| 全屏程序里的鼠标 | Vim 启用鼠标后可以点击、拖选和滚动。按住 Shift 拖动可选取终端文字。 |
| 字体与字号 | 在“设置 → 终端”中搜索本机等宽字体，调整默认字号（8 至 48，初始为 15）。外观菜单和终端右键菜单可连续调节，点击中间的数字重置。Ctrl+= 或 Ctrl+滚轮向上放大，Ctrl+- 或 Ctrl+滚轮向下缩小，Ctrl+0 重新跟随默认字号。同一标签重开 Shell 或重连 SSH 时沿用字号。 |
| SSH 断线后继续 | 点击“重新连接”。已保存且未变更的凭据可直接使用。密码或私钥口令未保存、已移除或被替换时，按提示重新填写。取消或失败后仍可查看断线前的输出。 |
| 输入 SSH 地址 | 在主机框输入 `user@host:2222`、`host:2222` 或 `ssh://user@[2001:db8::1]:2222` 后按 Enter。整栏粘贴时直接回填。核对账号和端口后连接。 |
| 保存 SSH 或 SFTP 连接 | 填好资料点“保存连接”，也可以登录后点底部星标。可选的连接名称会用作默认标签名。保存密码或导入私钥及口令后可直接登录。只想保存地址和账号时，选择密码登录并留空密码。 |
| 整理主机 | 新建连接时展开“分组和标签”，输入分组名，或从下拉菜单选已有分组。标签用空格或逗号分隔。窗口较矮时点名称栏的标签图标展开。点击组名或按 ← / → 折叠、展开，顶部按钮可一次操作所有分组。 |
| 移动主机 | 把主机拖到目标组名或该组任一主机上。停在列表上下边缘滚动，Esc 取消。也可右键选择“移动到分组”，在搜索结果中直接换组、移回未分组或创建新组。 |
| 管理分组 | 右键组名可重命名或解散。解散后组内所有主机移到“未分组”，保留连接、标签和凭据。 |
| 搜索主机 | 新建页按 Ctrl+F，或在工作区打开主机目录。按名称、分组、账号、地址、端口、标签组合搜索。点标签图标多选，或输入 `华东 ops #生产 #数据库`，只显示同时匹配的主机。`#` 查所有带标签的主机。搜索覆盖折叠组，Escape 清空后恢复原状。 |
| 常用主机 | 右键主机选“置顶”，让它排在组内前面。点侧栏右上角的“主机范围”切换全部、置顶或最近使用，保留搜索词。最近使用保留 12 个成功登录过的已保存账号，清空后仍可从原分组连接。 |
| 打开或编辑已保存的连接 | Enter 打开首个匹配，↓ 进入结果。在新建页按 F2 或点击铅笔编辑。原账号的密码栏留空保留原密码，填入新值可替换。 |
| 登录前改选账号 | 宽窗可直接点击左栏其他账号，或按 Ctrl+F 回到筛选框。更换账号时清空口令。Escape 返回所选行。 |
| 浏览长连接列表或远端目录 | 拖动滚动条定位。列表内用 Page Up / Page Down 翻页，Home / End 到首尾。滚动后按 ↑ 或 ↓ 从原选中项继续。 |
| 打开目录或传输文件 | 默认单击选中，双击或 Enter 执行。终端文件栏下载时选择保存位置，独立 SFTP 在两栏之间传输。可在“设置 → 文件管理”改为单击打开。 |
| 找最新或最大的文件 | 在文件栏点击“修改时间”或“大小”，再点一次反向排序。只显示可见列的排序入口。目录始终在前，名称排序忽略大小写。悬停查看完整文件名、本机时间和字节数。 |
| 调整远端文件面板宽度 | 拖动与终端相邻的边缘，双击复位。用 Tab 聚焦分隔线后，← / → 移动，Home / End 调到最窄或最宽，Enter 复位。 |
| 本地文件菜单 | 在独立 SFTP 左侧右击本地项，可上传、复制名称或路径、在资源管理器中定位或刷新。 |
| 独立 SFTP | Ctrl+Shift+S 或新建菜单的“SFTP 连接”直接登录。也可点击终端文件栏路径旁的“在独立 SFTP 中打开”，带入当前目录，随后可以关闭原终端。 |
| 双栏多选 | Ctrl+单击或 Ctrl+空格切换选中，Shift+单击或 Shift+方向键连续选择，Ctrl+A 选中本栏筛选范围内的文件和目录。拖动选中项一起传输，拖动未选中项只传该项。Esc 退出多选。 |
| 双栏传输 | F6 换栏，Ctrl+L 编辑路径。选中文件按 Enter 或点击“上传”“下载”，复制到对侧当前目录。也可直接拖到对侧文件夹，拖到文件行或空白处则复制到当前目录。Esc 或右键取消拖动。右击远端文件可选“另存为…”。 |
| 同名文件 | 默认逐项询问，可覆盖、跳过或取消传输。“应用于本批次”只对剩余冲突生效。“不再询问”会记住当前方向的选择，在“设置 → 文件管理 → 同名文件”中可分别将上传和下载改回“询问”。 |
| 从 Windows 上传 | 从资源管理器拖入文件和文件夹。框住文件夹时传入该文件夹，框住整列时传到当前目录。也可在 SSH 文件栏点“上传文件”或“上传文件夹”。 |
| 传输文件夹 | 双栏中选中目录点“上传”或“下载”，也可拖到对侧。SSH 文件栏可右击目录选“下载文件夹…”。保留空目录，合并同名目录，跳过链接、特殊文件和类型冲突。补传时可选择“跳过”并勾选“应用于本批次”。 |
| 编辑远端文本 | 在 SSH 文件栏或独立 SFTP 选中普通文件后按 F4，默认使用内置编辑器。再次打开回到原草稿，保留选区。Ctrl+S 保存，Ctrl+W 关闭。UTF-8 文本上限为 1 MiB、50,000 行、每行 16 KiB。断线或冲突时可以另存到本机。 |
| 用本机编辑器 | 在“设置 → 文件管理 → 自定义编辑器”选取 .exe，选定后 F4 会直接打开该程序。可随时改回内置、记事本或 VS Code。临时使用其他程序时右击文件，选“打开方式 → 选择其他程序…”。 |
| 回传外部编辑 | 保存后在文件栏底部点“上传更改”。同一栏再次打开同一路径会复用副本。编辑多个文件可点数量切换。先保存并关闭外部程序中的文件，再点文件栏底部的 ×，选择保留或删除副本。仅支持 1 MiB 以内的 UTF-8 文本。 |
| 拖到资源管理器 | 从 SSH 文件栏拖出文件或文件夹，独立 SFTP 支持混选。松手后读取目录，保留空目录，跳过链接和特殊文件。按 Esc 或右键取消拖动，同名由资源管理器询问。 |
| 从 SSH 输出定位文件 | 按住 Ctrl，单击带下划线的绝对路径或 `~/` 路径。单引号或双引号内的路径可以含空格。无引号且含空格时，选中完整路径按 Ctrl+Shift+E。目录直接打开，文件定位到所在行，再按 Enter 选择下载位置。 |
| 从报错打开源码 | Ctrl+单击 `src/main.rs:42:5` 或 Python 回溯中的 `File "app.py", line 42`，在内置编辑器定位到对应行。文件已打开时直接跳转，保留未保存的修改。相对路径使用输出时 Shell 经 OSC 7 上报的目录。 |
| 文件栏转到 Shell 目录 | 在附属文件栏按 Ctrl+Shift+L 定位一次，不改变跟随开关。没有目录报告时通过 SSH 查询。Alt+← 返回原位置。 |
| 文件栏跟随 Shell | 单击路径栏的“跟随终端目录”图标开启或关闭跟随。高亮表示已开启。仅对当前窗格生效。可在“设置 → 文件管理”更改新文件栏及重连后的默认值。手动浏览后，下次 Shell 换目录时再跟随。 |
| Shell 转到文件栏目录 | 在附属文件栏点“终端进入此目录”，直接切换当前 Bash 或 Zsh 的目录。输入未提交、程序占用终端或提示符未识别时不发送。浏览目录不会执行命令。 |
| 终端与文件栏往返 | Ctrl+Shift+E 切换焦点，保留筛选、路径、重命名和新建文件夹草稿。窄窗切换到对应页签。终端有选中的路径时优先定位。 |
| 插入远端路径 | 将文件或目录拖到所属 SSH 终端，或在文件行按 Ctrl+Enter。路径按 POSIX Shell 的独立参数引用，不自动执行。仅适用于开启括号粘贴的主屏。 |
| 切换目录 | 双击 `..` 或按 Alt+↑ 返回上级。点上级目录名跳转，点箭头选择子目录，点“…”查看所有上级。在本机路径左端点硬盘图标切换盘符。 |
| 手动输入路径 | 点击当前目录或在文件栏内按 Ctrl+L，输入后按 Enter。远端支持相对路径，本机使用完整路径。按 Esc 或移开焦点取消编辑。 |
| 返回刚才的远端目录 | 在文件面板内按 Alt+← 后退，Alt+→ 前进，也可以用鼠标侧键。Alt+↑ 打开上一级目录。 |
| 按名称找文件 | 在本机或远端文件栏按 Ctrl+F，输入部分文件名。↓ 进入结果，Ctrl+A 选中全部匹配项。Enter 进入目录或传输文件。在筛选框按 Escape 清空，再按一次关闭。 |
| 复制远端路径 | Ctrl+Shift+C 复制选中项的完整路径，右击或按 Shift+F10 还可复制名称。多选时每项一行。“复制为 Shell 参数”将选中项逐个引用，空格分隔。 |
| 新建远端文件 | 在 SSH 文件栏或独立 SFTP 的远端面板按 Ctrl+N，输入名称后按 Enter 创建并编辑。Esc 取消。确认后即使直接关闭编辑器，远端也会保留空文件。 |
| 新建远端文件夹 | 文件面板内按 Ctrl+Shift+N，输入名称后按 Enter 创建并打开。按 Escape 取消。 |
| 重命名远端条目 | 在 SSH 文件栏或独立 SFTP 选中一项，按 F2 或右击选择“重命名”。普通文件默认保留扩展名。Enter 确认，Escape 取消。同名时保留输入，可直接修改。 |
| 终端文件栏传输 | 上下键选择文件，Enter 下载。传输时可在文件名旁取消，也可按 Escape 收起面板回到 Shell，再打开查看进度。 |
| 区分同名传输 | 在“文件传输”中按账号和远端路径核对任务。悬停在文件名或取消按钮上可看完整路径。 |
| 找到下载的文件 | 点完成提示旁的文件夹图标，在资源管理器中选中文件。批量下载可在“文件传输”里逐项定位，独立 SFTP 从右下角打开。 |
| 打开远端符号链接 | 双击带箭头的链接或选中后按 Enter。目录链接打开目标目录，文件链接按链接名另存到本机。 |

同一主机、端口和账号重连后，再次打开“远端文件”会回到上次的目录。要在当前窗格更换连接，请先完成或取消该窗格的传输。若上传中断且远端清理未得到确认，面板保留暂存路径，便于核对服务器上的文件。

同一 SSH 连接上的终端会一起断网。需要独立连接时，用 Ctrl+Shift+T 另行登录。服务器拒绝打开更多终端时，可在新标签点击“重新连接”单独登录。

命名会话使用远端账号的 `tmux -L ztermy`，可用 `tmux -L ztermy ls` 查看。已验证 Linux tmux 3.0a 和 3.3a。每个会话限一个客户端、最多 32 个窗格。关闭最后一个本地视图会分离。直接接回按远端布局打开选中的内容。开启“恢复工作区”后，重启先显示上次的本地混排，手动连接一个窗格可接回同一 tmux 会话的其他离线窗格。恢复可见文字、光标和最近 500 行历史。暂不恢复图片及服务器重启前的进程。

断网后在原窗格点“重新连接”。如果远端只留着此窗格原来的客户端，ztermy 会直接接回。关闭标签或重启后可重新连接同名会话，或用同一账号登录普通 SSH，按 Ctrl+Shift+U 选择“接管”。确认后会断开该会话的旧客户端，保留窗口和进程。若占用者已变更，按 F5 刷新后再选择。

主机指纹保存在 `%LOCALAPPDATA%\ztermy\hosts`，常用连接保存在同级的 `connections.json`。连接名称、分组、标签、主机、账号、私钥来源路径和终端选项可读，密码、私钥内容和口令由 [Windows 当前用户加密保护](https://learn.microsoft.com/en-us/uwp/api/windows.security.cryptography.dataprotection.dataprotectionprovider)。导入后不再依赖原私钥文件。换 Windows 账号需重新填写凭据。可将 `ZTERMY_DATA_DIR` 设为绝对路径来隔离配置。

如果远端 Shell 编辑中文时丢字，运行 `locale charmap` 查看字符集。若显示 `ANSI_X3.4-1968`，在 SSH 连接表单展开“终端选项”，勾选“请求 UTF-8 字符环境”再连接。服务器接受 `LC_CTYPE` 且支持 `C.UTF-8` 时，`locale charmap` 应返回 `UTF-8`。保存连接后下次会沿用此选项。[OpenSSH 环境变量设置](https://man.openbsd.org/sshd_config#AcceptEnv)

### SSH 文件栏跟随终端

跟随默认关闭。开启后，如果 Shell 没有报告目录，文件栏会在原 SSH 连接上另开命令通道，只读查询目录，不在终端输入命令，也不改启动文件。开启跟随、新提示符出现，或提交命令后收到终端输出时按需查询，不定时轮询。普通 Linux OpenSSH 按终端前台进程组定位，支持 Bash 中启动的交互式 zsh，需要 `ps`、`readlink` 和可访问的 `/proc`；原生 tmux 按窗格查询。查询结果可能是符号链接指向的实际目录，而非 Shell 显示的路径。连接限制额外通道、多终端共用连接而无法区分、前台不是 Shell 或查询失败时保留原目录。即使 Shell 未开启括号粘贴也可跟随；慢命令的输出停顿后恢复时会再查一次。独立 SFTP 不跟随。

### 让 Bash 报告当前目录

如果远端已发送 [OSC 7](https://ghostty.org/docs/vt/osc/7)，无需配置。报告中的主机名须为空或与 SSH 连接地址一致。使用 IP 登录时，服务器报告的短主机名可能与连接地址不同。

如果文件栏无法定位 Shell 目录，可将 [ztermy.sh](resources/ztermy.sh) 上传到远端主目录，在 Bash 5.1+ 或 Zsh 中运行 `source ~/ztermy.sh`。脚本在提示符出现前报告目录，只对当前 Shell 生效。

### 在远端 Codex 中显示宠物

SSH 会话能直接绘制 Sixel 图片。Codex CLI 0.177.0 根据 `TERM` 选择图片协议。首次配置 Linux 账号时，在 Windows 的项目根目录运行以下命令，将终端描述装入该账号的 `~/.terminfo`。[Codex 协议选择](https://github.com/openai/codex/blob/rust-v0.177.0/codex-rs/tui/src/terminal_capabilities/images.rs#L183)

```powershell
Get-Content -Raw .\resources\ztermy-sixel.terminfo | ssh user@host 'tic -x -o ~/.terminfo -'
```

在连接表单的“终端选项”中勾选“使用 ztermy-sixel 终端描述”，如果远端 `infocmp` 无法确认描述可用，普通 SSH 自动使用 `xterm-256color`，避免影响 zsh 行编辑。确认描述可用后启动 `codex`，输入 `/pets` 即可选择和预览宠物。

## 项目记录

- [工程与产品约束](AGENTS.md)
- [界面与交互规范](docs/UI.md)
- [里程碑与验收条件](docs/ROADMAP.md)
- [阶段验收记录](docs/PROGRESS.md)
- [技术决策和依赖版本依据](docs/adr/0001-native-rust.md)
- [SSH 会话、终端与传输约定](docs/adr/0002-ssh-workspace.md)
- [本机 Shell 与进程生命周期](docs/adr/0003-local-shell.md)
- [已归档的 Windows 安装方案](docs/adr/0004-windows-installer.md)
- [常用 SSH 连接与存储](docs/adr/0005-saved-ssh-connections.md)
- [SSH 图片粘贴与远端文件保留](docs/adr/0006-ssh-clipboard-images.md)
- [终端图像与资源上限](docs/adr/0007-terminal-sixel.md)
- [任务标签与原生分屏](docs/adr/0008-task-layout.md)
- [工作区工具面板](docs/adr/0010-tool-docks.md)
- [独立 SFTP 工作区](docs/adr/0009-sftp-workspace.md)
- [远端文本编辑与限制](docs/adr/0017-remote-editing.md)
- [SSH 端口转发与监听范围](docs/adr/0018-ssh-port-forwarding.md)
