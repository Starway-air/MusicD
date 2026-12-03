# MusicD（MusicDesk v1.0.2）

MusicDesk 是面向 Windows 的跨来源音乐管理、标签整理、歌词打轴与自动化工作台桌面应用，使用 Rust 和 GPUI 构建。软件默认**不内置任何第三方音乐搜索源**，开箱即可管理本地曲库、编辑标签与歌词；导入兼容插件后自动解锁音乐搜索、试听与多线程分段下载。

## 核心功能

- **本地曲库与试听联动**：支持多目录扫描、SQLite 索引缓存、列表/宫格切换、双向拖放（拖入入库 / OLE 拖出至外部软件）、多选批量操作；内置**搜索与本地曲库轻量试听条**（顶部边缘悬停变粗拖拽进度条、两行逐字动画歌词与窄窗平滑自动滚动、列表/单曲循环与切歌，可在「设置 → 通用」指定音频输出设备），本地曲目、歌词预览与鼓点校准共享后台音频流无缝接力并实时同步歌词改动。
- **统一扩展包**：从窗口顶栏或「设置 → 扩展包」导入 `.mdpkg`、兼容音源、动作、流程或订阅地址，预览后按项确认。订阅冲突和上游移除可在扩展包详情处理。工作台与设置使用「一般 / 高级配置」，高级项默认收起，出现校验错误时展开。
- **批量备份**支持从顶栏、「设置 → 扩展包」或工作台首页勾选扩展包、独立自定义动作（含改写过脚本的内置动作）和独立流程，导出一个 ZIP。通过统一导入可按原包身份恢复，独立资产直接回到工作台。系统凭据不进入备份，疑似含硬编码凭据的音源会被跳过并列出原因。
- **插件化音乐搜索与多线程下载**：
  - 软件本身不内置音乐搜索源，未导入搜索插件时自动隐藏搜索与下载相关入口。
  - 支持导入兼容的 **LX `.js` 音源**（全面适配 `pdone/lx-music-source` 等社区规范音源）、**Lyrico `.zip` 扩展包**、**Folium 2 音源类 ZIP**，以及本仓库提供的独立外部插件 [plugins/chksz-music-source.js](plugins/chksz-music-source.js)（导入后在插件详情原生表单中直接配置个人 API Key）。Folium 当前支持歌曲搜索、歌曲详情、音频地址（含 `data:audio/*` 下载）、封面（含 `data:image/*`）和歌词能力，不加载普通 UI 模组。
  - 支持智能包名（避免 `latest.js` 撞名）、在扩展包管理中重命名（更新自动保留）、音频链接前置可用性轻探测、自动隐藏不可用搜索结果及连续失效音源一键禁用提醒。
  - 支持自定义**下载文件命名模板与目录归档**（5 档预设 + 自定义占位符 + 平铺/按歌手/按歌手/专辑 + 实时预览）、自定义每曲 **1–16 连接分段下载**与自定义下载/匹配并发数。
- **标签与歌词工作台**：支持 22 项元数据字段编辑与批量匹配、预览/逐句/逐词/原文/打轴四模式、TTML 分组与注音、波形/频谱分析与真实音频时钟鼓点校准。
- **自动化工作台与 AI 智能体**：
  - 支持流程图与列表双视图、内置流程模板、**自定义全局/单步并行线程数（1–64）**、动作库多选批量右键菜单与完整宿主 API（v3）。
  - 内置 OpenAI 兼容智能体助手（支持最高 120 轮工具调用），配备**真实隔离临时沙箱验证环境**（`verify_action_sandbox` / `verify_workflow_sandbox`），写完动作与流程自动编译试跑并通过校验。
- **应用内更新**：参考 `quiet.md` 实现自动/手动检查 GitHub Releases 更新与 SHA-256 校验下载；同时适配 Windows 便携单文件安全自替换、Windows Inno Setup 安装版静默升级重启，以及 macOS `.app` 应用包解压原子替换重启。

详细边界见[架构说明](docs/architecture.md)、[UI 工作流](docs/ui-workflows.md)、[标签与来源说明](docs/lyrics-and-sources.md)和[工作台动作说明](docs/workbench-scripts.md)。项目规则与交接要求见 [AGENTS.md](AGENTS.md)，当前验证状态见[交接记录](docs/handoff.md)。

## 构建

需要稳定版 Rust MSVC 工具链、Visual Studio C++ Build Tools 和 Windows SDK `fxc.exe`。在 PowerShell 中从仓库根目录运行：

```powershell
$env:GPUI_FXC_PATH='D:\Windows Kits\10\bin\<版本>\x64\fxc.exe'
cargo run -p musicdesk
```

提交前运行：

```powershell
cargo fmt --all -- --check
cargo clippy -p musicdesk --all-targets --locked -- -D warnings
cargo test -p musicdesk --locked
cargo build -p musicdesk --release --locked
```

CI 在 push 与 pull request 时运行 Windows 格式检查、严格 Clippy（`-D warnings`）、测试与 Release 构建；在推送 `v*` 标签或手动触发 `workflow_dispatch` 时同步构建 Windows（x64）与 macOS（Apple Silicon `arm64` / Intel `x86_64`），并由 `v*` 标签自动发布 GitHub Release，包含：

- Windows x64 安装版（`MusicDesk-<ver>-windows-x64-setup.exe`，Inno Setup）与便携版（`MusicDesk-<ver>-windows-x64-portable.zip` + 独立 `musicdesk.exe` / `musicdesk.exe.sha256` + `update-windows-x64.json`）
- macOS Apple Silicon / Intel DMG 安装包（`MusicDesk-<ver>-macos-arm64.dmg` / `MusicDesk-<ver>-macos-x86_64.dmg`）与便携压缩包（`MusicDesk-<ver>-macos-arm64.zip` / `MusicDesk-<ver>-macos-x86_64.zip` + `update-macos-*.json`）
- 统一校验清单 `SHA256SUMS.txt`

本地打包可执行 `packaging/windows/package-windows.ps1`（Windows）与 `packaging/macos/package-macos.sh`（macOS），完整流水线以 [.github/workflows/release.yml](.github/workflows/release.yml) 为准。

## 当前限制

- 音乐搜索、下载及部分需要凭据的外部元数据服务依赖用户自行导入的第三方插件或自备凭据；第三方服务可能限流、调整协议或暂时不可用。
- 可执行动作包括目录快照、改名、移动、复制、歌单下载、标签匹配和受限 QuickJS 脚本。参数可配置自定义验证规则，运行历史可查看执行日志与错误。Windows 外部程序和电源动作须在预检后明确授权。
- 工作台目录导入是文件快照，目前没有目录变更监听与后台触发。
- Windows 是当前主要开发与界面验收平台；macOS 已接入 CI 构建与 DMG/ZIP 打包流水线，桌面端实机界面验收尚待在 macOS 环境确认。
- 应用内自动更新已适配 Windows（便携单文件与 Inno Setup 安装版）和 macOS（`MusicDesk.app` 应用包）；尚未引入 Windows/Apple 商业代码签名与公证证书（若未配置 Apple 证书 Secrets，macOS Release 包使用 ad-hoc 签名）。

## 许可

程序依赖和复用资源的许可通知位于 `licenses/`，也可从应用的“设置 → 关于”查看。参考项目仅用于协议和交互行为核对；其代码按各自许可证处理。
