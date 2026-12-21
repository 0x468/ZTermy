# ADR 0014 · 工作区设置与终端结束

2026-12-14。偏好按常规、终端和文件分组，放进同一张 Kit 对话框。标题栏齿轮和 Ctrl+, 打开，Esc 回到原工作区。外观快捷菜单保留。选项立即生效，无需提交表单。

参考 [Arke 分组](https://github.com/Koimsurai/Arke/blob/588f33030525c7ff498f680277058dc86e836eb7/crates/app/src/workspace/settings_panel/registry.rs#L29)、[Netcatty 终端跟随](https://github.com/binaricat/Netcatty/blob/07f721ba2a2b5670f4c631ba5ae0b9db6cef9d76/components/settings/tabs/SettingsTerminalTab.tsx#L423)和 [Motty 退出条件](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/close_on_end.go#L8)。

## 2026-12-15 · 布局与动效

保留设置弹窗，让用户快速回到原来的输入位置。默认显示全部选项。参考 [Arke 的分组卡片](https://github.com/Koimsurai/Arke/blob/588f33030525c7ff498f680277058dc86e836eb7/crates/app/src/workspace/settings_panel/rows.rs#L169-L226)和 [Motty 的紧凑布局](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/settings_paint.go#L13-L41)，固定顶部搜索和左侧分类。视口宽度小于 760 或高度小于 540 逻辑像素时改用顶部分类。终端拆成外观、鼠标与复制、会话三组。借鉴 [VS Code](https://code.visualstudio.com/docs/configure/settings) 的筛选与重置，直接在导航显示已修改数量。

参考 [Windows Terminal 外观预览](https://github.com/microsoft/terminal/blob/main/src/cascadia/TerminalSettingsEditor/Profiles_Appearance.xaml#L61)和 [Netcatty 样张](https://github.com/binaricat/Netcatty/blob/07f721ba2a2b5670f4c631ba5ae0b9db6cef9d76/components/settings/tabs/SettingsTerminalTabControls.tsx#L271-L314)，用固定字样和 16 色色条对照字体、字号和配色。复用终端的字体与颜色解析，不启动 Shell，也不读取会话内容或会话内的颜色覆盖。

`motion` 保存在 `settings.json`，取 `system`（默认）、`on`、`off`。使用 Kit 全局动画偏好，Windows 系统值在程序启动时读取。分段按钮的选中值立即生效，背景滑块和分类指示条使用主题弹簧动效，布尔值使用 Kit 原生开关。关闭动画时直接到位。搜索框的 Enter 定位首个结果，选项上的 Enter 或空格交给控件处理。Tab 和 Shift+Tab 让焦点所在的分组滚入视口。

## 查找和重置

[后续调整](0020-desktop-workflows.md)将分类改为页内导航。跨分类查找时，按空白分词，同时匹配分类名、设置名和中英文别名。Ctrl+F 聚焦并选中搜索词，Enter 把焦点移到第一个匹配控件，无结果时保留输入。Esc 先交给输入法，再清空查询，最后关闭。参考 [Arke 的分词](https://github.com/Koimsurai/Arke/blob/588f33030525c7ff498f680277058dc86e836eb7/crates/app/src/workspace/settings_panel/search.rs#L283-L331)、[Motty 的空结果](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/settings_search.go#L587-L643)和 [Netcatty 的输入法处理](https://github.com/binaricat/Netcatty/blob/07f721ba2a2b5670f4c631ba5ae0b9db6cef9d76/components/settings/SettingsSearchControl.tsx#L90-L125)。

「已修改」按当前值与默认值的差异筛选。每行的恢复按钮只重置该项，复用与单独修改相同的保存及副作用。选项消失后焦点回到搜索框。查询命中被禁用的「保留终端内容」时同时展示「会话结束后」，允许直接改回保留窗格。筛选条件只在本次设置窗口有效。

## 数据归属

同一进程的窗口共用一份设置。数据目录的 `settings.json` 包含程序外观、工作区恢复方式、默认终端字号、终端跟随开关、选中即复制、结束时是否关闭窗格、保留内容开关、文件单击打开开关和[远端文件 F4 编辑器](0017-remote-editing.md)。`editor` 取 `null`（内置）、`notepad`、`code` 或 `custom`。启动时在后台检测记事本和 VS Code。`custom_editor` 保留用户所选 .exe 的绝对路径。更改默认值保留程序路径，清除当前默认的自定义程序时回到内置。上传与下载分别保存同名偏好。替代 [ADR 0011](0011-window-frame.md) 中的单项外观存储。沿用后台读取、顺序写入、原子替换和退出等待。读失败提示并使用默认值，写失败保留当前选择并允许重试。默认布局由用户主动保存。

## 行为

默认跟随系统，终端默认跟随程序，允许固定深色。切换配色无需重启进程或重建终端。终端程序自行指定的颜色继续由程序控制。

## 终端字体与字号

`font_family` 存储本机等宽字体族名，默认留空并沿用 [ADR 0001](0001-native-rust.md) 的字体选择。启动只核对保存的字体，已卸载时退回默认字体。打开设置后在后台用 DirectWrite 枚举常规字重标记为等宽的字体族，进程内复用结果。复用锁文件中的 [dwrote 0.11.5](https://docs.rs/dwrote/0.11.5/dwrote/struct.Font.html#method.is_monospace)（MPL-2.0，关闭默认特性），避免在 GPUI 缓存中加载所有字体。终端网格、绘制和预编辑共享所选字体，其他控件和 SSH 指纹沿用原字体。

设置中的 `font_size` 是按系统比例绘制的整数字号。范围 8 至 48，初始值 15。沿用 [Motty 的加减与复位](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/settings_paint.go#L557-L560)和 [Netcatty 的边界禁用](https://github.com/binaricat/Netcatty/blob/07f721ba2a2b5670f4c631ba5ae0b9db6cef9d76/components/settings/tabs/SettingsTerminalTab.tsx#L587-L611)。数字框支持键盘直输，允许输入时暂时留空或越界。完成编辑时空值回到最近的有效字号，越界值取最近的边界。

新建、分屏和离线恢复的会话采用当前默认值。单独缩放只保存在会话内，重开、重连和移动窗口时一同保留。即使手动值恰好等于默认值，也由 Ctrl+0 显式解除单独缩放。控件的「重置」只改全局默认值。终端在布局时读取有效字号，沿用现有网格重排和输入法组词处理。

## 右键与复制

`right_click` 默认 `copy_or_menu`，有选区时复制，无选区时打开菜单。`menu` 始终打开菜单。`copy_or_paste` 只在没有选区且会话仍在运行时粘贴，已退出时打开菜单。远端程序接管鼠标和 Shift 临时本地操作的规则不变。

`clear_after_copy` 默认开启。右键、菜单或 Ctrl+Shift+C 复制非空文本后清除选区。自动复制、查找匹配与远端剪贴板写入均不改变选择。

`copy_on_select` 默认关闭，避免拖选用于查找或定位时覆盖剪贴板。开启时，本机与 SSH 终端共用[选区规则](0006-ssh-clipboard-images.md)。[Netcatty 默认值](https://github.com/binaricat/Netcatty/blob/07f721ba2a2b5670f4c631ba5ae0b9db6cef9d76/domain/models/terminal.ts#L575-L579)

## 会话结束

本地 Shell 退出和已建立的 SSH 终端断开采用同一策略。默认保留窗格和内容，便于复制或重连。关闭保留内容后释放旧输出。自动关闭只移除对应会话，最后一个结束后按末标签偏好处理。连接失败保留重试，传输中保留窗格，独立 SFTP 生命周期不变。

保留的输出只在当前进程中。[重启恢复](0015-workspace-history.md)单独设置。
