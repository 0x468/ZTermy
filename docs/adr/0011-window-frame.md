# ADR 0011 · 窗口标题栏与菜单

2026-12-13。窗口顶行集中会话、标签搜索和布局操作，第二行留给任务标签和终端查找。布局和会话的归属沿用 [ADR 0010](0010-tool-docks.md)。

## 交互

用 Kit 的 `TitleBar` 同时创建窗口和绘制顶行。留白保留 Windows 标题栏命中，菜单、任务搜索与布局按钮各自接收点击。最大化按钮保留 `HTMAXBUTTON`，按[微软的贴靠要求](https://learn.microsoft.com/en-us/windows/apps/desktop/modernize/ui/apply-snap-layout-menu)分别验证悬停与 Win+Z。紧凑布局保留任务搜索和布局菜单。[Arke 的拖窗区域](https://github.com/Koimsurai/Arke/blob/588f33030525c7ff498f680277058dc86e836eb7/crates/app/src/workspace/title_bar.rs#L181-L267)

“会话”和“标签页”复用工作区动作，根据当前任务提供选项。Ctrl+Shift+M 打开菜单，F10 留给终端。菜单记住打开前的输入焦点，左右切换沿用它，Esc 返回。重命名时先提交名称再取焦点。打开标签搜索前收起菜单，切换任务后释放旧菜单。[Motty 的菜单上下文](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/menu_bar.go#L16-L89)

“外观”和终端右键菜单共用字号操作。外观针对当前窗格，右键针对被点击的终端。加减保留菜单，数字恢复设置值。关于菜单可直达版本信息，复制内容限构建和程序信息。产品面板打开时字符矩阵逐步显出 Z 并收束为应用图标。点击图标可重播，减少动态效果时直接显示图标。

标题栏中央的切换入口按窗口宽度分配空间。切换任务、连接成功和收起布局按钮均不改变它的宽度。单窗格改名或窄窗工具遮住已命名的终端时，入口补充来源和编号。其余情况显示切换操作，宽窗附快捷键。Windows 窗口标题继续保留来源和名称。

## 外观

“外观”默认跟随系统，也能固定浅色或深色。同一进程共享选项和 Kit 主题。固定后，Windows 外观变化及新建窗口均沿用所选配色。切回跟随系统时立即读取当前外观。[Arke 的外观选择](https://github.com/Koimsurai/Arke/blob/588f33030525c7ff498f680277058dc86e836eb7/crates/app/src/workspace/look.rs#L66-L82) · [Motty 的外观验证](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/appearance_test.go)

外观现与其他偏好一同写入 [工作区设置](0014-settings.md)。切换外观不会保存当前面板布局。

## 应用图标

[矢量源](../../resources/branding/ztermy.svg)沿用本仓库 Qt 分支 `5310f8f` 中 `resources/branding/ztermy-app-icon.svg` 和 `ztermy-app-icon-small.svg` 的图形。保留渐变与路径，去掉底板，将视框从 20 缩到 13，主体宽度占比由 58.5% 提到 90%。提示符改为蓝色以适应浅色背景。所有尺寸保留 Z 内的 `>_` 提示符。

沿用 [GPUI 的加载方式](../../vendor/gpui-fast-windows-0.1.22/src/platform.rs#L1777)，在可执行文件中将 [ICON 资源](https://learn.microsoft.com/en-us/windows/win32/menurc/icon-resource)编号设为 1。所有窗口共享图标。ICO 覆盖 [Windows 的常用尺寸](https://learn.microsoft.com/en-us/windows/apps/design/iconography/app-icon-construction#icon-scaling)。标题栏和关于页共用 ICO 内的 256 像素透明 PNG，保留渐变和提示符。

仅改图时用 PowerShell 7.3 以上和锁文件同版的 resvg 更新两份资源。日常构建直接嵌入产物。

从关于页打开版本信息时在同一弹窗内切换，关闭后焦点回到原工作区。版本信息与复制内容分别列出项目提交和 Rust 编译器版本。Git 检出构建读取当前提交短号，源码包缺少仓库信息时省略这一行。

```powershell
cargo install resvg --version "=0.49.0" --locked --root .local/icon-tools --target x86_64-pc-windows-msvc
./scripts/update-icon.ps1 -Renderer ./.local/icon-tools/bin/resvg.exe
```

## Windows 边界

Windows 的 [WM_NCHITTEST](https://learn.microsoft.com/en-us/windows/win32/inputdev/wm-nchittest) 会在鼠标移动消息前到达，也可以查询指针以外的位置。按消息的有符号屏幕坐标转换到客户区，再用当前窗口比例换算为逻辑坐标。上沿缩放优先。标题按钮和拖动区以外的点直接返回，区内按上一帧的裁剪和遮挡判断，保留菜单、切换器与布局按钮的点击区域。查询不改变悬停状态。

GPUI Fast 0.1.22 的 Windows 回调没有坐标参数。项目在[本地依赖](0013-window-refresh.md)中把查询位置传到实际注册的窗口回调。验收时让鼠标停在留白，交替询问三个应用控件、拖动区和三个系统按钮，另用真实鼠标验证拖窗、还原和贴靠入口。

Alt+Space 沿用 Windows 系统菜单。当前 GPUI 在 Windows 的自绘标题栏上未提供右键系统菜单，留白右键用 Kit 提供最小化、最大化或还原、关闭窗口。

标题栏菜单、窗口关闭按钮和 Alt+F4 共用关闭检查。参考 [Windows Terminal 的关窗确认](https://learn.microsoft.com/en-us/windows/terminal/customize-settings/actions#close-window)，按此窗口将结束的终端数量提示。两个及以上需确认，包括后台标签、放大时不可见的窗格和共用连接的独立 SSH 终端。空白表单、已退出的终端和独立文件浏览不计入。任何文件传输被中断都须明确确认，多个终端和传输合并为一次决策。取消后回到原输入位置。

锁定版本的 [GPUI Windows 实现](https://github.com/longbridge/gpui-fast/blob/0790213d2756c158fd254fabfdd1e05550b05173/crates/gpui_windows/src/window.rs#L982-L992) 对可见窗口调用 `zoom()` 只会最大化。仅右键还原需通过 [WinSafe](https://crates.io/crates/winsafe/0.0.29) 调用 [ShowWindowAsync](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-showwindowasync)。在该窗口活动时向当前 UI 线程的活动窗口请求还原。系统拒绝时提示错误。GPUI 提供可用的还原接口后移除此处的系统调用。

WinSafe 0.0.29 为 MIT 授权，仅启用 `user` 及所需的 `kernel`，无新增传递依赖。核对 [上游提交](https://github.com/rodrigocfd/winsafe/commits/71ed88c2a0d18b03ee452f6d4261f4c22f443483/)、crates.io 和 OSV，查询时该版本未撤回，未返回公告。
