# 界面与交互规范

## 视觉语言

窗口使用 GPUI Kit 的 TitleBar。窗口移动、缩放、系统菜单快捷键和右上角窗口按钮由 Windows 处理。窗口内的“原生圆角、阴影和动画”指 GPUI Kit 控件随活动主题提供的外观与动效。使用按钮、菜单、对话框或抽屉时直接采用组件提供的样式与过渡。需要组合控件时，共享同一主题的颜色、字体、圆角档位和动效参数。

| 元素 | 项目约定 |
| --- | --- |
| 排版与间距 | 页面标题使用主题 `typography_tokens().xl` 的字号与行高。正文和辅助内容使用组件默认排版。间距使用 Kit/GPUI 的 rem 间距刻度。 |
| 颜色 | 首窗应用所选外观，跟随系统时响应 Windows 外观变化。标签栏、目录与正文使用不同底色，Z Series 品牌始终使用紫色系，深色界面用淡紫、浅色界面用深紫标识主操作、焦点和选择。成功、警告与错误保留语义色。配色集中在 `theme::workspace_colors`，控件取主题语义色。终端沿用当前会话的 ANSI 调色板。 |
| 圆角 | 按钮沿用 Kit 控件圆角。浮层使用对应组件的表面圆角。新增自绘表面从活动主题的半径档位选择。 |
| 阴影 | 阴影表达悬浮层级，由对话框、菜单或浮层组件绘制。主内容和普通文字保持平面。 |
| 动效 | 模态详情采用 `DialogEntrance::FadeSlide`，进退场共享 Kit 的主题时长和缓动。减少动态效果时直接到达最终状态。窗口关闭、普通输入和命令响应即时生效。 |
| 操作层级 | 普通页每个动作有唯一明确名称。详情入口使用轻量按钮，对话框用主按钮完成返回。可访问名称与可见文案一致。 |

## 设计参考

