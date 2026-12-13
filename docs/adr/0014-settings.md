# ADR 0014 · 工作区设置与终端结束

2026-12-14。偏好按常规、终端和文件分组，放进同一张 Kit 对话框。标题栏齿轮和 Ctrl+, 打开，Esc 回到原工作区。外观快捷菜单保留。选项立即生效，无需提交表单。

参考 [Arke 分组](https://github.com/Koimsurai/Arke/blob/588f33030525c7ff498f680277058dc86e836eb7/crates/app/src/workspace/settings_panel/registry.rs#L29)、[Netcatty 终端跟随](https://github.com/binaricat/Netcatty/blob/07f721ba2a2b5670f4c631ba5ae0b9db6cef9d76/components/settings/tabs/SettingsTerminalTab.tsx#L423)和 [Motty 退出条件](https://github.com/t8y2/motty/blob/07996c418e81f534e6f8cb860aaf398c55242f7e/internal/workbench/close_on_end.go#L8)。选项在最小窗口中一屏可见，暂不增加导航和搜索。

## 数据归属

同一进程的窗口共用一份设置。数据目录的 `settings.json` 包含程序外观、工作区恢复方式、终端跟随开关、结束时是否关闭窗格、保留内容开关和文件单击打开开关。替代 [ADR 0011](0011-window-frame.md) 中的单项外观存储。沿用后台读取、顺序写入、原子替换和退出等待。读失败提示并使用默认值，写失败保留当前选择并允许重试。默认布局由用户主动保存。

## 行为

默认跟随系统，终端默认跟随程序，允许固定深色。切换配色无需重启进程或重建终端。终端程序自行指定的颜色继续由程序控制。

本地 Shell 退出和已建立的 SSH 终端断开采用同一策略。默认保留窗格和内容，便于复制或重连。关闭保留内容后释放旧输出。自动关闭只移除对应会话，最后一个结束后回首页。连接失败保留重试，传输中保留窗格，独立 SFTP 生命周期不变。

保留的输出只在当前进程中。[重启恢复](0015-workspace-history.md)单独设置。
