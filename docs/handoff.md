# 当前交接状态

最后核对日期为 2026-12-03。项目规则见 [AGENTS.md](../AGENTS.md) 与 [release-semver.md](../.agents/rules/release-semver.md)，工作台定义和宿主 API 文档见 [workbench-scripts.md](workbench-scripts.md)，界面约定见 [ui-workflows.md](ui-workflows.md)。

## `v1.0.2`：批量导出弹窗布局修复与安装版应用内自动更新 · 2026-12-03

- **批量导出为 ZIP 弹窗布局修复**：
  - [packages/ui.rs](../apps/musicdesk/src/packages/ui.rs) 修复 `render_bulk_export_dialog` 分组标题与汇总栏排版：为外层分组块、汇总栏、分组标题行、按钮区及提示块补全 `.flex_none()`，将左侧分组标题设为 `.flex_1().flex_basis(px(0.)).min_w_0().overflow_hidden()` 包裹单行 `.w_full().line_height(px(18.)).whitespace_nowrap().truncate()` 文本，消除窄竖排折行与跨组/跨行遮挡；同步为条目标题与摘要补全 `.flex_basis(px(0.)).whitespace_nowrap()`。
  - [ui.rs](../apps/musicdesk/src/ui.rs) 为 `ui::group` 可选标题补充 `.w_full().min_w_0().line_height(px(18.)).whitespace_nowrap().truncate()`。
  - [smoke.rs](../apps/musicdesk/src/smoke.rs) 与 [verify-ui-layout.ps1](../scripts/verify-ui-layout.ps1) 将 `package-bulk-export` 夹具升级为多分组（16 个动作 + 32 个流程），新增标题尺寸与防重叠断言，实测通过 `820x560`（侧栏 `320`）与 `1280x800`（侧栏 `240`）布局验收（`bulk-export-group-title-*` 为 `472 × 18` 单行）。
- **安装版应用内自动更新（Windows 安装版 / 便携版 + macOS `.app`）**：
  - [update.rs](../apps/musicdesk/src/update.rs) 新增 `ReleaseKind`（`WindowsPortableExe` / `WindowsInstallerExe` / `MacosAppZip`）：通过 Inno Setup `unins*.exe/.dat` 区分 Windows 安装目录与便携版，通过 `.app/Contents/MacOS/<bin>` 与写权限预检适配 macOS `.app` 原位替换；扩展 `Manifest`（可选 `installer` 字段向下兼容旧清单）与 GitHub Releases API / `SHA256SUMS.txt` 回退；`download_to` 按平台分别校验 `MZ` / `PK\x03\x04` 文件头与 SHA-256；`launch_install` 分别执行 Windows 便携自替换、Inno Setup `/SILENT` 静默升级重启及 macOS `ditto` 解压原子替换重启，并补齐 4 项单测。
  - [main.rs](../apps/musicdesk/src/main.rs)、[preferences.rs](../apps/musicdesk/src/preferences.rs)、[.github/workflows/release.yml](../.github/workflows/release.yml)、[README.md](../README.md) 与 [architecture.md](architecture.md) 同步接入安装版更新提示、`update-windows-x64.json` 的 `installer` 字段及文档说明。
- **版本递增与验证**：遵循 SemVer 2.0.0 将 `Cargo.toml`、`Cargo.lock`（仅 `musicdesk` 包）与 `README.md` 递增为 `1.0.2`，运行 `cargo fmt --all -- --check`、`cargo clippy -p musicdesk --all-targets --locked --offline -j 2 -- -D warnings`（零告警）与 `cargo test -p musicdesk --locked --offline -j 2`（407 通过、0 失败、5 忽略）。

## `v1.0.1`：macOS 标题栏避让、退出生命周期、原生字体与界面打磨 · 2026-12-02

