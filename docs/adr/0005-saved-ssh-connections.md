# ADR 0005 · 常用 SSH 连接

2026-12-13。SSH 与独立 SFTP 共用常用连接。新建页可在连接前保存，登录后也可点击状态栏的星标。单击连接不写入常用连接。宽窗并列显示列表和手动输入，窄窗分段切换。已保存凭据的账号可从列表直接登录。未填密码的账号在打开时询问，Escape 回到选中的条目。

连接由用户名、主机与端口共同标识。新建时遇到同一账号，提示从列表编辑。保持原账号和认证方式时，留空密码或私钥口令可保留原凭据，修改终端选项无需重新导入。换目标时不沿用原密文。移除记录同时移除它的密文，现有会话继续运行。连接时仍校验主机指纹。

每个新建页独立保留筛选词。Ctrl+F 聚焦目录，按空格分隔的关键词共同匹配账号、主机与端口，忽略大小写。Enter 打开首个匹配，向下键进入结果，Escape 清空筛选。临时打开凭据页或编辑常用连接后，返回原主机、端口、用户名和私钥路径草稿。切换账号时清空密码和口令。

### 本机凭据

`connections.json` 记录版本号、端点、认证方式、私钥来源路径、口令提示标志和终端选项。可选的 `protected` 字段包含 Windows [DataProtectionProvider](https://learn.microsoft.com/en-us/uwp/api/windows.security.cryptography.dataprotection.dataprotectionprovider) 以 `LOCAL=user` 保护的密文。保护范围为当前 Windows 用户。同一用户身份下的程序仍能请求解密。密码或私钥文本与口令连同端点和认证方式一起加密。解密时核对目标，防止把一条记录的密文换给另一台主机。私钥直接在内存中解析。

手动登录在后台读取输入，保留一份供星标使用的加密快照。星标保存实际认证所用的材料。只有用户显式保存后才写入磁盘。打开或切换到未连接的 SSH 标签时重新读取列表。后台写入持有独立文件锁，重读最新内容后用同目录的临时文件原子替换。损坏或不支持的格式会显示错误，原始文件保留。

使用 GPUI 已锁定的 [windows 0.62.2](https://crates.io/crates/windows/0.62.2)（MIT 或 Apache-2.0），启用 `Security_Cryptography_DataProtection` 和 `Storage_Streams`。[新版绑定](https://github.com/microsoft/windows-rs/releases/tag/101) 会多引入一组 Windows 依赖。密文在列表和会话间通过 `Arc` 共享。明文缓冲区使用 `Zeroizing`，由后台任务负责读取、加解密与私钥解析。
