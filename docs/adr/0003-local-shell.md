# ADR 0003 · 本机 Shell

2026-12-14。SSH 主屏改列数时，若光标下方有空白尾行，复用本机的首行定位，先用空行容纳新增折行，放宽时维持同一屏头。滚动历史单独定位。SSH 只改高度、光标已在末行或底部有内容时沿用网格处理。ConPTY 仍按工作区坐标处理扩高，备用屏沿用应用的行列布局。

2026-12-13。ConPTY 在窗口放大后仍相对原工作区定位光标，空行可以留在提示符下方。本机主屏重排时分别跟踪工作区首行与用户正在阅读的首行。用硬换行定位逻辑行，跨入历史的折行从末尾计格，避免依赖已被截断的行首。只用已有网格，保留 SSH 和备用屏的尺寸处理。[Windows Terminal 的重排处理](https://github.com/microsoft/terminal/blob/f88b209f1e57e1d8ca35977260c3cddacccaeb31/src/cascadia/TerminalCore/Terminal.cpp#L341-L473) · [Alacritty 的网格扩展](https://github.com/ayosec/alacritty/blob/2c42291c2bce249083cefe9270069121d4affe7c/alacritty_terminal/src/grid/resize.rs#L43-L69)

2026-12-12。Ctrl+Shift+D 在来源标签右侧启动同类 Shell 的新进程，遵循普通启动的工作目录和初始化规则。两个终端独立运行。与 SSH 共用标签菜单、编号和关闭后返回来源的逻辑。[Windows Terminal 同类快捷键](https://learn.microsoft.com/en-us/windows/terminal/customize-settings/actions#duplicate-tab)

2026-12-11。SSH 管理和本机构建经常交替进行。新建页直接提供 PowerShell、命令提示符和 SSH 表单。启动本机 Shell 会打开独立标签，并保留已填的 SSH 参数。会话中可通过标签栏的类型菜单启动另一种终端，加号打开新建页。Shell 从 Windows 用户目录开始，正常加载用户配置。优先使用 PATH 上的 PowerShell 7，缺少时使用系统 Windows PowerShell。自定义启动命令、WSL 发行版发现和会话复用另行立项。

本机和 SSH 共用输入、终端查询、尺寸更新、渲染与有界输出队列。只有 SSH 会话持有凭据表单和远端文件面板。本机正常退出保留最后输出及 Windows 退出码，可在原位置重新打开。启动或 I/O 失败提供具体原因。关闭标签或窗口结束所属 Windows Job 内的进程。

新建的本机 Shell 通过子进程环境变量 `TERM=xterm-256color` 声明当前视口的类型，SSH 的 PTY 请求使用同一标识。这样从 IDE 或其他终端启动时，使用 terminfo 的程序能选择当前视口的控制序列。[Alacritty 的终端标识](https://github.com/alacritty/alacritty/blob/94e7c8874e526b1e67b349d9ba30ddf81669119e/alacritty_terminal/src/tty/mod.rs#L90-L99)

采用已发布的 `conpty-oxide 0.1.2`（MIT OR Apache-2.0），仅启用 Tokio 接口。它封装系统 ConPTY、异步管道、进程等待和 Job 生命周期，应用沿用共享运行时。上游在此版修正了注册进程观察失败时的清理，并纳入重复创建和输出积压时的回收测试。[版本记录](https://github.com/P4suta/conpty-oxide/blob/v0.1.2/CHANGELOG.md) · [异步会话接口](https://docs.rs/conpty-oxide/0.1.2/conpty_oxide/tokio/index.html) · [Windows 伪控制台](https://learn.microsoft.com/en-us/windows/console/creating-a-pseudoconsole-session)

安装版、源码运行说明与桌面验收均启用 `bundled-conpty`。它们共用经 SHA-256 校验的微软发行包，由上游校验可执行文件旁的 DLL 与宿主配对并缓存结果。独立宿主在本机的长输出和窗口缩放实测中表现更稳定。离线开发与验收可提供固定的 nupkg。普通 Cargo 构建未启用该 feature 时使用系统实现，安装版缺少可用配对时也可回退到系统宿主。[后端选择](https://docs.rs/conpty-oxide/0.1.2/conpty_oxide/struct.ConPtyBackend.html#method.auto) · [同机实测](../PROGRESS.md)
