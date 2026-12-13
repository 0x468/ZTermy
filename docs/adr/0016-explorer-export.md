# ADR 0016 · 拖出远端文件

2026-12-14。SSH 文件栏可拖出单个文件或目录，独立 SFTP 可拖出混合选区。只复制，不移动源文件，不续传。

## 交接与落盘

拖动开始时固定来源、原始名称与已知大小。窗口内继续使用 GPUI 的终端路径插入和双栏传输。当指针离开客户区且下方窗口属于其他进程时，释放鼠标捕获，交给 Windows。按 Esc 或右键取消。交接后回到应用内要取消再拖。

通过 [Windows Shell 虚拟文件格式](https://learn.microsoft.com/en-us/windows/win32/shell/clipboard) 提供名称清单和按序号请求的内容流。目标请求内容时才从原 SFTP 通道打开文件。每次打开独立定位，重复读取同一段不累计进度。复用普通下载的文件名和大小检查。已知大小变化、提前结束或断线时返回失败，不把截短的文件当成成功。

资源管理器负责保存、重名选择及残留清理。传输中心在开始遍历目录或打开文件后记录本次交接。接收方没有提供最终路径，省略定位文件操作。

## 目录清单

Windows 11 资源管理器在悬停时会直接请求清单。此时允许探测格式，推迟交付数据，等 [QueryContinueDrag](https://learn.microsoft.com/en-us/windows/win32/api/oleidl/nf-oleidl-idropsource-querycontinuedrag) 返回投放后才响应读取。取消拖动不会扫描目录。仅在悬停时读取数据的第三方接收器不在支持范围内。

首次读取复查所选目录的类型，按层展开，清单本身兼作队列。按 [FILEDESCRIPTORW](https://learn.microsoft.com/en-us/windows/win32/api/shlobj_core/ns-shlobj_core-filedescriptorw) 描述相对路径与目录属性，空目录单列，目录占序号但不提供流。保留同一份清单或失败结果，避免重复请求打乱内容索引。内存随条目和路径长度增长，文件内容按需读取。

逐级校验名称，跳过链接和特殊文件。相对路径超过 259 个 UTF-16 代码单元、名称无效或选区内部重名时整份清单失败。取消时，已发出的目录读取可自行关闭句柄，不再进入下一个目录。

## 线程与取消

[专用调度线程](https://learn.microsoft.com/en-us/uwp/api/windows.system.dispatcherqueuecontroller.createondedicatedthread)运行 OLE 拖动和同步读接口，网络请求沿用现有 Tokio 运行时。拖动期间临时[共享输入队列](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-attachthreadinput)，交接后解除。取消或关闭文件视图会唤醒阻塞的读取。异步接收方仍需回调 [EndOperation](https://learn.microsoft.com/en-us/windows/win32/api/shldisp/nf-shldisp-idataobjectasynccapability-endoperation)，保留调度线程至该操作结束。

## 依赖

采用 [virtual-file-transfer 0.1.0](https://crates.io/crates/virtual-file-transfer/0.1.0)（MIT）。[上游发布](https://github.com/hrtkysd/virtual-file-transfer/releases/tag/v0.1.0) 对应 `3ad2e7aac365213dddd12e7ea91786afab608d37`。该库封装 COM 流和异步生命周期，沿用现有 windows 0.62.2。关闭可选的 spool 功能，不预下载到临时文件。

本地补丁为虚拟文件增加目录属性、父子路径校验和松手后加载的清单。启用 windows 的 `Win32_Storage_FileSystem` 特性取得目录属性常量。保留右键、Esc 与应用主动取消，去除调试输出。待发布版支持以上行为并通过取消、断线和资源管理器实测后删除补丁。