- **macOS 标题栏红绿灯避让与快捷键**：
  - [ui.rs](../apps/musicdesk/src/ui.rs) 新增 `MACOS_TRAFFIC_LIGHT_INSET = 82.`；[main.rs](../apps/musicdesk/src/main.rs) 为 `TitlebarOptions` 显式锚定 `traffic_light_position: Some(gpui::point(px(14.), px(17.)))` 并补充 `cmd-\` 快捷键。
  - [layout.rs](../apps/musicdesk/src/layout.rs) 新增 `macos_leading_inset(window)`，非全屏 macOS 窗口自动为侧栏展开态与收起态顶栏预留 `82px` 左侧安全区（全屏与 Windows/Linux 保持 `18px`），彻底解决侧栏按钮与系统最小化/最大化红绿灯重叠问题，并使快捷键提示在 macOS 显示 `⌘\`。
- **macOS 关闭退出、应用菜单、原生字体与设置清理**：
  - [layout.rs](../apps/musicdesk/src/layout.rs) 与 [main.rs](../apps/musicdesk/src/main.rs) 注册全局 `layout::Quit` 动作、`cmd-q` 快捷键、macOS 原生菜单「MusicDesk → 退出 MusicDesk」，以及 `#[cfg(not(target_os = "windows"))]` 关窗清理退出逻辑（停止试听、取消鼓点校准/匹配/下载后退出进程）。
  - [layout.rs](../apps/musicdesk/src/layout.rs)、[code_editor.rs](../apps/musicdesk/src/code_editor.rs) 与 [action_catalog.rs](../apps/musicdesk/src/workbench/action_catalog.rs) 在 macOS 下分别切换为 `.SystemUIFont` 与 `Menlo` 等宽字体。
  - [preferences.rs](../apps/musicdesk/src/preferences.rs) 在非 Windows 平台隐藏无效的「关闭窗口后驻留后台」托盘开关，并在「设置 → 关于」`UpdateState::Unsupported` 状态提供直达 GitHub Releases 页面的下载按钮。
- **版本递增**：遵循 SemVer 2.0.0 将 `Cargo.toml`、`Cargo.lock`（仅 `musicdesk` 包）与 `README.md` 递增为 `1.0.1`，准备推送 `v1.0.1` 标签触发全平台正式发布。

## SemVer 2.0.0 版本发布规范与 CI 门禁 · 2026-12-02

