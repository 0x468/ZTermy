# ADR 0004 · Windows 按用户安装

原方案归档。安装包工作已搁置，旧版本升级兼容已移出范围。

2026-12-11。采用 Windows Installer。单个 x64 MSI 内含程序、应用本地的微软 VC 运行库和第三方告知。安装到 `%LOCALAPPDATA%\Programs\ztermy`，在当前用户的开始菜单和已安装应用中登记。常用连接与已信任主机保存在独立的数据目录，安装程序只管理自己的文件。

Windows Installer 按三个数值字段比较版本。每个对外交付的包使用递增且唯一的安装版本，原始 Cargo 版本写入可执行文件和 `--version`。归档实际交付的 MSI 及其 SHA-256。升级在 `InstallInitialize` 后移除旧产品，后续失败时由同一事务恢复。主动回退时，卸载当前版本再安装归档包。[版本比较](https://learn.microsoft.com/windows/win32/msi/productversion) · [事务中的升级](https://learn.microsoft.com/windows/win32/msi/removeexistingproducts-action)

| 构建输入 | 用途 |
| --- | --- |
| GNOME msitools 的 `wixl 0.106` | 编译安装清单和内嵌文件柜。安装机使用系统的 Windows Installer。[上游源码](https://github.com/GNOME/msitools/tree/v0.106) |
| `embed-resource 3.0.12`（MIT） | 用 Windows SDK 把 Cargo 版本写入可执行文件，供资源管理器和安装器读取。[版本与接口](https://docs.rs/embed-resource/3.0.12/embed_resource/) |
| `cargo-about 0.9.3` | 从 Windows 目标依赖生成告知，追加 AWS-LC 原生代码与 Lucide 图标自带的许可全文。另附固定 Rust 工具链随附的标准库版权清单。[上游版本](https://github.com/EmbarkStudios/cargo-about/releases/tag/0.9.3) · [Rust 版权清单说明](https://github.com/rust-lang/rust/blob/20ddd01716a87c0fcf06ae4752d85a4abc15bcdf/COPYRIGHT) |
| MSVC x64 Redistributable | 从本机 Visual Studio 的分发目录取 `vcruntime140.dll`，随程序放置。随工具链更新重查版本与哈希。[微软分发清单](https://learn.microsoft.com/visualstudio/releases/2026/redistribution) |
| Microsoft.Windows.Console.ConPTY 1.25.261109001 | 锁定 NuGet 包的 SHA-256，取其中匹配的 x64 `conpty.dll` 和 `OpenConsole.exe` 作为一个安装组件。两份文件均已核对微软 Authenticode 签名。第三方告知收录对应上游版本的 MIT 许可证和 NOTICE。[微软包](https://www.nuget.org/packages/Microsoft.Windows.Console.ConPTY/1.25.261109001) · [源版本及告知](https://github.com/microsoft/terminal/tree/f88b209f1e57e1d8ca35977260c3cddacccaeb31) |

每次发布候选用前一份归档 MSI 在干净 Windows 桌面演练，检查开始菜单启动、升级前后的程序哈希、损坏载荷触发的回退与卸载。常用连接和主机指纹分别比对文件哈希。测试包的编号仅用作版本排序。

应用 EXE 使用 MSVC 的确定性链接。复现验证固定输入与工具，重新链接、打包并比较解出文件的 SHA-256。安装事务仍以实际归档的 MSI 为准。[PE 调试目录](https://learn.microsoft.com/en-us/windows/win32/debug/pe-format#the-debug-section) · [Cargo 二进制目标链接参数](https://doc.rust-lang.org/cargo/reference/build-scripts.html#rustc-link-arg-bin)
