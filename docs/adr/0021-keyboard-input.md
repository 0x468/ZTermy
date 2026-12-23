# ADR 0021 · 快捷键归属和终端键盘协议

2026-12-23

## 动作与焦点

工作区先处理显式注册的快捷键，普通终端输入交给前台程序。窗口动作不会因布局变化而变成终端输入。Ctrl+Shift+Enter 只在有多个窗格时放大或还原，单窗格仍消费这个按键。本地终端保留 Ctrl+Shift+U 和 Ctrl+Shift+E，避免把仅 SSH 可用的动作降为 Ctrl+U 或 Ctrl+E。

GPUI 先派发绑定，再调用视图的按键处理器。在绑定上标记只处理首次按下的动作，分派时消费系统重复事件，避免关闭刚取得焦点的下一个标签。关闭、新建、拆分、窗口脱出和布局切换采用此规则。导航、调整字号和普通输入保留系统重复。剪贴板及文本编辑约定见 [ADR 0006](0006-ssh-clipboard-images.md)。

## 前台程序协商

默认使用传统键序列。Ctrl+2 至 Ctrl+8 依次产生 NUL、ESC、FS、GS、RS、US、DEL。Ctrl+/ 与 Ctrl+_ 同为 US，Ctrl+? 为 DEL。保留普通 Tab、Enter、Ctrl+C 和应用光标键。未协商时 Shift+Enter 和 Ctrl+Enter 仍产生 CR。

根据 [Kitty 键盘协议](https://sw.kovidgoyal.net/kitty/keyboard-protocol/#progressive-enhancement)支持标志 1，即消除转义序列歧义。前台查询当前模式，用设置、压栈和出栈控制生效范围。对请求的标志取实现支持的交集。主屏和备用屏各自保存状态，复位后恢复传统模式。协商后 Shift+Enter 与 Ctrl+Enter 分别为 `CSI 13;2u` 和 `CSI 13;5u`。未修饰的可打印文本继续通过系统输入法输入。

Alacritty 补丁让模式设置、查询和切屏使用同一个栈顶。Windows 键盘布局映射用于恢复标点所含的 Shift 状态。暂不报告按键释放、备用键、全部按键转义和关联文字，GPUI 已合并的同名小键盘按键也不再区分。中间的 Shell、ConPTY 和复用器可自行处理或转换键序列。
