# ADR 0016 · 拖出远端文件

2026-12-14。把 SSH 文件栏的单个普通文件或独立 SFTP 的远端选区复制到资源管理器。目录、链接和断点续传不在本次范围。

## 交接与落盘

拖动开始时固定来源、原始名称与已知大小。窗口内继续使用 GPUI 的终端路径插入和双栏传输。当指针离开客户区且下方窗口属于其他进程时，释放鼠标捕获，交给 Windows。按 Esc 或右键取消。交接后回到应用内要取消再拖。

通过 [Windows Shell 虚拟文件格式](https://learn.microsoft.com/en-us/windows/win32/shell/clipboard) 提供名称清单和按序号请求的内容流。目标请求内容时才从原 SFTP 通道打开文件。每次打开独立定位，重复读取同一段不累计进度。复用普通下载的文件名和大小检查。已知大小变化、提前结束或断线时返回失败，不把截短的文件当成成功。无效名称提示另存。

资源管理器负责保存、重名选择及残留清理。只允许复制。传输中心在目标打开内容后才记录本次交接。接收方没有提供最终路径，省略定位文件操作。

## 线程与取消

[专用调度线程](https://learn.microsoft.com/en-us/uwp/api/windows.system.dispatcherqueuecontroller.createondedicatedthread)运行 OLE 拖动和同步读接口，网络请求沿用现有 Tokio 运行时。拖动期间临时[共享输入队列](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-attachthreadinput)，交接后解除。取消或关闭文件视图会唤醒阻塞的读取。异步接收方仍需回调 [EndOperation](https://learn.microsoft.com/en-us/windows/win32/api/shldisp/nf-shldisp-idataobjectasynccapability-endoperation)，保留调度线程至该操作结束。

## 依赖

采用 [virtual-file-transfer 0.1.0](https://crates.io/crates/virtual-file-transfer/0.1.0)（MIT）。[上游发布](https://github.com/hrtkysd/virtual-file-transfer/releases/tag/v0.1.0) 对应 `3ad2e7aac365213dddd12e7ea91786afab608d37`。该库封装 COM 流和异步生命周期，沿用现有 windows 0.62.2。关闭可选的 spool 功能，不预下载到临时文件。

本地副本使用发布包的原始清单、源码、说明和许可证。仅修改 Windows 的 `drag_drop.rs` 与 `drop_source.rs`，让 [QueryContinueDrag](https://learn.microsoft.com/en-us/windows/win32/api/oleidl/nf-oleidl-idropsource-querycontinuedrag) 响应右键和应用取消信号，并移除标准错误调试输出。待发布版提供相同行为并通过取消、断线和资源管理器实测后删除补丁。
