# ADR 0007 · SSH 终端中的 Sixel 图像

远端程序通过 SSH PTY 直接发送图片。选择 Sixel 后，一套 VT 解析器同时拥有文字、图像、光标、普通屏幕与备用屏幕。图像附着在网格单元上，重绘时只提交仍可见的连续片段，局部擦除和历史滚动都沿用网格语义。[DEC 图形规范](https://vt100.net/docs/vt3xx-gp/chapter14.html)

crates.io 的 `alacritty_terminal 0.26.0` 未将 Sixel 交给网格。采用 Apache-2.0 的 `ayosec/alacritty` 图形分支，固定提交 `2c42291c2bce249083cefe9270069121d4affe7c`，关闭默认 features。其解析器为已发布的 `vte-graphics 0.15.0`。当发布版能提供图像单元和纹理生命周期事件时，用同一组桌面像素与文本性能场景复核后切回。[固定提交](https://github.com/ayosec/alacritty/tree/2c42291c2bce249083cefe9270069121d4affe7c/alacritty_terminal/src/graphics) · [解析器发布版](https://crates.io/crates/vte-graphics/0.15.0)

解码器限制单帧为 4096 × 4096 像素。每标签保留最多 64 MiB 的已解码图像，超出时先淘汰最早的一幅。历史被清空或标签关闭时释放对应的 GPUI 纹理。普通文字会话沿用原来的绘制路径。

字号或 DPI 改变时，SSH PTY 和终端尺寸查询都采用当前的物理像素。Sixel 解码器在行数或列数改变时更新字格，行列数相同时沿用上一次的解码字格。贴图记录解码时的字格，随当前文字一起缩放。跨屏时新图像的尺寸与清晰度仍需实机验证。

SSH 连接默认请求 `xterm-256color`。实现主动探测的程序可通过主设备属性和 XTSMGRAPHICS 查询图形能力与尺寸。按环境名称选择协议的程序可以使用专属 `ztermy-sixel` 描述，用户在目标账号安装一次，再在该连接的“终端选项”中启用。[XTerm 控制序列](https://invisible-island.net/xterm/ctlseqs/ctlseqs.html#h2-Functions-using-CSI-_-ordered-by-the-final-character_s_) · [Codex CLI 0.177.0](https://github.com/openai/codex/blob/rust-v0.177.0/codex-rs/tui/src/terminal_capabilities/images.rs#L183)
