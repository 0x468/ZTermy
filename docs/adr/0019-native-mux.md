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

- SSH 终端选项留空时只请求原有 PTY 和 Shell。填写会话名后，在远端账号自己的 `tmux -L ztermy` 服务中调用 `new-session -A`。使用独立套接字和空配置，不接管默认 tmux 服务，不安装程序，不增加监听端口。优先查找远端 PATH，其次是 `~/.local/bin`。
- 名称为 1 至 64 位 ASCII 字母、数字、下划线或连字符，禁止以连字符开头。表单和反序列化共用校验。会话存在时接回，不存在时新建。遇到正在使用的会话、多窗口或多窗格时退出附着并报告原因，不抢占原客户端。两个客户端同时附着时，服务端计数可能让两次尝试都返回占用。
- 关闭本地标签、退出客户端或网络断开会释放该客户端。远端 Shell 和前台程序由 tmux 保留。再次登录同一账号和会话名即可接回。正常退出 Shell 会结束这个会话。服务器重启、账号被系统清理或 tmux 服务退出会丢失原进程。复用客户端退出状态单独标识，不充当 Shell 的退出码。
- 只有显式保存的连接才持久化主机默认会话名。离线工作区按窗格保存名称，重连沿用原值。恢复时取当前主机凭据，但窗格原来的空值也必须保留。恢复离线标签不建立网络连接。复制或分屏创建独立普通终端。独立 SFTP 不附着复用会话。
- 同一 SSH 连接上的文件传输、转发和客户端任务仍按原有生命周期管理。复用只保留 tmux 内的进程。

## 协议边界

- 复用握手沿用 SSH 通道的取消和关闭路径。核对名称、客户端数、窗口和窗格数后，用 `refresh-client -C` 同步尺寸，读取活动窗格、光标与模式，再用 `capture-pane -p -e` 获取可见行。根据行数和回复标识解析快照，屏幕里的 `%end` 不作为结束标记。握手超时为 10 秒，单个事件和快照内容各限 4 MiB。
- 仅将目标窗格的 `%output` 解码为终端字节，处理 SSH 分包、八进制转义和多字节文本。输入用定向 `send-keys -H`，按字节编码，单批 512 字节。尺寸更新和键盘输入走同一有序队列。断线不重发旧输入。
- tmux 3.3a 的屏幕捕获缺少括号粘贴模式，未收到程序明确启用信号时，文本粘贴使用 [tmux 自身的模式判断](https://github.com/tmux/tmux/blob/3.3a/cmd-paste-buffer.c#L65-L97)。按 UTF-8 字符边界分块，使用窗格专属缓冲区和 `paste-buffer -p -d`，粘贴完成即删除。普通 SSH 保留既有键盘和剪贴板路径。
- 复用会话使用 tmux 的终端描述。UTF-8 选项只作用于新建的 Shell。接回取可见屏幕及部分模式，不恢复完整历史、图片、待输入命令的本地状态或所有全屏程序的内部状态。

## 后续验证

先评估高输出背压、针对 Vim 等全屏程序的重新绘制和大段粘贴，再考虑将远端窗口、窗格树与本地布局映射。会话列表、明确结束远端任务、多客户端共享和自有远端服务需要单独确认生命周期和交互。
