# ADR 0006 · SSH 终端与 Windows 剪贴板

2026-12-23。按 [Windows Terminal 快捷键](https://learn.microsoft.com/windows/terminal/customize-settings/actions#paste)补齐 Shift+Insert。终端复用 Ctrl+Shift+V，表单、查找与编辑器复用控件的 Ctrl+V 动作。Ctrl+Insert 有终端选区时复制，无选区时透传。终端的 Ctrl+V、Insert 继续透传。终端清除选区前检查 Windows 写入结果，剪贴板被占用时允许直接重试。GPUI 补丁把后端写入结果交给调用者，无需再次读取剪贴板。

按内容优先处理非空文字、资源管理器文件列表、位图。文件列表按启动 Shell 逐项引用，用空格分隔。PowerShell 保留并成对转义[弯引号](https://learn.microsoft.com/powershell/module/microsoft.powershell.core/about/about_quoting_rules)，CMD 使用双引号。WSL 按[默认挂载目录](https://learn.microsoft.com/windows/wsl/wsl-config#automount-settings)映射盘符。SSH 插入本机路径文字，不隐式传输文件。SFTP 复制名称和路径使用明确选区，每项一行。复制为 Shell 参数则逐项引用。取消全部选择后保留剪贴板原文。

tmux 接回时屏幕快照不包含括号粘贴模式。图片上传后的路径和文字共用发送入口。未观察到模式时，按块写入同一条控制命令，最后一块才结束命令。确认目标窗格仍存活后使用独立缓冲和一次 [paste-buffer -p -d](https://github.com/tmux/tmux/blob/3.0a/cmd-paste-buffer.c#L64-L97)。已退出的窗格即使共享连接仍在也不能发起图片上传。

2026-12-14。本机和 SSH 终端共用选区、剪贴板与右键菜单。保留右击复制。无选区时右击打开菜单，Shift+F10 始终打开菜单，该组合键由客户端处理。全选涵盖当前缓冲区含历史，Ctrl+A 仍交给前台程序。菜单与快捷键共用同一组操作，执行粘贴时才读取剪贴板。

用户可开启「选中即复制」。仅终端接管的鼠标选择在有焦点时松开才复制，包含按词、按行和矩形选区。空点击、失焦取消、搜索、全选、重排和程序接管的拖动均不写入。保留已退出会话的内容时仍可复制。

[终端网格补丁](../../vendor/alacritty_terminal-0.26.1-dev/src/term/mod.rs)将选区中的 SGR 8 隐藏文字按单元宽度换为空格，省略附标。换行前的宽字占位取下一行首字。提示符识别仍用原始网格文本。更新网格库时复核这两种读取路径。

2026-12-12。SSH 终端收到 Alt+V 时，Windows 剪贴板有图片就复用下方上传流程。其他情况沿用原按键，保留编辑器的 Meta+V。Ctrl+Shift+V 仍优先粘贴文字。

终端选区通过右键或 Ctrl+Shift+C 复制。程序接管鼠标后自行处理选择和右键，Shift 可以临时切回终端选区。前台程序可以用 OSC 52 的系统剪贴板目标写入 UTF-8 文本。复用终端解析器的 `OnlyCopy` 模式，忽略读取请求、后台会话写入及独立的主选区。每批终端输出只把最后一次写入交给 Windows。[Codex 远端复制](https://github.com/openai/codex/blob/rust-v0.177.0/codex-rs/tui/src/clipboard_copy.rs#L264) · [Alacritty 解析器](https://github.com/ayosec/alacritty/blob/2c42291c2bce249083cefe9270069121d4affe7c/alacritty_terminal/src/term/mod.rs#L1731)

2026-12-11。在 Windows 复制截图后，可以在当前 SSH 终端按 Ctrl+Shift+V，把图片交给远端 TUI。前台程序须能读取与 SFTP 相同的文件系统，并能识别粘贴的文件路径。连接内再次进入容器或另一台主机时，两边的路径可能不同。

Windows 剪贴板含文字时优先沿用文字粘贴。纯位图经 GPUI 取得，在后台转为 PNG。原有 PNG 复用字节，其余支持的栅格格式取首帧并应用图片方向。一次处理至多 32×1024² 像素，源文件和解码像素各限 128 MiB。使用 GPUI 已依赖的 image 0.25.10（MIT 或 Apache-2.0），直接声明 BMP、GIF、JPEG、PNG、WebP 解码，锁文件增加一条直接依赖关系。[image 发行记录](https://github.com/image-rs/image/releases/tag/v0.25.10)

通过当前连接打开 SFTP 子通道，在远端主目录的 `.ztermy-paste`（0700）中以随机文件名及 0600 权限创建图片。写入并关闭成功后，将带必要引号的绝对路径按前台程序协商的粘贴模式送入原终端，保留回车给用户。一个标签同时处理一张图片。点击“取消粘贴”、输入新的终端文字、切换或关闭标签都会取消尚未送入的路径。出错可在会话状态栏读取原因并重试。

消费者可能稍后才打开文件。已经插入的图片保留在服务器上，后续成功粘贴时按服务器时间清理本工具创建且超过七天的图片。取消或放弃交付时立即尝试删除本次文件，断线留下的文件也受上述期限管理。远端程序不获得 Windows 剪贴板读取权限。

Codex 的位图快捷键读取运行 CLI 的系统剪贴板。它也能把一次终端粘贴中的有效图片路径识别为附件。Motty 的 SSH 图片粘贴同样使用 SFTP 和会话内路径。终端输出图像另依赖客户端的 Kitty Graphics 或 Sixel 支持。[Codex 剪贴板读取](https://github.com/openai/codex/blob/rust-v0.177.0/codex-rs/tui/src/clipboard_paste.rs#L176) · [路径识别](https://github.com/openai/codex/blob/rust-v0.177.0/codex-rs/tui/src/bottom_pane/chat_composer/paste_input.rs#L354) · [Motty 的实现](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/paste_image.go#L136) · [Codex 图形协议选择](https://github.com/openai/codex/blob/rust-v0.177.0/codex-rs/tui/src/terminal_capabilities/images.rs#L82)
