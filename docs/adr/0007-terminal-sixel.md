# ADR 0007 · SSH 终端中的 Sixel 图像

远端程序通过 SSH PTY 直接发送图片。选择 Sixel 后，一套 VT 解析器同时拥有文字、图像、光标、普通屏幕与备用屏幕。图像附着在网格单元上，重绘时只提交仍可见的连续片段，局部擦除和历史滚动都沿用网格语义。[DEC 图形规范](https://vt100.net/docs/vt3xx-gp/chapter14.html)

crates.io 的 `alacritty_terminal 0.26.0` 未将 Sixel 交给网格。采用 Apache-2.0 的 `ayosec/alacritty` 图形分支，固定提交 `2c42291c2bce249083cefe9270069121d4affe7c`，关闭默认 features。其解析器为已发布的 `vte-graphics 0.15.0`。当发布版能提供图像单元和纹理生命周期事件时，用同一组桌面像素与文本性能场景复核后切回。[固定提交](https://github.com/ayosec/alacritty/tree/2c42291c2bce249083cefe9270069121d4affe7c/alacritty_terminal/src/graphics) · [解析器发布版](https://crates.io/crates/vte-graphics/0.15.0)

## 图像生命周期与内存

2026-12-14。每个终端对仍有网格引用的图片共用 64 MiB 解码像素预算。单帧最大 4096 × 4096 像素。待绘制与已提交的图片按插入顺序一起计费，超限先淘汰最旧的，已淘汰图像不会在清除新图时恢复。正在解码的帧、GPUI 等待释放的旧纹理、图集与进程其他内存另计。

在[固定源码的本地补丁](../../vendor/alacritty_terminal-0.26.1-dev/src/graphics/queue.rs)中，最后一个单元释放图片时，待绘制像素立即移除。已经交给 GPUI 的图片只发送一次释放通知。渲染按当前网格裁剪，省去每个旧单元的擦除通知。清历史、重新分配行数和退出备用屏时及时清掉被丢弃的行，主屏与仍在历史里的图片继续有效。

同步更新可在解析器内部一次回放多帧，按 SSH 数据包拆分不能约束这段时间的占用。保留上游解析器、调色板和图块合成逻辑。图像补丁限于库清单、`graphics/mod.rs`、`graphics/queue.rs` 和 `term/mod.rs`。上游支持解析阶段的回收和预算控制后，用 `scripts/ssh-window.ps1 -SixelFrames 512` 与透明叠图、备用屏及文字输出回归验证，再移除补丁。

## 终端网格

Windows x64 每格 16 字节，字符与标记始终内联。普通格子直接存前景色与背景色。超链接、下划线颜色、组合字符或图片需要扩展属性，沿用 `Arc` 共享，单格修改时才复制。中文占位、自动换行不拆分共享属性。保持每个终端 10,000 行历史，不持久化网格。

2026-12-14。SSH 目录报告可与多条命令输出同包抵达。传输层保留每个报告结束时的字节位置，按顺序将后续文本关联到对应目录，附属文件栏只接收该包最后一次报告。同步更新中目录发生改变时，先处理缓冲的旧输出。网格行共享目录字符串，随滚动、折行和清除一同更新。同一行混有多个目录的文本时撤销相对定位。行交换使用切片交换，随行结构整体移动。上游提供可随重排移动的行元数据后复查本地补丁。

此补丁改动本地副本的 `term/cell.rs`、光标写入和字段访问。上游能在相同历史容量下达到相当的内存与吞吐时，用长日志、链接、宽字符、组合字符和 Sixel 复测后移除。

## 尺寸与协商

字号或 DPI 改变时，SSH PTY 和终端尺寸查询都采用当前的物理像素。Sixel 解码器在行数或列数改变时更新字格，行列数相同时沿用上一次的解码字格。贴图记录解码时的字格，随当前文字一起缩放。跨屏时新图像的尺寸与清晰度仍需实机验证。

SSH 连接默认请求 `xterm-256color`。实现主动探测的程序可通过主设备属性和 XTSMGRAPHICS 查询图形能力与尺寸。按环境名称选择协议的程序可以使用专属 `ztermy-sixel` 描述，用户在目标账号安装一次，再在该连接的“终端选项”中启用。[XTerm 控制序列](https://invisible-island.net/xterm/ctlseqs/ctlseqs.html#h2-Functions-using-CSI-_-ordered-by-the-final-character_s_) · [Codex CLI 0.177.0](https://github.com/openai/codex/blob/rust-v0.177.0/codex-rs/tui/src/terminal_capabilities/images.rs#L183)
