# ztermy

一个面向 Windows 11 的原生 Rust 桌面终端项目。当前处于工程起步阶段。运行程序可以查看开发版本和构建信息。首个终端工作流将在产品定义阶段确定。

## 在 Windows 上运行

准备 x64 MSVC 工具链、Windows SDK、rustup 和 PowerShell 7。Visual Studio Build Tools 的“使用 C++ 的桌面开发”工作负载提供本机编译工具。rustup 会根据仓库中的 `rust-toolchain.toml` 选择 Rust、rustfmt 和 Clippy 版本。[微软的环境说明](https://learn.microsoft.com/en-us/windows/dev-environment/rust/setup)

从包含 `Cargo.toml` 的项目根目录运行。

```powershell
cargo run --locked --release --target x86_64-pc-windows-msvc
```

默认生成的程序位于 `target/x86_64-pc-windows-msvc/release/ztermy.exe`。双击可打开原生窗口。读取版本时可在 PowerShell 中使用输出管道。

```powershell
./target/x86_64-pc-windows-msvc/release/ztermy.exe --version | Out-String
```

## 验证

```powershell
pwsh -NoProfile -File ./scripts/check.ps1
pwsh -NoProfile -File ./scripts/check.ps1 -Native
```

第一条与 Windows CI 使用同一入口，检查格式、Clippy、测试和 Release 构建。第二条需要已登录的 Windows 桌面，会将同一个 Release EXE 复制到临时空目录，验证窗口、版本、对话框和退出。脚本负责关闭自己启动的进程。

## 项目记录

- [工程与产品约束](AGENTS.md)
- [界面与交互规范](docs/UI.md)
- [里程碑与验收条件](docs/ROADMAP.md)
- [阶段验收记录](docs/PROGRESS.md)
- [技术决策和依赖版本依据](docs/adr/0001-native-rust.md)
