# MusicD

Windows-first music search, download and tag-management desktop app, being rebuilt with Rust and GPUI.

## 来源插件

在独立的 **设置 → 插件** 中批量导入 LX 下载脚本（.js）、Lyrico 单插件/整包（.zip），或粘贴网络订阅地址（每行一个）；剪贴板可导入地址或LX脚本。插件按导入包分组，可整包或逐个启停、更新和卸载；订阅更新间隔可设1–8760小时（程序运行时检查）。来源页显示具体包名、插件名和ID，更新失败会给出原因。安装后的能力自动出现在下载搜索来源、标签来源、歌词来源及封面来源页，和内置来源一起管理使用开关与优先级。来源参数在详情中以JSON填写，保存到系统凭据库；脚本更新失败会继续保留旧版。

支持订阅 [Lyrico-Plugins](https://github.com/Replica0110/Lyrico-Plugins) 的七个来源，以及用户提供的六音、LX官方、Flower、Huibq、JuheApi脚本。兼容宿主内嵌QuickJS，通过独立工作进程执行，不需要安装Node/Python。支持的宿主API、当前在线验证及限制见 [架构](docs/architecture.md) 和 [交接](docs/handoff.md)。可导入不代表每个在线服务始终可用。当前仍保留原有内置来源，正式Rust动态SDK和全部来源迁移尚未完成。

歌词工作台的主唱（左）/对唱（右）二选一，背景人声可独立叠加；播放显示当前与总时长，匹配时清理工具生成头。全部设置导航行可直接点击进入。

## Development and handoff

Start with [AGENTS.md](AGENTS.md) for project rules and required documentation maintenance. [Current architecture](docs/architecture.md) describes modules, data flows, storage and decisions; [handoff status](docs/handoff.md) records the latest deliverable, verification limits and remaining work. [UI workflow notes](docs/ui-workflows.md) retain dated implementation history. Update the relevant records before each feature handoff.

## 标签与歌词工作台

手动编辑页提供六行高度的封面与 22 项标签：除歌曲信息，还可编辑作曲、作词、发行方、版权、碟号、BPM、ISRC 等。自动匹配与手动候选使用同一套字段及覆盖设置。双击封面可弹窗放大查看，支持缩放和滚动；编辑区及封面搜索宫格显示原图分辨率。歌词与封面候选按来源陆续显示，首批结果可立即选择。

歌词工作台包含预览、逐句、原文、打轴四个入口，逐词编辑并入逐句详情：支持拆词/合词、翻译/音译、声部、选句平移、变速播放、F8 首尾打轴、按需波形/频谱与词块拖动、离线简繁转换。导入 TTML/LRC/SPL/YRC/KRC/QRC/SRT/ASS/TXT，输出 TTML/LRC/增强 LRC/SPL；转换前说明信息损失。支持当前句前/后插入，播放跟随将当前句放在视口中央附近；歌词按内容确定行高，打轴词块自动换行；歌词、搜索和曲库支持平滑滚动与右侧滚动条。鼓点输入延迟校准通过弹窗完成。

来源设置扩展至 11 项；MusicBrainz 只提供元数据，LrcShare 需自己的 Key，部分第三方在线接口可能暂不可用。完整能力及与参考插件的差异见 [标签与来源说明](docs/lyrics-and-sources.md)。

## 自动化工作台（首阶段）

工作台支持导入音频/歌词文件和文件夹快照，文件按导入目录分组，文件行缩进并显示类型、大小和路径；目录标题固定在列表顶部并随下一目录滚入接替。文件可拖放导入、批量选择，并按名称、类型、大小、修改时间或路径升降序排列。流程列表可滚动，单击选择、双击编辑；拖动流程或流程内动作可调整顺序。流程可预览并执行读取现有标签后重命名、复制和移动文件，按标签、格式、文件大小和时长分类到目录，提供 1–32 首并行及目标冲突预检，不覆盖目标文件。动作库支持编辑版本化动作定义/源码并单独导入导出 `.mdaction.zip`，导入时先审阅版本与权限变化；流程包继续使用 `.mdflow.json`，步骤参数按动作 schema 校验。动作库可在无文件/网络能力的隔离 worker 中运行 JSON 样例；自定义动作尚不能作为工作流步骤执行。目录实时监视、标签匹配步骤、流程取消和运行记录仍未实现。本机状态与下一步见 [docs/handoff.md](docs/handoff.md)。

## Build

Install the stable Rust MSVC toolchain and Visual Studio C++ Build Tools. GPUI release builds also need the Windows SDK shader compiler (`fxc.exe`). Then run:

```powershell
cargo run -p musicdesk
```

Check and build a release executable with:

```powershell
cargo fmt --all -- --check
cargo test --workspace --locked
cargo build -p musicdesk --release --locked
```

GitHub Actions runs these checks on pushes, pull requests and manual dispatches. Successful Windows builds are uploaded as the `musicdesk-windows-x64` workflow artifact for 14 days. Pushing a version tag such as `v0.1.0` also creates a GitHub Release with the Windows executable attached.

## Current features

The Rust/GPUI application currently provides aggregated ChKSz search across NetEase, QQ Music and Kugou; source filters and per-track quality selection; queued downloads with automatic filenames; optional metadata and lyric tagging with word-synchronized lyrics preferred over line lyrics; separate embedded-lyric and `.lrc` settings; Windows Credential Manager storage for the API key; and multi-folder library scanning with per-folder monitoring and field-selective tag editing.

The extensible provider plugin SDK and full installer/release packaging remain future work. The local library provides virtualized multi-selection, optional collapsible folder groups, file-type sorting, ranked automatic matching, field-selective candidate previews and 22 editable metadata fields. The lyric workspace supports preview, source text, line editing and playback-assisted timestamping. The workbench groups imported files by folder, supports drag-and-drop, range selection, file-type sorting, selected-file workflows, and parallel runs with an overlap confirmation. Folder monitoring can automatically tag newly discovered library tracks. Background workbench triggers and editable custom action packages are still under development. ChKSz requires a user-supplied API key configured in Settings.

## Desktop interface

The workspace follows quiet.md's full-height layout: a collapsible glass sidebar, integrated window controls, and Settings at the bottom. Settings opens a separate workspace with General, Appearance, Sources, Downloads, Tags, Plugins and About categories. Appearance supports live system/light/dark selection and a glass toggle; sidebar visibility and source filters are remembered. Use `Ctrl+\` to toggle the sidebar and `Esc` to leave Settings.

UI primitives are adapted from quiet.md under MIT; the bundled SVG icons use Lucide under ISC, plus an original MusicDesk music icon. quiet.md's restricted Nucleo assets are not included. Notices are in `licenses/` and embedded in the executable under Settings → About → Open-source licenses.

Search results use a compact list and quality detail panel with source-reported file sizes. The queue shows live received/total bytes, cancellation and retry. See [UI workflows and implementation references](docs/ui-workflows.md) for behavior and validation details.

## Background operation and concurrency

On Windows, enable **Settings → General → Close to tray** to keep downloads and library monitoring running after closing the window. The notification-area menu can reopen or exit the application. Enable automatic tagging of new library files separately under **Tags & Lyrics**. Monitoring uses OS file-change notifications, a stability debounce, cached metadata, and a five-minute recovery scan.

Download and matching concurrency are independently configurable (1/2/3/4/6/8 songs; defaults 3 and 2). ChKSz API requests share a four-request limit; public tagging/lyric sources share an eight-request limit. Downloads can use 1/2/4 connections per song; files of at least 8 MiB with byte-range support and a resource validator use verified segments, with single-connection fallback. Persistent resume is not implemented.

Quality details become ready as soon as the URL resolves; size is updated separately from response metadata or bounded HEAD/Range header probes. Search/library lists fill the available width and shrink beside the detail panel, with visible scrollbars when content overflows. Folder selection uses a parented asynchronous native dialog.

Source order and result sorting (source priority, relevance, title, artist) are configurable under **Music Sources**. Local-library sorting supports filename/title/artist/album/duration/modified time/file type and ascending/descending order. Quality tiers are checked for the selected song and disabled until verified, with source-reported fallback detection; premium tiers without verifiable metadata remain unconfirmed. Completed downloads expose open/reveal actions and hide their progress bar. The sidebar badge counts active transfers only; queue-add notices expire after three seconds.

## Lyric workbench additions (v6)

The workbench shares aligned content bounds across preview, lines, words, raw, timing, TTML structure and calibration views. Structure view edits nested groups, voice/role/section attributes and ruby readings without flattening the source XML. Word view adds offline en-US syllable splitting using bundled ISC hyphen patterns; its initial timings remain editable estimates. Calibration plays a sample-clock metronome, collects taps with outlier rejection, and saves input compensation only after confirmation.

歌词工作台提供预览、逐句、原文、打轴四个入口，逐句详情包含逐词编辑；支持可选播放跟随、双击歌词定位、频谱播放居中，以及 F/G/H 词轴录入。标签与歌词来源可分别启用和排序；来源设置入口支持整行点击。标签保存按钮在没有可写修改时置灰，悬停显示原因。