- **工作区强制规则**：新增 [.agents/rules/release-semver.md](../.agents/rules/release-semver.md)，固化 [SemVer 2.0.0](https://semver.org/lang/zh-CN/) 格式与递增准则、已发布版本不可变（严禁覆写已有正式 Release 标签）以及 `Cargo.toml` / `Cargo.lock` / Git 标签 / 安装包名 / `update-*.json` 四处一致性要求（独立成规避免追加进已超过 24 KB 的 `AGENTS.md` 被截断）。
- **CI 发布门禁**：[.github/workflows/release.yml](../.github/workflows/release.yml) 在 `windows` 与 `release` job 中增加 `Validate release tag matches SemVer 2.0.0 and Cargo.toml` 强校验步骤；当标签包含先行版本标识（`-`）时自动为 `gh release create` 附加 `--prerelease`，确保测试版不误触发稳定版 `/releases/latest` 更新。

## 多平台 GitHub Release 流水线与安装/便携双包（参考 `quiet.md`） · 2026-12-02

- **Windows 安装包与便携包**：
  - 新增 `packaging/windows/musicdesk.iss`（Inno Setup 6：当前用户免管理员安装、可选桌面快捷方式、干净卸载与占用进程自动关闭）与 `packaging/windows/package-windows.ps1`（PS 5.1/7 兼容，生成 `MusicDesk-<ver>-windows-x64-setup.exe`、`MusicDesk-<ver>-windows-x64-portable.zip`、`musicdesk.exe` 与 `musicdesk.exe.sha256`）。
- **macOS `.app` / `.dmg` / `.zip` 打包**（`arm64` + `x86_64`）：
  - 新增 `packaging/macos/Info.plist.template` 与 `packaging/macos/package-macos.sh`（自动生成 1024×1024 蓝底音符 `AppIcon.icns`，打包 `MusicDesk.app` 为 `MusicDesk-<ver>-macos-<arch>.dmg` 与 `MusicDesk-<ver>-macos-<arch>.zip`；默认 ad-hoc 签名，并支持配置 Apple Signing/Notary Secrets 进行正式签名与公证）。
- **统一 CI / Release 工作流**：
  - 新增 `.github/workflows/release.yml` 并移除旧 `.github/workflows/windows.yml`：push/PR 运行 Windows `fmt`/`clippy`/`test`/`release`；`v*` 标签或手动触发同时构建 `windows-latest`、`macos-15`（`arm64`）与 `macos-15-intel`（`x86_64`）；`v*` 标签生成 `SHA256SUMS.txt`、兼容现有 `update.rs` 的 `update-windows-x64.json` 以及 `update-macos-{arm64,x86_64}.json`，以 Draft + 分类下载表自动发布正式 Release。
- **本地验证**：
  - `packaging/windows/package-windows.ps1` 通过 PowerShell 5.1 AST 语法解析；`packaging/macos/Info.plist.template` 通过 XML 解析；`packaging/macos/package-macos.sh` 确认为纯 LF 行尾。
  - 使用 `target/release/musicdesk.exe` 在 `target/packaging-test` 实跑 `packaging/windows/package-windows.ps1 -SkipInstaller`（本机未装 `ISCC.exe`）：输出 `MusicDesk-1.0.0-windows-x64-portable.zip`（`17,137,711` 字节，含 `MusicDesk\musicdesk.exe`、`README.md` 与 `licenses\` 共 10 个条目）、`musicdesk.exe`（`47,603,200` 字节）与 `musicdesk.exe.sha256`（验证 SHA-256 为 `36fb477dacbf3de4a5297438930eae4c4763304a16905912cfe69aade74acf6d`），临时测试目录已清理。
  - 尚未在 macOS 宿主或 GitHub Hosted Runners 上实跑 `macos` 矩阵、`ISCC.exe` 与 `gh release` 上传（需推送后或打测试标签触发验证）。

## 第二批优化：GitHub CI 修复、共享 HTTP 池、渲染缓存、补测/LRU 与 `MUSICDESK_PROFILE` · 2026-12-02

- **GitHub CI Clippy 修复**：`apps/musicdesk/src/code_editor.rs` 将第 2372 行范围循环改写为 `.iter().enumerate().take(last_vis).skip(first_vis)`，消除 Rust 新版 Clippy 的 `clippy::needless-range-loop` 报错。
- **共享 HTTP 连接池**（新增 `apps/musicdesk/src/http.rs`）：提供 `OnceLock` 单例 `client()`、`client_no_redirect()` 与 `blocking_client()`（`pool_idle_timeout(90s)`、`pool_max_idle_per_host(8)`、`connect_timeout(15s)`、`user_agent("MusicDesk/1.0")`）。迁移 `audition.rs`、`download.rs`、`matching.rs`、`provider.rs`、`update.rs`、`plugins/bridge.rs`、`workbench.rs`、`workbench/assistant.rs` 与可共享路径，原客户端级超时全部保留为请求级 `.timeout(...)`；保留需自定义 UA/短连接超时（`tag_sources.rs` 默认客户端）、禁重定向（`tag_sources::get_authenticated` 改用共享无重定向客户端、`host_api::post_json`）或按调用/平台动态重定向策略的特例（`plugins/engine.rs`、`plugins/install.rs`、`workbench/host_api.rs`、`workbench/run_plan.rs`）。
- **渲染热路径优化**：
  - `apps/musicdesk/src/ui.rs`：`marquee_hash` 改为直接对 `&ElementId` 与文本做 `Hash`，移除 `overflow_text` 每帧 `&format!("{id:?}")` 堆分配。
  - `apps/musicdesk/src/plugins/mod.rs` 与 `apps/musicdesk/src/workspace.rs`：新增 `CATALOG_GENERATION`（`seed_test_plugin`/`change_catalog` 时递增），为 `source_label` 与 `song_source_key` 增加上限 512 条、按代次自动失效的 `thread_local!` 缓存；详情区复用 `song.source_label()` 局部变量。
- **缩略图 LRU 缓存与回归补测**：
  - `apps/musicdesk/src/thumbnails.rs`、`actions.rs`、`main.rs`：将 `thumbnail_cache` 升级为 `ThumbnailCache`（128 条 LRU 淘汰、远端瞬时失败不缓存、支持 `retain_some` 并同步清理 `thumbnail_dimensions`），新增 3 项缓存与编解码单测。
  - `apps/musicdesk/src/packages/backup.rs`、`workbench/run_plan.rs`、`workbench/run_view.rs`：补齐资产清单与 `safe_plugin` 密钥脱敏/打包解析往返（3 项）、历史记录兼容/容错与截断（2 项）及错误详情聚合/文件名测试（2 项）。
- **轻量计时探针 `MUSICDESK_PROFILE=1`**（新增 `apps/musicdesk/src/profile.rs`）：基于标准库 + `serde_json` 实现（关闭时零文件 I/O），开启后向配置目录旁 `musicdesk-profile.jsonl` 串行追加耗时事件（含 4 项转义/并发/关闭单测），接入 `main.rs`（`open_library_index`/`load_settings`）、`plugins/engine.rs`（worker `invoke`，仅记插件 ID/方法名，不记凭据）、`plugins/bridge.rs`（搜索聚合）与 `matching.rs`（自动匹配）。
- **验证**（基于 `e5e4712`，`CARGO_INCREMENTAL=0` + `GPUI_FXC_PATH='D:\Windows Kits\10\bin\10.0.26100.0\x64\fxc.exe'`）：
  - `cargo fmt --all -- --check`：通过
  - `cargo clippy -p musicdesk --all-targets --locked --offline -j 2 -- -D warnings`：通过（**0 警告**）
  - `cargo test -p musicdesk --locked --offline -j 2`（无沙箱回环端口执行）：**403 通过、0 失败、5 忽略**（较上批 `387` 新增 16 项回归测试）
  - `cargo build -p musicdesk --locked --offline -j 2` 与 `cargo build -p musicdesk --release --locked --offline -j 2`：通过（**0 编译警告**，仅锁定依赖 `proc-macro-error2 v2.0.1` 未来兼容提示；`Cargo.toml`/`Cargo.lock` 未改动，`Cargo.lock` SHA-256 `66C9DC5124E04CB11221AD1E5381B81F4EC06A502AD93EDD05C9D69104E699E`）
- **最新产物**：`dist/musicdesk-1.0.0-21.exe`，**47,603,200 字节**，SHA-256 `36FB477DACBF3DE4A5297438930EAE4C4763304A16905912CFE69AADE74ACF6D`（与 `target/release/musicdesk.exe` 同源，未关闭任何运行中进程）。

## 首批优化：原子落盘、版本统一、搜索扇出与 Release 配置 · 2026-12-02

- **原子落盘**（新增 `apps/musicdesk/src/atomic_file.rs`）：`write_atomic` 以同目录临时文件 + `write_all`/`sync_all` + rename 替换目标，失败清理临时文件并保留旧内容；接入 `settings::save_settings`、`matching::write_sidecar` 与 `workbench/assistant.rs` 的 AI 历史保存。3 项单测覆盖覆盖写、跨目录创建与失败保留旧文件；`plugins::change_catalog`、`packages` 注册表与扫描 ledger 的既有 temp+rename 实现未改动。
- **版本比较统一**（新增 `apps/musicdesk/src/version.rs`）：`compare`/`is_newer`/`requires_override`/`is_valid` 成为唯一实现；`update.rs` 委托，`packages/manager.rs`、`plugins/install.rs`、`workbench/storage.rs` 改指 `crate::version`，删除 `import_version.rs`。行为差异：更新清单的单段版本（如 `"1"`）由“无效”变为等效 `1.0.0`，无法解析的版本仍要求强制覆盖。5 项单测覆盖两套原有语义、零填充、build 元数据与预发布排序。
- **搜索扇出消除整批屏障**：`tag_sources::search_all_stream` 改用 `for_each_bounded` 滑动窗口（并发上限仍为 `SOURCE_BATCH = 4`），慢源不再阻塞后续来源；流式 `updates`、全部失败才报错、跳过索引 4 等语义不变。1 项异步回归测试验证并发上限与完成顺序。
- **插件凭据读取移出异步线程**：`plugins::invoke` 把 `config_for` 的系统凭据库读取移入 `spawn_blocking` 的同一并发槽（`invoke_with_explicit_config` 语义不变），调用协议、信号量（4）与 35 秒超时未改。
- **Release 构建配置**：根 `Cargo.toml` 增加 `[profile.release]`（`lto = "thin"`、`codegen-units = 1`、`strip = "symbols"`）；`gpui-component` 约束由 `0.3.0` 对齐到 `0.3.1`。`Cargo.lock` 未改动。
- **仓库卫生与 CI**：新增 `.gitattributes`（`* text=auto eol=lf`、`*.ps1` 保持 CRLF、二进制资产显式标记）；`.gitignore` 忽略本地验收输出 `package-bulk-export-empty/`；`windows.yml` 在 checkout 后断言 `.cargo/config.toml` 与 `vendor/gpui-component` 存在且指向补丁目录。
- **验证**（`CARGO_INCREMENTAL=0` + `GPUI_FXC_PATH='D:\Windows Kits\10\bin\10.0.26100.0\x64\fxc.exe'`）：
  - `cargo fmt --all -- --check`：通过
  - `cargo clippy -p musicdesk --all-targets --locked --offline -j 2 -- -D warnings`：通过（0 警告）
  - `cargo test -p musicdesk --locked --offline -j 2`：**387 通过、0 失败、5 忽略**（较上版 +8）
  - `cargo build -p musicdesk --locked --offline -j 2`：通过
  - `cargo build -p musicdesk --release --locked --offline -j 2`：通过（0 编译警告；thin LTO 全量约 18 分 36 秒）
  - 剥离符号后的 Release 产物以 `--musicdesk-plugin-host` 实跑语法检查请求，返回 `{"value":{"ok":true},"error":null}`
- **产物**：`dist/musicdesk-1.0.0-21.exe`，**47,572,480 字节**（优化前 54,870,528，减少 7,298,048 字节 / 约 13.3%），SHA-256 `3434D88FE2D6B4EA45C15F3E5C77F74156024A80BF1C2B8082F2BB6ECA849DB4`；与 `target/release/musicdesk.exe` 同源。
- **尚未验证**：真实桌面点检（未改布局，按约定未重跑 12 组布局探针）；真实在线音源/凭据与 LTO 后长时间播放/批量任务手感；远端 CI 结果需推送后确认。
- **Git**：本批基于上一提交 `2f6fd20`，完成后提交并推送。

## 音频输出二级设置页与批量导出 UI 修复 · 2026-12-01

- **音频输出设备二级设置页**：`apps/musicdesk/src/preferences.rs` 新增 `SettingsPage::AudioOutputs`（父页为 `General`，进入即刷新系统音频输出设备列表）；「设置 → 通用」精简为 `ui::navigation_row` 入口显示当前选中设备并跳转；同步更新 `apps/musicdesk/src/lyric_advanced.rs`、`apps/musicdesk/src/main.rs` 的引导路径文案与 [ui-workflows.md](ui-workflows.md)。
- **批量导出扩展包与复选控件修复**：
  - `apps/musicdesk/src/ui.rs` 修复 `ui::check_toggle` 在 `title.is_empty()` 时的多余间距与空文本占位，渲染为居中 `28×28` 勾选按钮。
  - `apps/musicdesk/src/packages/ui.rs` 优化 `render_bulk_export_dialog`：跳过 0 项空分组标题、支持整行点击切换并去除嵌套复选框冗余包装、统一头部控制栏/分组对齐、空状态居中并调整空态弹窗高度上限。
- **UI 验证用例与脚本兼容修复**：`apps/musicdesk/src/smoke.rs` 与 `scripts/verify-ui-layout.ps1` 新增 `settings-audio-outputs` 布局回归用例，并修复验证脚本在 Windows PowerShell 5.1 下长批次文件名 SHA-256 与 UTF-8 JSON 读取兼容问题。
- **全量离线与 UI 验证证据**：
  - `scripts/verify-ui-layout.ps1`（覆盖 `package-bulk-export`、`package-bulk-export-empty`、`package-import`、`package-import-preview`、`settings-general`、`settings-audio-outputs` 于 `820x560` 侧栏 `320` 与 `1280x800` 侧栏 `240`）：12 组全部通过。
  - `cargo fmt --all -- --check`：通过
  - `cargo clippy -p musicdesk --all-targets --locked --offline -j 2 -- -D warnings`：通过（**0 警告**）
  - `cargo test -p musicdesk --locked --offline -j 2`：**379 通过、0 失败、5 忽略**
  - `cargo build -p musicdesk --locked --offline -j 2`（`CARGO_INCREMENTAL=0`）与 `cargo build -p musicdesk --release --locked --offline -j 2`：通过（**0 编译警告**，仅锁定依赖 `proc-macro-error2 v2.0.1` 未来兼容提示；`Cargo.lock` SHA-256 `66C9DC5124E04CB11221AD1E5381B81F4EC06A502AD93EDD05C9D69104E699E` 未改动）
  - 最新便携版产物：`dist/musicdesk-1.0.0-20.exe`，`54,870,528` 字节，SHA-256 为 `78E8466E3F27430B121EAE118F1CCE31E273BDEF78C3A6FC7A355DF73B533922`（未关闭任何运行中进程）。

## Folium 全链路闭环、音频输出设备选择与歌单流程包升级 · 2026-12-01

- **Folium 2 全链路闭环与 `data:` 协议支持**（`apps/musicdesk/src/plugins/{install.rs,engine.rs,host.js,mod.rs,bridge.rs}`、`download.rs`、`matching.rs`）：
  - `unpack_folium` 将 `search@1` 同步映射为 `search`、`searchSongs` 与 `searchCovers`（去重保序），使 Folium 音源完整参与下载搜索、标签候选、封面候选及来源优先级管理；`folium_metadata` 接入 `songs@1` `getSong` 补全专辑歌手、流派、年份/`release_date`、曲号、碟号、ISRC、作曲与作词；`folium_lyrics` 接入 `selected_lyrics` 与 `best_lyrics_ranked` 跨源搜索评分及双语 TTML 合成；修复 `search_downloads_for_platform` 对 `folium` / 插件 ID 筛选误报错，并在 `resolve_folium` 回填探测文件大小与 `PluginHealth` 连续失效计数。
  - `folium_client_script` 按 UTF-8 字符边界跳过注释与字符串字面量再拦截代码级 `import`，兼容 `export default [async] function`、`export [async] function activate` 及 `export default <expr/arrow>`，并在 `host.js` 等待异步 `activate(folium)` 完成后再派发请求。
  - 下载器 `DownloadManager::stage_transfer` 新增 `data:audio/*` 解码与原子落盘（兼容无 padding base64 与百分号编码，上限 192 MiB，支持进度与取消）；封面加载 `fetch_cover_uncached` 新增 `data:image/*` 解码（上限 10 MiB）。
- **可配置音频输出设备与异步非阻塞鼓点校准**（`apps/musicdesk/src/{settings,lyrics,audition,calibration,overlays,main,preferences,lyric_advanced}.rs`）：
  - `AppSettings` 新增 `audio_output_device: Option<String>`（默认 `None` 为系统默认），「设置 → 通用 → 音频播放」新增声卡枚举胶囊选择与刷新按钮（`spawn_blocking` 后台枚举，已断连设备明确提示）。
  - 鼓点校准全面移除主线程同步 `Playback::samples` 与 `OutputStream` 析构，统一经 `AuditionPlayer::open_samples` 在独立 `musicdesk-audio` 线程按所选输出设备异步开流与释放（15 秒超时保护，`Escape`/切歌/退出即时取消并通知后台释放）。
- **歌单批量流程包升级（`v1.2.0`）与 CI 门禁补齐**（`workflows/playlist-batch-pipeline/*`、`packages/format.rs`、`.github/workflows/windows.yml`）：
  - 将 3 个动作源码（`.mdaction.js`）、`.mdactions.json`、`.mdflow.json` 同步升级至 `1.2.0`，补齐 `@target`/`@category`、一般/高级参数分级、步骤单曲连接数 `1–16` 与插件/子源文本筛选，新增原生扩展包 `playlist-batch-pipeline.mdpkg.json` 及端到端一致性回归测试；在 Windows CI 工作流补入 `cargo clippy --workspace --all-targets --locked -- -D warnings`。
- **全量离线验证与交付物**（`CARGO_INCREMENTAL=0` + `GPUI_FXC_PATH='D:\Windows Kits\10\bin\10.0.26100.0\x64\fxc.exe'`）：
  - `cargo fmt --all -- --check`：通过
  - `cargo clippy -p musicdesk --all-targets --locked --offline -j 2 -- -D warnings`：通过（**0 警告**）
  - `cargo test -p musicdesk --locked --offline -j 2`：**379 通过、0 失败、5 忽略**（新增 8 项回归测试覆盖 `data:audio/*` 下载、`data:image/*` 封面、Folium 语法/全链路、音频输出设备设置、异步校准状态机与流程包一致性）
  - `cargo build -p musicdesk --locked --offline -j 2` 与 `cargo build -p musicdesk --release --locked --offline -j 2`：通过（**0 编译警告**，仅锁定依赖 `proc-macro-error2 v2.0.1` 未来兼容提示；`Cargo.lock` 无改动）
  - 最新便携版产物：`dist/musicdesk-1.0.0-19.exe`，`55,241,216` 字节，SHA-256 为 `23EF22D5465FE0C1070428CB8F0BD3E515755485FFB14CCACCD4310E75F86016`（未关闭任何运行中进程）。
- **尚未验证 / 后续复核**：本轮未在真实交互桌面会话中进行切换声卡后的实际硬件出声、鼓点跟拍实测与外部社区 Folium ZIP 在线拉取，请直接打开 `dist/musicdesk-1.0.0-19.exe` 在「设置 → 通用 → 音频播放」选择可用声卡后体验复核；GitHub Actions 远端 CI 需在后续授权推送后触发验证。

## 播放界面卡死修复 · 2026-12-01

- 独立 Windows 探针在默认 Realtek 扬声器的 `IAudioClient::Initialize` 复现卡住。原试听在 GPUI 线程同步打开文件、解码器、系统设备，释放旧流时还会等待 Windows 音频线程。`audition.rs`、`lyrics.rs`、`main.rs` 和 `lyric_workspace.rs` 改为后台串行管理流，设备加载 15 秒超时，停止或切歌后丢弃旧结果。
- `smoke.rs` 的隔离播放探针从缺失文件报错推进到下一次加载，当前默认输出触发超时并成功写出报告。原生共享模式探针验证 Steam Streaming Speakers、Elgato System 和 Voicemeeter Input 能初始化。Rodio 单独指定 Elgato System 的测试仍在开流阶段超时。证据位于 `target/audition-regression-20261201/`。设备恢复后的实际出声、续播、切歌和歌词定位仍需复验。
- 格式检查、离线严格 Clippy、Debug 与 Release 构建通过。离线测试 366 项通过、0 失败、5 忽略。`Cargo.lock` 无改动。Cargo 报告已锁定依赖 `proc-macro-error2 v2.0.1` 的未来兼容性提示。
- 修复版 `dist/musicdesk-1.0.0-17.exe`，54,710,272 字节，SHA-256 为 `2030A8753269DCCCCE0313D0BAAE2D6B1C329EA4398C89DC9F02DFC47A8D3DDE`。源码与交接记录保留在未提交的工作区。

## Folium 音源类接入 · 2026-12-01

- 扩展包导入识别 Folium 2 `mod.json` 与 `client.mjs`，多音源按 `sources[]` 独立稳定 ID 安装，并进入统一导入冲突审查。隔离 QuickJS 将 `search@1`、`songs@1`、`playback.audio@1` 与 `lyrics@1` 接入 MusicDesk 搜索、音质解析、播放/下载与歌词管线；Folium `data:audio/*` 地址可写入试听缓存。
- Folium 仅接入音源类，不加载普通 UI 模组。client ESM `import`、Folium `main`/RPC、登录/曲库等其他能力不支持；清单要求未支持能力时明确拒绝导入，不能称为完整 Folium 运行时兼容。
- `cargo fmt --all -- --check`、严格离线 Clippy、离线测试 **371 通过、0 失败、5 忽略**及离线 Release 构建通过；`Cargo.lock` SHA-256 为 `66C9DC5124E04CB11221AD1E5381B81F4EC06A502AD93EDD05C9D69104E699E`，无变动。Cargo 仅报告已锁定依赖 `proc-macro-error2 v2.0.1` 的未来兼容性提示。
- 新 Release `dist/musicdesk-1.0.0-18.exe`：54,572,032 字节，SHA-256 `862FFF7CAF0A7EB31A7B3D19080C2B0C685F642548977F41E43A558CD849C989`。没有关闭正在运行的程序。当前音频设备流恢复后的实际发声和 Folium 社区包实机导入仍待桌面复核。

## 1.0.0 批量备份与纵向列表 · 2026-11-30

- 顶栏、扩展包设置和工作台首页统一打开「批量导出为 ZIP」。备份保留原包 ID、名称、订阅和更新策略，以及动作当前版本与历史修订。统一导入按原包与独立资产分组，在后台事务中先写动作再校验流程。备份不访问系统凭据库，跳过疑似硬编码凭据的音源并显示明细。
- 修复 `gpui-component` 纵向滚动视口的宽度约束，动作选择器使用固定右侧列，插入前后图标分别朝上和朝下。布局探针覆盖长短混排、固定头尾、操作列和收起侧栏的顶栏按钮间距。
- `scripts/verify-ui-layout.ps1` 在 `820×560` 与 `1280×800` 下各通过 13 项检查，侧栏宽度均为 320px。三个长列表弹窗分别校验 48 行的左右边界，动作选择器额外校验插入与状态列。两种尺寸的 Windows 滚轮消息均使首行动作向上移动 126px，底栏保持固定。完整坐标与交互报告在 `target/backup-layout-final-820x560/` 和 `target/backup-layout-final-1280x800/`。
- `cargo fmt --all -- --check`、离线严格 Clippy、Debug 与 Release 构建通过。离线测试 365 项通过、0 项失败、5 项忽略，包含旧格式兼容和两项备份回导回归。`Cargo.lock` 的 SHA-256 核对一致。Cargo 仍报告锁定依赖 `proc-macro-error2 v2.0.1` 的未来兼容提示。
- 便携版 `dist/musicdesk-1.0.0-16.exe` 为 54,542,336 字节，SHA-256 为 `6372AF64E5F5B3E63B594E65CF200D0FE90722523BF66F4D02E12E32BA12C89A`。
- 改动文件包括 `vendor/gpui-component/src/scroll/scrollable.rs`，`apps/musicdesk/assets/icons/{list-start,list-end}.svg`，`apps/musicdesk/src/packages/{backup,format,manager,mod,ui}.rs`，`apps/musicdesk/src/{layout,overlays,library_workspace,workspace,smoke}.rs`，`apps/musicdesk/src/workbench/{action_catalog,flow_editor,home}.rs`，`scripts/verify-ui-layout.ps1`，`AGENTS.md`，`README.md` 与 `docs/{architecture,handoff,ui-workflows}.md`。


## 更早阶段记录

2026-11-29 及更早的 20 个阶段记录已移入 [handoff-archive.md](handoff-archive.md)（内容未改动）。
