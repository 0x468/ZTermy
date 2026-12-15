# ADR 0019 · SSH 原生复用会话

2026-12-15，实验分支 `feat/native-mux`。首版选择远端 tmux 持有 PTY，ztermy 实现控制协议、键盘输入和原生终端绘制。Windows 不需要安装 tmux。普通 SSH、独立 SFTP 和本机终端维持原有启动路径。

## 需求和方案

从家里启动远端编译或交互程序，关闭客户端，到公司能重新看到进度，并继续操作同一个进程。跨窗口移交、SSH 连接复用和重启后恢复离线标签各自解决不同问题。进程存活需要远端持有 PTY。

| 参考 | 实现和取舍 |
| --- | --- |
| [Rex 服务端](https://www.superlogical.com/rex/docs/what-is-rex) · [远程访问](https://www.superlogical.com/rex/docs/linux/remote-access) · [会话 API](https://www.superlogical.com/rex/docs/reference/api) | 服务端持有会话、窗口和终端。通过 SSH 访问，附着时先订阅，再对照返回的视图和序号接收新事件。采用远端持有进程和重新附着的分工。自有服务端会带来部署、协议版本和升级成本，暂缓。 |
| [WezTerm](https://wezterm.org/multiplexing.html) | 普通 SSH 和 SSHMUX 分开，后者依赖兼容的远端程序。沿用显式选择，普通连接不探测也不启动远端服务。 |
| [iTerm2](https://iterm2.com/documentation-tmux-integration.html) · [tmux 控制协议](https://github.com/tmux/tmux/wiki/Control-Mode) | 本地 UI 接管窗格呈现，远端输出按 pane ID 区分。iTerm2 可以在已有终端内启动 `-CC`。ztermy 直接开无 PTY 的 SSH exec 通道，选用 `-C`。 |
| [Motty](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/muxsession/muxsession.go) · [Netcatty](https://github.com/binaricat/Netcatty/blob/07f721ba2a2b5670f4c631ba5ae0b9db6cef9d76/domain/systemManager/tmuxShell.ts) | 本地源码中的管理入口负责发现或选择远端会话，附着后走交互终端。可参考会话管理流程。本轮优先让原生终端直接收到窗格输出。 |
| [Zellij](https://zellij.dev/documentation/session-resurrection)、GNU Screen、[dtach](https://github.com/crigler/dtach) | Zellij 还可以序列化布局和命令，重建时重新启动程序。Screen 和 dtach 实测可以在分离后给原进程发输入。首版采用 tmux 提供的窗格标识、屏幕捕获与异步事件。 |

另对照了本地 Rex Beta 0.1.0 build 1541 的两份历史报告。旧版分析提出的服务端终端状态、快照和增量同步值得借鉴。当前行为以公开文档为准。未引入 Rex 二进制、协议依赖或本地报告。tmux 的屏幕捕获不具备 Rex 会话 API 的事件序号保证。

## 生命周期

- 普通 SSH 不探测 tmux。终端选项填写会话名后，在远端账号的 `tmux -L ztermy` 上执行 `new-session -A`。同名接回，无同名则创建。名称限 1 至 64 位 ASCII 字母、数字、下划线或连字符，首位不能是连字符。远端使用空配置，查找 PATH 和 `~/.local/bin`，不修改默认 tmux 服务，不安装软件，不增加监听端口。
- “复用会话”从当前已认证的 SSH 连接开通道。查询、创建、接回、结束各自独立。查询返回当前账号专用服务里的会话。新建遇到重名失败。接回与结束按 tmux 服务进程号、会话 ID、创建时间、名称、窗口与窗格 ID、附着数复核。只允许操作无人使用的目标。结束需二次确认。握手时再次检查名称和附着数，同时尝试的两个客户端可能都收到占用提示。
- 一个控制客户端管理一组远端窗口。每个窗口映射为一个标签，每个 PTY 映射为一个原生终端。读取远端命名窗口的标题。分屏和再开终端分别创建远端窗格和窗口，焦点变化定向选择窗口和窗格。普通连接仍开独立 Shell。拖动调整本机排列，接回时以服务器布局为准。
- 关闭本地视图保留远端进程。最后一个视图关闭时释放控制客户端。显式分离整组会话，保留其他 SSH 标签。正在传输的视图保留在本地。输入 `exit` 结束对应 Shell，最后一个窗格退出后 tmux 删除会话。服务器重启、系统清理账号进程或 tmux 服务退出后，原进程无法恢复。
- 主机的默认会话名只在显式保存时变更。工作区记录在同一应用窗口内为每条控制连接保存一次离线入口，连接时重新取远端布局。恢复页面不会发起网络请求。文件传输、端口转发和独立 SFTP 保留自身生命周期。

## 画面与输入

- [控制通道](https://github.com/tmux/tmux/wiki/Control-Mode)使用无 PTY 的 SSH exec。握手超时 15 秒，最多接入 32 个窗格，初始总网格上限 200 万格。单条事件或单次屏幕捕获限 4 MiB，会话快照合计限 32 MiB。
- 解析带校验和的 `window_layout`，保留多列和嵌套分割比例。按窗格批量读取光标、终端模式、可见行和最多 500 行历史。可见屏幕按行数和命令标识解析，普通输出中的 `%end` 仍是文字。全屏程序背后的主屏按回复标识读取，其高度可能仍是程序启动时的行数。已经捕获的窗格在其余窗格初始化时继续接收增量。
- 每个窗格独立解析 OSC 路径和终端响应。按窗格 ID 路由 `%output`，处理 SSH 分包和八进制转义。界面队列拥塞时按窗格合并输出，保留尺寸事件的相对顺序。额外积压达到 4 MiB 时暂缓读 SSH 数据，输入和分离仍可处理。
- 输入、粘贴、焦点和分离共享一条有序队列，断线不重发。输入用 `send-keys -H`，单批 512 字节。tmux 3.3a 快照缺少括号粘贴标记。程序未重报该模式时，由 [tmux 按 PTY 状态](https://github.com/tmux/tmux/blob/3.3a/cmd-paste-buffer.c#L65-L97)决定。文本沿 UTF-8 字符边界分块，使用窗格专属缓冲区和 `paste-buffer -p -d`。
- 同一窗口的尺寸请求在 16 ms 内合并。共享行列取可容纳的最小值，预留分割线，向远端定向发送 `resize-window` 和 `resize-pane`。按服务器报告的实际网格重排，保留本地字号与像素尺寸。嵌套同向分隔线无法单独选中时沿用 tmux 分配的比例。

## 范围

验证目标为 Linux tmux 3.3a。使用 tmux 提供的终端描述。接回不保证恢复图片、全部历史或所有应用私有模式。不支持多个客户端同时操作同一会话、在线同步外部新建的窗格、跨服务端恢复或自有守护进程。远端布局发生外部变动时，分离再接回可重新读取。
