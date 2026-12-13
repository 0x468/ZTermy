# ADR 0013 · Windows 按需刷新

2026-12-13。通过 GPUI Kit 的 `gpui-fast` 特性选用 Longbridge 维护的 GPUI 分支，保留 Kit 控件、主题、输入和终端绘制逻辑。Windows 使用 [Fast 0.1.22](https://github.com/longbridge/gpui-fast/releases/tag/v0.1.22) 与 D3D11，授权为 Apache-2.0。版本取自现有锁文件。

## 选择依据

[原平台循环](https://github.com/zed-industries/gpui/blob/531fd5df2f7fb9c6f8406f885c5254dfa5755ba9/crates/gpui_platform_windows/src/platform.rs#L466-L518) 在垂直同步后遍历窗口并请求重绘。最小化可以跳过绘制，仍有周期性唤醒。[Fast 平台循环](https://github.com/longbridge/gpui-fast/blob/0790213d2756c158fd254fabfdd1e05550b05173/crates/gpui_windows/src/platform.rs#L486-L537) 在没有请求时等待，唤醒后处理有需求的窗口。[帧调度](https://github.com/longbridge/gpui-fast/blob/0790213d2756c158fd254fabfdd1e05550b05173/crates/gpui_windows/src/fast/frame_schedule.rs) 区分空闲后的首帧与连续帧。设备移除通知不可用时仍会定时检查恢复。应用层继续按输出事件更新终端，后台照常消费 PTY。

## 平台边界

[Kit 清单](https://github.com/longbridge/gpui-kit/blob/38686fcff7d9c1224bfe327c2cf4c4c9d9bd337f/Cargo.toml) 为 Fast 启用 `windows-manifest-provided-by-host`。可执行文件自行嵌入 [Windows 清单](../../packaging/windows/ztermy.manifest)，声明普通用户权限、Windows 10/11 兼容、PerMonitorV2、Segment Heap 和 [Common Controls v6](https://learn.microsoft.com/en-us/windows/win32/controls/cookbook-overview)。缺少清单时本机在进入程序前因 `TaskDialogIndirect` 解析失败，退出码为 `0xC0000139`。

使用 [Kit 的弹层设置](https://github.com/longbridge/gpui-kit/blob/38686fcff7d9c1224bfe327c2cf4c4c9d9bd337f/crates/base/src/beyond_window.rs) 保持菜单、提示和鼠标命中在所属工作区内。独立任务窗口仍有完整的 Windows 标题栏行为。

## 连续输入

Fast 的首帧与连续帧节拍不同。同机对照发现，按键回显后立即再按键时，多等一轮调度会影响打字响应。仅在聚焦终端成功发送输入后记住当前 UI 线程的活动窗口。下一批输出到达时，若窗口仍活动，调用一次 [InvalidateRect](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-invalidaterect) 请求异步重绘。继续由 GPUI 合并绘制，常规通知保证后续输出刷新。失焦或移窗清除请求。多包输出只对首批请求，无法据此判断远端何时回显。

在同一机器用 `scripts/compare-terminal.ps1 -Paced -Stream` 交替比较连续按键、每次停 90 毫秒再输入、突发与持续输出。若后端能直接达到相同响应，移除应用层的重绘请求。

## 微软拼音与窗口缩放

终端绘制时若组词锚点改变，通过 `Window::defer` 在当前绘制结束、输入处理器归还后更新候选框。回调从当前输入处理器查询坐标，不保存旧窗口或旧焦点的坐标。其他控件保留原来的下一帧入口。两条路径共享坐标查询与平台通知。

Windows 后端按窗口记录 [开始组词](https://learn.microsoft.com/en-us/windows/win32/intl/wm-ime-startcomposition) 和 [结束组词](https://learn.microsoft.com/en-us/windows/win32/intl/wm-ime-endcomposition)。在此期间收到 `WM_SIZE`，更新尺寸后立即通过原绘制入口请求一帧，减少后续组词消息读到旧布局的机会。沿用重入保护和帧调度，最小化与普通缩放维持原流程。结束消息继续交给系统处理。

## 本地依赖与退出条件

Cargo 通过 `[patch.crates-io]` 使用下列发布包的本地副本，保留 Apache-2.0 授权和上游清单。源包 SHA-256 与原锁文件一致。

| 包 | SHA-256 | 项目改动 |
| --- | --- | --- |
| [gpui-fast 0.1.22](https://crates.io/crates/gpui-fast/0.1.22) | `0000afd34f9b52f967d3a77ccc6d9c6316b7c8478c3630e4ed6afe4df2633ad3` | 输入法位置更新、窗口控件命中回调、测试平台签名与无交互浮层的绘制范围 |
| [gpui-fast-windows 0.1.22](https://crates.io/crates/gpui-fast-windows/0.1.22) | `9acec2e0b37a3f2368cec3570173e5f70d645d6ac7cd7d5aa4f9bdc88b833878` | `src/events.rs` 和 `src/window.rs` 传递 [Windows 标题栏查询点](0011-window-frame.md)，组词期间缩放时及时绘制。修正自绘标题栏的还原位置，回收纯显示浮层的绘制缓冲 |

只维护 Windows 目标。窗口回调签名变动需要两个包配套使用。上游发布版支持按查询点判断命中时，复测鼠标静止查询、拖动、缩放和跨窗口操作，移除这组补丁。输入法更新可独立通过快速缩窗组词测试后移除。每个包不再需要改动时移除相应副本、路径覆盖和 Git 属性，恢复注册表锁定。

[拖出窗口](0012-window-handoff.md)会在指针移动时反复重画。无命中区域的浮层按当前画面移动，避免把沿途经过的区域都并入绘制缓冲。隐藏时保留窗口句柄供复用，释放无交互浮层的 DirectComposition 资源。带交互的弹出菜单沿用上游策略。自绘标题栏已将客户区延伸到顶部，还原位置换算时只在底部计入垂直边框。上游可在连续拖动时保持绘制尺寸并在隐藏后释放缓冲，且还原坐标与客户区一致时，复测屏幕边缘、标题栏和重复取消后分别移除补丁。

## 复核

升级前后对照登录页、Shell 和最小化时的周期与内存。用无键盘输入的 Shell 输出核对唤醒，用屏幕像素对照回显和连续输出。复测跨窗拖动、标题栏、菜单、输入法及 Sixel。官方引擎具备同等按需刷新能力后，按相同工作负载重新比较资源、响应和维护成本。[实机记录](../PROGRESS.md)
