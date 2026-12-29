# 插件市场与增量更新

## 用户入口

「设置 → 扩展包 → 插件市场」显示可安装或可更新的扩展。点击安装后先下载并校验，在统一预览中选择内容并确认。原有订阅、来源启停、子音源策略、冲突处理和卸载仍在「已安装」管理。导入来源插件后才会按能力显示音乐搜索等入口。市场不会自动安装插件，也不会替用户保存访问凭据。

「设置 → 关于」可检查应用更新。自动检查发现新版时，在顶栏点击「更新」才开始下载。手动检查发现新版时直接下载。下载中可以取消，准备完成后点击「重启以更新」。

## 维护市场

[内置目录](../market/plugins-index.json)与 [GitHub Releases 默认索引](https://github.com/Starway-air/MusicD/releases/latest/download/plugins-index.json) 使用同一份 JSON。构建时只嵌入目录信息。发布流程把这个文件作为独立资产上传。首次打开市场时先加载缓存，再尝试在线刷新。默认索引尚未发布或网络不可用时，仍可浏览随版本提供的目录。离线环境无法下载扩展。

自定义地址写入 `settings.json` 的 `plugin_market_url`。使用不含账户、密码或片段的 HTTPS 地址。请使用公开目录链接。缓存按索引地址的 SHA-256 分开，写入前先验证，再以原子操作替换。解析失败会沿用可用的旧目录，自定义目录不会回退到其他市场。

### 目录字段

| 位置 | 规则 |
| --- | --- |
| 根对象 | `schema_version` 为 1，可省略。可选 `updated_at` 用于显示。必填 `plugins` 数组，最多 512 项，索引不超过 2 MiB。 |
| `id` | 唯一稳定 ID，1 到 160 个英文字母、数字、点、横线或下划线，不能以点开头或结尾。 |
| `name`、`version` | 必填。版本必须可比较，并与下载内容一致。 |
| `package_url`、`size`、`sha256` | 必填。使用固定版本的 HTTPS 文件链接、原始字节数和 64 位十六进制 SHA-256。单包不超过 32 MiB。 |
| `min_app_version` | 可选。当前应用低于所需版本时只展示，不允许安装。 |
| `author`、`category`、`description`、`tags`、`homepage` | 可选。标签为字符串数组，主页须为 HTTPS 链接。 |
| `permissions` | 可选的字符串数组，如 `network`、`musicUrl`、`workflow`。这些值展示发布者的声明，实际能力仍由原插件与工作台宿主控制。 |

新条目优先使用自包含的 `.mdpkg` JSON 或 ZIP，索引 ID 和版本取自包清单。单个 LX、Lyrico 或 Folium 来源可以直接使用插件 ID 和版本。裸 LX 文件按现有本地导入规则从 `@name` 生成身份，保持该名称稳定。多插件、动作或工作流用具有独立包 ID 的 `.mdpkg`。市场包不能引用远程子载荷，包内 `update_url` 不会自动建立订阅。

对已发布的原始文件计算大小和摘要，注意 Git 换行转换会改变这两个值。源码示例固定在不可变的提交路径上。更换示例版本时同步维护 [市场测试](../apps/musicdesk/src/packages/market.rs)和[隔离安装测试](../apps/musicdesk/src/packages/manager.rs)。

```powershell
cargo test -p musicdesk --locked --bin musicdesk market
cargo test -p musicdesk --locked --bin musicdesk published_market_files_match_the_bundled_index -- --ignored --nocapture
```

第二条命令使用应用的 HTTPS 客户端读取目录中列出的扩展文件，检查接收字节数和摘要，不执行安装。

## Windows 更新

[发布流程](../.github/workflows/release.yml)为 Windows x64 同时保留完整便携版和 Inno 安装程序。`update-windows-x64.json` 的顶层 `url`、`size` 和 `sha256` 指向完整 EXE。`installer` 指向完整安装程序。`deltas` 为可选数组，缺失、为空、某条格式损坏或没有合适的基准时，客户端按原类型更新。

| 补丁字段 | 含义 |
| --- | --- |
| `from_version`、`base_sha256` | 适用的已安装版本和当前 EXE 的准确摘要。 |
| `url`、`size`、`sha256` | 补丁的 HTTPS 地址、原始字节数和摘要。 |
| `target_sha256` | 恢复目标必须与顶层完整 EXE 的摘要相同。目标大小从清单顶层读取。 |

服务端从近期稳定发行版中选取最多三个基准，使用 [delta_gen](../apps/musicdesk/examples/delta_gen.rs) 生成 WBD1 并立即还原，与目标逐字节比较。仅保留小于完整 EXE 和安装程序的补丁。缺少基准时保留完整更新。`deltas-windows-x64.json` 只在构建与发布任务之间传递，不进入正式下载列表。发布页使用永久标签链接。

客户端只在新版清单存在候选时读取本地 EXE，确认所在目录可写后选择最小的匹配项。补丁只允许一个名为 `musicdesk.exe` 的目标。解压、复制、差分和插入均有边界校验。下载或还原异常时自动回退到完整包，主动取消时停止。安装前再次核对暂存文件的哈希。便携版保留现有文件名和所在目录。

Windows 替换脚本会等主程序退出，在原目录旁暂存新文件，保留旧 EXE 到新进程通过启动检查。替换失败或新进程在 2.5 秒内异常退出时尝试恢复旧文件并启动。此检查无法覆盖之后才发生的故障。安装版增量更新只替换主程序，并尝试更新匹配当前用户安装目录的 Inno `DisplayVersion`。若发行版需要变更许可证附件、快捷方式或其他安装资源，可为该次发布设置仓库变量 `MUSICDESK_DISABLE_DELTAS=true`，让客户端使用完整安装程序。macOS 继续使用各架构的完整 ZIP。

### 本地验收

在仓库根目录用 PowerShell 7 运行。先按 [README](../README.md) 配置 Windows 构建环境与 Inno Setup 6。示例假设前一正式版是 1.2.2，当前源码为 1.2.3。将前一版原始 EXE 放入 `target/previous/musicdesk.exe`，核对其发布摘要。以下流程只写入本地构建目录。

```powershell
cargo build -p musicdesk --release --locked -j 2
cargo build -p musicdesk --release --locked -j 2 --example delta_gen
./packaging/windows/package-windows.ps1 -BinaryPath target/release/musicdesk.exe -OutputDir target/update-assets
./packaging/windows/build-deltas.ps1 -Generator target/release/examples/delta_gen.exe -OutputDir target/update-assets -StageDir target/update-base -Tag v1.2.3 -Repository Starway-air/MusicD -BaseExe target/previous/musicdesk.exe -BaseVersion 1.2.2
./scripts/verify-windows-update.ps1
```

最后一项使用独立目录和微型测试进程，检查正常替换、下载后文件被改动、启动异常回滚。不会替换正在运行的 MusicDesk，也不会安装应用或改写注册表。
