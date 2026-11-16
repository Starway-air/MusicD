# MusicD

MusicD 是面向 Windows 的音乐搜索、下载、曲库与标签管理桌面应用，使用 Rust 和 GPUI 构建。歌词播放只用于歌词预览和打轴，不是完整音乐播放器。

## 功能

- 聚合搜索、音质选择、下载队列、取消/重试，以及下载后可选的标签和歌词补全。
- 本地曲库支持多目录扫描、列表/宫格、多选、标签编辑、候选匹配和字段级覆盖控制。
- 歌词工作台支持预览、逐句/逐词、原文、打轴、TTML 分组与注音、波形/频谱、校准及多种歌词格式导入导出。
- 来源可按下载、标签、歌词和封面能力分别管理。除内置来源外，可导入兼容的 LX 与 Lyrico JavaScript 插件；插件在独立 worker 中运行，参数凭据保存在系统凭据库。
- 自动化工作台将导入文件组成工作集，支持分组、排序、流程预览和手动执行。流程动作支持模板重命名、复制、移动，以及由 QuickJS 沙箱计算、宿主校验并落盘的自定义脚本动作；写入前检查路径与冲突，并拒绝覆盖现有目标。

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

Windows CI 在 push、pull request 和手动触发时运行格式检查、测试与 Release 构建，并上传短期构建产物；`v*` 标签会创建 GitHub Release。实际流程以 [.github/workflows/windows.yml](.github/workflows/windows.yml) 为准。

## 当前限制

- ChKSz 等服务需要用户自己的凭据；第三方服务可能限流、调整协议或暂时不可用。
- 自定义动作可以用模板或 QuickJS 脚本实现：脚本无文件/网络能力，返回重命名/复制/移动/跳过指令，由宿主校验后落盘；当前每个文件起一个脚本宿主进程，大库批量会偏慢。内置动作的 Rust 执行实现不能通过动作库编辑。
- 工作台目录导入是文件快照，没有目录变更监听、后台触发、逐文件取消与运行历史界面（只写运行日志）。
- Windows 是当前构建与验收平台；macOS/Linux 尚未完成整套构建和界面验收。
- 当前仅提供便携 EXE，没有安装器、自动更新或发布签名。

## 许可

程序依赖和复用资源的许可通知位于 `licenses/`，也可从应用的“设置 → 关于”查看。参考项目仅用于协议和交互行为核对；其代码按各自许可证处理。