**Arke 用来研究交互。** 在本地源码中先看触发、输入归属和焦点恢复，再用运行窗口核对呈现。例如 Arke 的上下文菜单原地淡入。按 Escape 后，列表立即可以接收方向键，菜单走完淡出。选中命令则当场关闭菜单并执行。设计类似操作时，先写出用户的下一次输入应该落在哪里，再选用 Kit 的组件过渡。模态框继续遵守下文的背景输入约束。[菜单渲染](https://github.com/Koimsurai/Arke/blob/588f33030525c7ff498f680277058dc86e836eb7/crates/app/src/explorer/menu/render.rs#L224) · [键盘与退出行为测试](https://github.com/Koimsurai/Arke/blob/588f33030525c7ff498f680277058dc86e836eb7/crates/app/src/tests/motion.rs#L57)

**Motty 用来研究布局与功能取舍。** 看主任务占用哪块空间、辅助工具属于哪个会话，以及空间收窄时保留哪些操作。例如 Motty 的文件面板在宽窗口停靠，在窄窗口以抽屉打开，两条路径共用同一会话和内容视图。窗格标题旁按可用宽度保留常用操作，其余收进菜单。评估候选功能时，先说明它解决的用户任务和进入、返回的路径，再决定是否纳入当前阶段。[会话文件面板](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/workspace_ui.go#L442) · [窗格操作的收纳](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/workspace_pane_tools.go#L29)

## 交互验收

- 复用管理器的布局图与列表共用跳转和管理动作。64 像素高的缩略图按实际分屏比例划分，前台程序和焦点随窗格显示。单击缩略图直接跳转，条目单击选中、双击或 Enter 打开。当前会话默认展开，搜索临时展开匹配项。会话收起时内容和间距同步消失。
- 关闭混排标签或窗口时区分普通终端与保留在远端的窗格。
- 关于面板在固定的 116 像素高度内显示 29 列、7 行等宽字符，约 1.18 秒后收束为图标并停止请求动画帧。重播不改变版本号和按钮的位置。

- 会话和工具都用 Kit 的 Folder 标签，选中项的底色与正文相连，悬停时保留该底色。分屏或打开工具时，活动标签的底色向下延伸 4 个逻辑像素，再接各区的圆角边框。纯终端收起工具和状态栏后不留图标轨道。
- 单窗格省去重复标题。分屏时每个终端保留独立的标题和圆角框，只突出当前窗格的边框。切换两个同名 SSH 终端时，活动边框、附属文件目录与状态栏应同时指向同一个会话。
- [窗格预览和待处理任务](adr/0022-pane-activity.md)沿用 Kit 浮层样式。悬停 320 毫秒展开，指针从标签移到列表有 150 毫秒宽限。点击下拉箭头可固定，再点或按 Esc 收起。悬停浮层不拦终端按键，滚轮和拖拽让位给标签栏。位置图和切换器使用同一份完整分屏比例。
- 标签上的实心点表示未读，空心点只用于已读但尚在等待的事项。等待用警示色，其他未读用主题色。铃铛只在有待处理项时出现，数字按标签去重。预览和拖放不确认已读。后台传输冲突留在所属文件视图，禁止弹到其他窗格上。
- SSH 终端的「端口转发」在底栏显示规则数，宽度低于 760 时保留图标与提示。隐藏底栏后可从会话菜单进入。弹窗标题指明会话，表单区分本机和远端，规则行显示方向、地址、连接数和最近错误。Esc 关闭并返回终端，停止只作用于所选规则。
- 分屏时在远端文件栏标题右侧显示当前账号、主机和窗格编号，长名称从中间省略，悬停可看全称。宽窗里与文件并组的标签统一用「文件」「主机」「传输」，窄窗四项并列时省去图标。切换时标签和关闭按钮保持原位，文件列表不下移。[Motty 的会话标题](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/workspace_ui.go#L639-L645) · [Arke 的提示绑定](https://github.com/Koimsurai/Arke/blob/588f33030525c7ff498f680277058dc86e836eb7/crates/app/src/workspace/sidebar/tabs.rs#L216-L222)
- 标题栏设置按钮位于布局操作与原生窗口按钮之间。按 Ctrl+, 打开同一对话框。分组内的 Kit 按钮组等宽对齐，自动关闭窗格时禁用内容保留开关，切回保留窗格恢复原值。无搜索词时按 Esc 或点击关闭后，焦点回到原输入位置。会话已结束且原控件消失时转到当前窗格。
- 各分类直接筛选同一组设置控件，搜索和分类栏保持原位。按 Ctrl+F 聚焦搜索框，Enter 到首个匹配控件，Esc 先清空查询。改变过的设置才显示复位图标，复位时保留其他项。窄窗仍保留所有选项、F4 标识与键盘入口。
- 分屏标题沿用终端配色，活动标题与默认终端底色相连。所有可见窗格同名时，任务名只显示在外层标签。名称不同时，宽度达到 280 个逻辑像素的窗格在来源和编号后显示任务名。两段分别从中间省略，编号、退出图标和操作按钮独立占位。即使同名，放大和关闭按钮的辅助名称也应能区分会话。[Motty 的标题排布](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/terminal_paint.go#L391-L458) · [Arke 的主次文本](https://github.com/Koimsurai/Arke/blob/588f33030525c7ff498f680277058dc86e836eb7/crates/app/src/workspace/sidebar/tabs.rs#L118-L148)
- 左右侧栏通高，底部面板只占两栏之间的宽度。状态栏位于三者下方，底色与标签栏一致。宽屏的区域开关按左栏、布局菜单、底栏、右栏排列。没有工具归属的区域可由拖放重新启用。
- 工具拖到标题栏时，标签左半区表示插到前面，右半区表示插到后面。插入线与会话标签共用同一套落点计算。拖向其他栏的正文时预览新的区域，放下后追加到组尾。收起整组后再展开，成员、顺序与选中项保留。
- 双击分隔条或聚焦后按 Enter 恢复所在区域的默认宽度或高度。窄窗把「终端」和已打开的工具临时并组，保留当前输入位置，终端固定在首位。点击切换，返回终端后可继续输入。拉宽后恢复原分组和尺寸。
- 任务和工具标签共用 Kit 的横向滚动，滚轮保持当前选择。应用内拖放可按 Esc 或点右键取消，取消手势不传给终端或右键菜单。
- 可以移出时，在桌面显示主题主色的半透明圆角框和带图标的标题，框的位置与松手后新窗口的客户区一致。框内不重复绘制终端内容，鼠标穿透预览。进入已有窗口立即改用对应的标签或分屏落点。[Motty 的窗外拖动](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/tab_drag.go#L283-L315) · [Arke 的内外预览切换](https://github.com/Koimsurai/Arke/blob/588f33030525c7ff498f680277058dc86e836eb7/crates/app/src/explorer/dnd.rs#L886-L895)
- 并排和上下排列的工作区沿用同一组尺寸。区域间距 6 个逻辑像素，外边框 1 个逻辑像素，外圆角取 Kit 主题。静止时缝隙留空。收起区域时同时释放对应的间距与拖动热区。
- 分隔条悬停和拖动时沿用主题主色，深色主题不透明度 50%，浅色主题 75%。仅当前缝隙高亮，避免与活动终端的细边框混淆。
- 在区域内松开分隔条时，以松手位置确定最终尺寸。即使系统合并了移动事件，分隔条也应跟到落点。各区域仍按自己的最小、最大尺寸限制移动范围。
- 拖动分隔条改变终端网格时，在受影响的窗格中央显示「列数 × 行数」。提示允许点到下方终端，最后一次变化后停留 500 毫秒。Kit 控制 80 毫秒的淡入淡出，遵循减少动态效果设置。首次打开、移动标签和键入命令不触发。切换窗格时，边框、标签、窗口标题与键盘焦点同步，无需再移动鼠标或输入。
- 指针移动时，外栏之间出现三个居中的 2 像素圆点，圆心相隔 5 像素。静止 2 秒后淡出。终端分屏和独立 SFTP 内部省略圆点。悬停 300 毫秒后，当前缝隙亮起 4 像素宽的圆头色条。按下立即高亮，拖出热区仍跟随当前分隔条。指针离窗或双击复位后离开命中范围时，高亮淡出。指针再次进入窗口时不闪回。键盘焦点单独显示。保留 Kit 的命中区、原生拖动状态及减少动态效果设置。[VS Code 的外栏圆点](https://github.com/microsoft/vscode/blob/c1c08d4bc39acf595a956a93846b9cd257d466af/src/vs/workbench/contrib/modernUI/browser/media/sashHandles.css#L30-L89) · [悬停与拖动](https://github.com/microsoft/vscode/blob/c1c08d4bc39acf595a956a93846b9cd257d466af/src/vs/base/browser/ui/sash/sash.ts#L510-L647)
- 拖动标签两端显示排序插入线，中央显示合并目标。拖到终端时高亮落下后的区域。松开才改变终端尺寸，Escape 保留原布局和焦点。拖动分隔线仅改变对应区域，双击恢复该处的均分比例。
- [跨窗拖动](adr/0012-window-handoff.md)时只在指针命中的窗口画预览。插入标记宽 2 个逻辑像素，限于标签栏内。分屏预览按落下后的区域绘制。移到对话框、工具面板或标题栏时清除预览，松手保留原位。
- 切换窗格时同步终端输入、窗口标题、查找、SSH 状态和附属文件栏。进入文件列表、布局菜单或对话框仍沿用最近活动窗格。键盘、辅助技术和鼠标都按同一会话归属验收。
- 独立 SFTP 同时展示本机和远端目录。宽度低于 620 个逻辑像素时上下排列。各方向分别记忆当前标签的分隔比例，双击或 Enter 恢复均分。F6 在两栏间移动焦点。双击或 Enter 打开单个目录，传输按钮和拖动复制目录。附属栏的文件上传和文件夹上传共用 Kit 图标按钮样式。[Motty 的独立上传入口](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/sftp.go#L714)
- 两栏独立多选。Ctrl 切换单项，Shift 以最近的起点连选，Ctrl+A 只选当前筛选结果中的普通文件和目录。传输按钮显示多选数量。窄栏的下载按钮使用图标和数量，保留完整的提示和无障碍名称。切换焦点和改变窗口宽度都保留两栏选区。[Motty 的连选起点](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/sftp.go#L854-L880) · [Arke 的可见项全选](https://github.com/Koimsurai/Arke/blob/588f33030525c7ff498f680277058dc86e836eb7/crates/app/src/explorer/checks.rs#L138-L154)
- 拖动单项时，指针旁显示名称，拖动选区时显示项目数。进入对侧列表后加上「上传」或「下载」。目标是子目录时只框住目录行，目标是当前目录时框住列表。工具栏和滚动条不接受投放。靠近上下边缘连续滚动，移出列表或按 Esc 恢复原位置。预览与放下使用同一套行号和筛选映射。[Motty 的目录落点](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/sftp_paint.go#L789) · [Arke 的预览与投放](https://github.com/Koimsurai/Arke/blob/588f33030525c7ff498f680277058dc86e836eb7/crates/app/src/explorer/dnd.rs#L8-L14)
- 从 Windows 拖入文件时保留系统拖动图标，SSH 文件栏与独立 SFTP 远端列表共用上述目标框。多选上传在文件名前显示当前序号和总数，进度条对应当前文件。结束时在栏底汇总完成、跳过和剩余数量。传输目录时显示已完成文件数和累计字节数。[Motty 的外部文件投放](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/sftp_drop.go#L224-L250) · [Arke 的外部拖放反馈](https://github.com/Koimsurai/Arke/blob/588f33030525c7ff498f680277058dc86e836eb7/crates/app/src/explorer/dnd.rs#L1555-L1586)
- 从远端列表拖动文件或目录到窗外其他程序时改用 Windows 复制光标，按 Esc 或右键取消。资源管理器处理重名和目标选择。松手后开始读取目录或文件时才计入传输记录，记录里不提供未知落点的定位按钮。[Motty 的拖出交接](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/sftp_drag_move.go#L439) · [Arke 的按需读取](https://github.com/Koimsurai/Arke/blob/588f33030525c7ff498f680277058dc86e836eb7/crates/app/src/platform/windows/remote_clip.rs#L1020)

- [标题栏](adr/0011-window-frame.md)保留“会话”“标签页”“外观”“关于”四个菜单。中央切换入口随窗口连续缩放，已命名会话没有可见窗格标题时补充来源。最窄时菜单和切换入口之间仍可拖窗和右击。窄窗将布局开关收进菜单。左右侧栏和底部面板各自停靠，状态栏单独控制。底部面板承载可操作内容，状态栏显示当前会话信息。各区可以完全隐藏。收起所有辅助区时，标题栏仍能恢复布局。新窗口复用相同框架。参考 [VS Code 的布局控制](https://code.visualstudio.com/docs/configure/custom-layout)。
- [恢复工作区](adr/0015-workspace-history.md)使用 Kit 确认框，显示会话数量和离线状态。Enter 恢复，Esc 跳过。各窗格沿用会话图标，标题优先显示自定义名称，下方显示来源，按钮在同一高度。点击标签或切换窗格只移动焦点。
- 自绘标题栏须在 Windows 11 分别实测悬停最大化按钮和 Win+Z 唤起系统贴靠布局。拖动留白、点击菜单和拖动标签的命中区域分开验证。[Windows 贴靠布局验收依据](https://learn.microsoft.com/en-us/windows/apps/desktop/modernize/ui/apply-snap-layout-menu)

- 主机与分组行高均为 42 个逻辑像素。首行显示连接名称、前两个标签和其余标签的数量，次行显示账号和主机。未命名时首行显示主机，次行显示账号。域名优先保留首段的开头和末尾编号，其余部分从右侧省略。IP 地址整体从中间省略，次行保留非默认端口。宽窗选择已保存账号后，原行高亮，登录框在右侧打开。再次选择当前账号或折叠分组保留正在输入的口令，改选账号、返回或重新筛选时清空。连接中禁用目录。缩窄时若左侧筛选框被隐藏，焦点回到右侧凭据或重试按钮。[Motty 的主机行](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/paint.go#L3068-L3136) · [Arke 的认证切换](https://github.com/Koimsurai/Arke/blob/588f33030525c7ff498f680277058dc86e836eb7/crates/app/src/net_dialog.rs#L876-L938)
- 在主机搜索框输入关键词后，高亮 Enter 即将打开的首个结果，框内显示 SSH 或 SFTP。辅助技术可读取对应协议和完整账号。Alt+Enter 打开另一协议。焦点移至列表时，以当前行为准。
- 已保存连接的凭据页在标题旁保留 SSH 或 SFTP 标记。有连接名称时将账号地址单列在下方，无名称时直接用账号地址作标题。长文本从中间省略，末尾保留非默认端口。悬停标题区查看完整名称和地址。
- 锁和钥匙分别表示密码和私钥登录。悬停可查看完整账号和认证方式。新建页选中、悬停或键盘聚焦时显示另一协议的图标和编辑按钮。F2 仅编辑当前有焦点的可见主机行，新建页就地编辑，停靠目录新开编辑标签。[Arke 的列表操作](https://github.com/Koimsurai/Arke/blob/588f33030525c7ff498f680277058dc86e836eb7/crates/app/src/workspace/saved.rs#L842-L909) · [Motty 的编辑快捷键](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/host_management.go#L1212-L1220)
- 已保存连接和远端文件使用 Kit 纵向滚动条，与虚拟列表共用滚动位置，右侧预留拖动区。Page Up / Page Down 从当前行移动一屏的完整行数，方向键仅在需要时滚动。缩窗时保持焦点行可见。[Motty 的页长计算](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/sftp_window_ui.go#L515-L536) · [Arke 的选中行定位](https://github.com/Koimsurai/Arke/blob/588f33030525c7ff498f680277058dc86e836eb7/crates/app/src/explorer/selection.rs#L291-L323)
- 没有已保存主机时，登录表单居中，本机入口放在表单下方。首次保存后，宽窗左栏有独立圆角边框，顶部固定主机数量和搜索，底部固定本机入口，中间的列表与右侧表单独立滚动。窄窗将目录、新建 SSH、新建 SFTP 合为一排。其余布局使用 Kit 下划线标签选择 SSH 终端或 SFTP 文件。进入手动表单时聚焦主机，回到目录时聚焦搜索框。切换视图或打开本机 Shell 后保留草稿。[Motty 的主机工具栏](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/paint.go#L2059-L2104) · [Motty 的分栏宽度](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/host_side.go#L89-L130)
- 主页和主机目录共用分组、标签菜单与键盘导航。点击组头或用左右键折叠和展开，主机行按左键回到组头。搜索平铺匹配项，在全部主机中清空时恢复分组。标签菜单可连续增减条件，保留已输入的关键词。
- 常规新建页先填主机、认证和凭据，名称旁的“分组和标签”按需展开，编辑已保存连接时直接显示。矮窗用名称框中的标签图标展开。展开行随表单宽度等分两列，常规窗口与用户名和密码对齐，矮窗与用户名和名称对齐。验收时检查两列可编辑区域和右边界。
- 主机范围用一个菜单切换。默认显示全部主机，置顶项在本组靠前并带图钉。切至置顶或最近时，按钮改用图钉或历史图标，结果跨组平铺。保留搜索条件并聚焦搜索框。取消最后一个置顶时保留所选范围，焦点回到搜索框。
- 标题栏搜索在「标签页」与「主机」之间原位切换，保留搜索词。主机模式按置顶、最近使用和其余账号去重排列，沿用侧栏行样式，右侧文件夹独立打开 SFTP。键盘选中项被滚出视口时，第一次确认只将它滚回。空结果不执行连接。Esc 依次交给输入法、清空搜索、退出面板。
- 拖动已保存主机时，高亮不同组的组头或组内目标行，浮层显示来源和目标。上下边缘可连续滚动，取消后恢复滚动位置。放下后展开目标组并显示移入的主机。搜索结果通过右键换组，保留搜索词。所有主机行的右键菜单都提供打开 SSH、打开 SFTP 和编辑连接。
- 登录页按客户区高度安排标签和输入框。最小窗口展开终端选项后，私钥口令、错误和连接操作仍须完整可见。错误最多显示两行，悬停可读全文，编辑后清除。缩窄时保留进行中的手动连接与取消按钮，列表变矮时保持键盘选中的账号可见。[Arke 的连接表单](https://github.com/Koimsurai/Arke/blob/588f33030525c7ff498f680277058dc86e836eb7/crates/app/src/net_dialog.rs#L885-L904) · [Motty 的错误与操作区](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/paint.go#L3884-L3903)
- 键盘可以通过 Tab 导航并激活主要动作。Escape 关闭最上层模态框，焦点返回触发控件。点击、键盘和辅助技术触发同一应用操作。
- Kit 输入框聚焦、编辑或移动插入点后按默认节奏闪烁，静置 5 秒后插入点保持可见。终端网格的光标由会话单独绘制。
- 程序开启终端焦点报告后，键盘移出或返回终端时各通知一次。切换标签、进入查找框和切换 Windows 窗口遵循同一规则。终端失焦时，可见的光标显示为空心。焦点通知本身保留滚动位置和选区。[xterm 焦点协议](https://invisible-island.net/xterm/ctlseqs/ctlseqs.html#h2-FocusIn_FocusOut) · [Vim 焦点事件](https://vimhelp.org/term.txt.html#xterm-focus-event)
- 终端右键默认有选区时复制，否则打开 Kit 菜单。可改为始终菜单或无选区时粘贴。手动复制后默认清除选区，自动复制保留高亮。Shift+F10 可随时打开菜单，无选区时禁用复制，已退出时禁用粘贴。Esc 和窗口缩放都关闭菜单并把焦点还给原窗格。
- 终端字体使用 Kit 可搜索选择器。新字体立即作用于所有终端、网格测量与输入法预编辑。设置列表随高度滚动，搜索和分类留在原位。
- 「选中即复制」默认关闭。开启后只在本地鼠标选择结束时写入一次，失焦中断拖动。程序接管鼠标时，按下鼠标的一刻按住 Shift 可本地选择或右击。拖动中切换 Shift 不转交手势。[Motty 鼠标分派](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/terminal_selection.go#L514-L551)
- 终端类型菜单打开时聚焦第一项。上下键循环移动，Home、End 到达首末项，各项均可由读屏器单独激活。Escape 恢复打开前的焦点，Tab 和 Shift+Tab 关闭菜单并从菜单按钮继续前后导航。
- 右击标签后按 Escape 关闭菜单，焦点回到原控件。“再开一个终端”以被点击的标签为来源，快捷键以当前标签为来源。新标签在来源右侧打开并获得焦点。编号和结束图标保留完整。关闭新标签优先回到仍在的来源标签。[Arke 的标签插入位置](https://github.com/Koimsurai/Arke/blob/588f33030525c7ff498f680277058dc86e836eb7/crates/app/src/workspace/tabs.rs#L455) · [Motty 的同主机入口](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/tab_double_click.go#L43)
- 对话框退出期间继续遮挡背景输入。验证正常动效的中间帧、结束帧，以及减少动态效果时的即时关闭。测试用可控时钟推进动画，实机确认窗口和操作可达性。
- 新交互至少覆盖默认、悬停、键盘焦点、按下与失效时的实际相关状态。在浅色、深色和缩放后检查文字边界、控件命中区、焦点可见性。只把实际完成的组合写入验收记录。
- 界面只显示完成操作所需的信息。长说明、架构与诊断细节进入文档或按需打开的详情。终端输入与渲染优先于装饰效果。
- 终端开始组词即回到当前输入行，组词期间该行保持可见。预编辑与系统候选共用插入位置。靠近右边缘时向左让出组词空间，单行放不下时跟随插入光标。取消清除预编辑，确认才把最终文本交给 Shell。
- 「设置 → 终端」用 Kit NumberInput 调整默认字号，范围 8 至 48，重置为 15。按系统比例绘制。独立缩放的会话按 Ctrl+0 重新跟随。Ctrl+滚轮只缩放指针下的终端。输入法组词期间保留请求，确认或取消后一次应用。标签栏、查找框与远端文件面板沿用界面字号。[Windows Terminal 字号操作](https://learn.microsoft.com/en-us/windows/terminal/customize-settings/actions#adjust-font-size)
- 查找栏浮在终端区右上方，按窗格记忆位置与匹配选项。拖动限于终端区，窄窗分两排。失焦后保持可见，闲置淡化默认关闭。开启后可选 3、5、10 秒，悬停、拖动和聚焦时恢复清晰。
- 只在查找栏有焦点的窗格用实色标记当前匹配，同色弱化其余匹配。焦点在输入框和按钮之间移动时保持高亮，其他窗格保留普通选区。以最终绘制的文字和底色核对对比度，普通字号至少 4.5∶1。[W3C 对比度说明](https://www.w3.org/WAI/WCAG22/Understanding/contrast-minimum.html)
- 连续改变终端行列数时暂停按旧位置高亮。尺寸稳定 100 毫秒后更新结果，期间按 Ctrl+Shift+C 或跳转匹配时立即使用新网格。查找框内的 Ctrl+C 仍复制输入框选区。
- 查找后手动滚动，拖动分隔线或缩放窗口时保留阅读位置，复制仍取当前匹配。改词或跳转时重新跟随匹配。滚动到边界后未移动的手势不改变跟随状态。
- 终端有历史时，Kit 滚动条使用右侧原有留白，滑块取当前终端前景色。输出增加、换屏和控件出现均保持 PTY 宽度。滚动位置可用鼠标、键盘或辅助技术调整。[Motty 的终端滚动条](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/terminal_scrollbar.go#L55) · [Windows 独立滚动控件](https://learn.microsoft.com/en-us/windows/win32/winauto/uiauto-supportscrollbarcontroltype)
- 宽窗中，Kit 分隔线的拖动区放在文件面板内，避开终端滚动条。向终端方向拖动加宽，双击复位。文件名过长时省略中间部分，保留头尾，悬停显示全名。[Motty 的面板上限](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/workspace_ui.go#L118-L122) · [Arke 的拖动与复位](https://github.com/Koimsurai/Arke/blob/588f33030525c7ff498f680277058dc86e836eb7/crates/app/src/explorer/preview.rs#L861-L917)
- 在 SSH 输出上按住 Ctrl，路径和行列号一起高亮，Python 回溯从引号开始高亮到行号末尾。单击其中任一位置，普通路径定位到文件栏，带行号的普通文件直接进入编辑器。同一通道重复打开同一路径会还原原窗口，诊断跳到草稿对应行列，普通打开保留选区。目录读取期间按 Escape 取消。先返回终端或切换任务时，完成定位后不弹出编辑器。
- 远端文本编辑窗口同时显示文件名、所属连接和路径。标题圆点表示未保存，状态栏显示行列、编码和换行。内置编辑用 Ctrl+S 保存。选用外部编辑器时留在文件列表，底部一行显示正在跟踪的副本，检测到更改后提供「上传更改」。窄窗优先保留操作按钮，长路径可悬停查看，需核对的暂存路径可复制。
- SSH 文件栏、独立 SFTP 本机栏和远端栏共用一行面包屑。本机路径左端固定驱动器菜单。先给当前目录和两侧箭头留位。按可用宽度从左侧折叠，父目录名放不下时也收入省略号。当前目录左侧箭头选择同级，右侧箭头选择子目录。名称完整且有余量时显示编辑图标，点击当前目录始终可编辑路径。省略号菜单从近到远列出上层目录，悬停显示完整路径。点击祖先目录直接跳转，箭头菜单勾选当前分支。超过 80 项时按名称每 40 项分组。[Windows 路径导航](https://learn.microsoft.com/en-us/windows/apps/develop/ui/controls/breadcrumbbar) · [Motty 的目录段](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/sftp.go#L3679-L3697) · [Arke 的折叠取舍](https://github.com/Koimsurai/Arke/blob/588f33030525c7ff498f680277058dc86e836eb7/crates/app/src/explorer/path_bar.rs#L1289-L1349)
- 点击当前目录或在面板内按 Ctrl+L 选中地址，Escape 取消编辑并返回当前条目，继续按 Escape 收起面板。地址框失焦时撤销编辑，焦点留给新控件。终端获得焦点时照常接收 Ctrl+L。[Motty 的地址快捷键范围](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/sftp_path.go#L56) · [Arke 的地址编辑焦点](https://github.com/Koimsurai/Arke/blob/588f33030525c7ff498f680277058dc86e836eb7/crates/app/src/explorer/path_edit.rs#L78)
- 远端工具栏左侧依次为后退、前进、上一级，右侧为筛选、刷新、新建文件、新建文件夹。末尾在 SSH 文件栏显示上传文件夹与上传文件，在独立 SFTP 显示下载。后退与前进按钮悬停显示目标路径。Alt+左右只在文件面板内生效，鼠标侧键按指针位置生效。返回长目录时尽量保留选中行的屏幕位置，读取失败后焦点回到原条目。[Motty 的目录历史](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/sftp_history.go#L167-L239) · [Arke 的侧键范围](https://github.com/Koimsurai/Arke/blob/588f33030525c7ff498f680277058dc86e836eb7/crates/app/src/explorer/view.rs#L657-L675)
- 文件类型共用 Kit 图标和主题色。文件夹与远端链接优先按条目类型识别，普通文件按名称区分代码、脚本、配置、密钥、图片、压缩包和文本。
- 普通点击默认只选中，双击打开。文件设置可改为单击打开。按住 Ctrl 或 Shift 选择时，即使先松开修饰键也只改变选区。`..` 固定在表头下，根目录和筛选结果中隐藏。按 ↑ 从首个可打开项移到 `..`，按 ↓ 回到首项。
- 文件栏和面包屑菜单按忽略大小写的名称升序排列。文件栏首次选择修改时间或大小时降序，再点反向。目录在前，缺失数据排在同组末尾。栏宽达到 456 个逻辑像素时展示时间和大小，280 至 455 时保留大小，更窄时只保留名称。只给可见列提供排序入口。收起列不改变已有顺序，拉宽时恢复方向指示。悬停可看完整名称、本机时间和精确字节数。[Motty 的选中项保留](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/sftp_window_sort.go#L43) · [Arke 的表头方向指示](https://github.com/Koimsurai/Arke/blob/588f33030525c7ff498f680277058dc86e836eb7/crates/app/src/explorer/details.rs#L385)
- 远端面板按 Ctrl+N 新建文件。名称框与建目录共用一行，“创建并编辑”确认后选中新文件，焦点直接进入正文。切走时只更新列表。首次保存刷新后保留匹配的筛选和文件行焦点。[Motty 的独占创建](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/sftpclient/client.go#L181-L186) · [Arke 的新条目选择](https://github.com/Koimsurai/Arke/blob/588f33030525c7ff498f680277058dc86e836eb7/crates/app/src/explorer/ops.rs#L2325)
- 在文件面板按 Ctrl+Shift+N，名称框暂用筛选行。Escape 恢复筛选与选择。重名时输入框保留焦点与原名。确认按钮写明“创建并打开”，进入后可直接上传。[Motty 的新建目录入口](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/sftp.go#L719) · [Arke 的文件快捷键](https://github.com/Koimsurai/Arke/blob/588f33030525c7ff498f680277058dc86e836eb7/crates/app/src/explorer/ops.rs#L61) · [Windows 文件资源管理器快捷键](https://support.microsoft.com/en-us/accessibility/windows/keyboard-shortcuts-in-windows)
- 在远端行按 F2 或右击选择“重命名”。普通文件选中最后一个扩展名前的部分，`.env`、目录和链接全选。Enter 或按钮提交，移开焦点不提交。成功后定位新名称，仅当筛选会隐藏它时关闭筛选。[Motty 的改名操作](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/sftp_rename.go#L40-L98) · [Arke 的名称选区](https://github.com/Koimsurai/Arke/blob/588f33030525c7ff498f680277058dc86e836eb7/crates/app/src/explorer/ops.rs#L1965-L2012)
- 本机和远端分别筛选当前目录。Ctrl+F 打开筛选并选中原词。原条目仍匹配时保留选中，否则指向首个可打开项。↓ 进入结果，Enter 打开选中项。输入框内 Escape 依次取消组词、清空、关闭筛选，结果行上 Escape 先取消多选，无多选时退出筛选。文件列表或输入框有焦点时缩窗，保留文件页。切回「终端」后恢复原窗格或查找框，文件页保留选中行和输入草稿。返回文件页时，正在输入就继续输入，已进入结果就恢复行焦点。[Motty 的筛选快捷键](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/sftp_filter.go#L214-L254) · [Arke 的结果激活](https://github.com/Koimsurai/Arke/blob/588f33030525c7ff498f680277058dc86e836eb7/crates/app/src/explorer/sort_filter.rs#L380-L413)
- 右击文件行先选中该行，保持滚动位置。Shift+F10 打开同一个 Kit 菜单。复制、取消或缩窗后焦点回到该行。Ctrl+Shift+C 只在文件行复制路径，终端照常复制选区。[Arke 的右键选择](https://github.com/Koimsurai/Arke/blob/588f33030525c7ff498f680277058dc86e836eb7/crates/app/src/explorer/menu/build.rs#L30-L86) · [Motty 的复制菜单](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/sftp_menu.go#L271-L276) · [Windows 菜单快捷键](https://support.microsoft.com/en-us/accessibility/windows/keyboard-shortcuts-in-windows)
- 从附属文件栏拖动条目时，名称跟随指针，仅在所属终端可接收路径时高亮该区域。Escape 取消，松开插入后焦点回到终端。文件行的 Ctrl+Enter 和「插入路径」执行同一操作。Ctrl+Shift+E 在终端与文件栏间往返，保留筛选和面板位置。[Motty 的路径拖放](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/sftp_drag_move.go#L373-L437) · [Arke 的拖动预览](https://github.com/Koimsurai/Arke/blob/588f33030525c7ff498f680277058dc86e836eb7/crates/app/src/explorer/dnd.rs#L886-L930)
- 文件传输使用 Kit 进度条。总量已知时显示已传字节和总量，超过目录记录的大小时切换为不定进度并保留字节数。窄窗优先留出上传和取消按钮的空间，长文件名可悬停查看。[Windows 进度控件指南](https://learn.microsoft.com/en-us/windows/apps/design/controls/progress-controls)
- 会话标签用 Kit 的 Folder 样式。当前项和悬停项显示关闭按钮，宽标签预留按钮空间，悬停时文字不移动。点击空白占位选中标签。按下关闭按钮后，在按钮内松手才关闭，移出松手取消。关闭后台标签后，终端、查找框或连接字段保留原来的输入焦点。[Arke 的标签交互](https://github.com/Koimsurai/Arke/blob/588f33030525c7ff498f680277058dc86e836eb7/crates/app/src/workspace/tabstrip.rs#L335-L364) · [Motty 的关闭按钮](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/paint.go#L1425-L1444)
- 名称在标签原位编辑，失焦保存，Escape 撤销。编辑结束后当前项回到可见区域。标签和切换面板均保留编号。标签、切换面板和标题栏的长名称从中间省略，保留开头和末尾。悬停标签查看全称和来源。Windows 标题先显示账号和主机或本机 Shell，再显示任务名。[Windows Terminal 的标签命名](https://learn.microsoft.com/en-us/windows/terminal/tips-and-tricks#rename-a-tab) · [Arke 的就地编辑](https://github.com/Koimsurai/Arke/blob/588f33030525c7ff498f680277058dc86e836eb7/crates/app/src/workspace/tab_rename.rs#L35)
- 切换面板按分屏排列逐组列出会话。仅分屏项在右侧显示位置小图，用主题主色标出该行对应的窗格。放大和筛选时保留完整布局，勾选标记只表示当前会话。窄窗为任务和工具预留两排标签的高度，切换面板进出时都避开标签。
- SSH 底栏用 Kit 的 StatusBar。左侧保留登录目标，等待和断线时补充状态文字。长地址从中间省略，悬停与读屏提供全名。窄窗断线时操作另起一行。[Motty 的状态与操作](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/sftp_window_ui.go#L402-L429) · [Arke 的状态语义](https://github.com/Koimsurai/Arke/blob/588f33030525c7ff498f680277058dc86e836eb7/crates/app/src/workspace/render.rs#L456-L472)
- 拖动标签时显示名称。目标标签中间三分之一区域用于合并会话，停留 400 ms 展开目标任务，可继续在具体窗格选择分屏方向。标签其余位置显示排序插入线。预览限制在可见标签栏内。同窗与跨窗拖动都能在栏边停住指针自动滚动，越靠近边缘越快。离开目标栏或取消时还原滚动位置。放下时保留落点附近的标签。后台标签排序保留当前输入焦点。[Arke 的拖动预览](https://github.com/Koimsurai/Arke/blob/588f33030525c7ff498f680277058dc86e836eb7/crates/app/src/workspace/tabdrag.rs#L1-L10) · [Motty 的插入位置](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/tab_drag.go#L381-L394)
- 标签、启动入口和切换面板共用 Kit 图标。服务器加号标识新建连接，服务器标识 SSH，PowerShell 用命令提示符号，CMD 用方框终端。图标不随标题压缩。会话结束后，标签原位显示结束图标，切换面板同时保留来源和结束原因。多词查询时每个字段高亮最长的匹配词。[Motty 的本机终端图标](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/local_shell_icon.go#L49-L86) · [Arke 的标签布局](https://github.com/Koimsurai/Arke/blob/588f33030525c7ff498f680277058dc86e836eb7/crates/app/src/workspace/sidebar/tabs.rs#L334-L356)
- 标签按内容排布，短标题让出空间，长标题最多占 320 个逻辑像素。均分不足 164 或需要横向滚动时改用等宽标签。多项并排以 118 为下限。缩放时优先完整显示正在改名或选中的标签，尽量保留原来的首个可见标签。后台标题降低亮度，悬停显示关闭按钮。关闭后，下一项的关闭按钮保持在原位，指针离栏时重新分配。[Motty 的宽度分配](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/paint.go#L1098-L1105) · [Arke 的连续关闭](https://github.com/Koimsurai/Arke/blob/588f33030525c7ff498f680277058dc86e836eb7/crates/app/src/workspace/tabstrip.rs#L323-L364)
- 切换入口固定在标题栏中央，窗口标题同时保留会话来源与任务名。切换面板用 Kit 的 Command 和 Dialog，沿用主题的圆角、阴影与淡入滑动。打开面板或清空搜索后高亮当前窗格。上下键只移动高亮，确认后才切换，退出时还原输入焦点。[Arke 的浮层](https://github.com/Koimsurai/Arke/blob/588f33030525c7ff498f680277058dc86e836eb7/crates/app/src/workspace/render.rs#L293-L320) · [Motty 的会话定位](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/command_palette.go#L285-L289)

设计与动画细节以上游接口和行为为依据。[Kit 设计指南](https://gpui-kit.com/docs/design-guides/) · [Kit 动画指南](https://gpui-kit.com/docs/animation/) · [Kit 测试指南](https://gpui-kit.com/docs/test/)
