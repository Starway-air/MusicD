<div align="center">

<img src="apps/musicdesk/assets/app-icon.png" width="112" height="112" alt="MusicDesk Icon" />

# MusicDesk

**轻量、克制、可扩展的跨平台音乐整理、歌词打轴与自动化工作台**

[![Release](https://img.shields.io/github/v/release/Starway-air/MusicD?label=Release&color=3A85F7)](https://github.com/Starway-air/MusicD/releases/latest)
[![Platform](https://img.shields.io/badge/Platform-Windows%20%7C%20macOS-1f2937)](https://github.com/Starway-air/MusicD/releases/latest)
[![Built with Rust & GPUI](https://img.shields.io/badge/Built%20with-Rust%20%2B%20GPUI-ea580c)](https://www.gpui.rs/)
[![License: MIT](https://img.shields.io/badge/License-MIT-2b9c73)](LICENSE)

[核心特性](#-核心特性) · [下载安装](#-下载与安装) · [插件与音源生态](#-插件与音源生态) · [从源码构建](#-从源码构建) · [进阶文档](#-进阶文档)

</div>

---

## ✨ 为什么选择 MusicDesk

大多数桌面音乐软件要么是重型流媒体客户端，要么是界面陈旧的单一标签编辑器。**MusicDesk** 使用 **Rust + GPUI** 原生构建，定位为一台纯粹、安静、顺手的「桌面音乐工作台」：

- **零内置音源，完全由你掌控**：软件本体不内置任何第三方音乐搜索源，开箱即可管理本地曲库、编辑元数据与逐字歌词；导入兼容插件后自动解锁搜索、轻量试听与多线程分段下载。
- **原生极速，低占用**：无 Electron / WebView 运行时，虚拟化长列表、SQLite 曲库索引与按需缩略图缓存让大曲库依然流畅跟手。
- **专业歌词打轴与工作台**：22 项元数据字段精细管理、逐字歌词（TTML / LRC / QRC / YRC）编辑、声部与注音分组、波形/频谱视图及基于真实音频采样时钟的鼓点校准。
- **可视化自动化与 AI 助手**：内置流程图工作台、QuickJS 隔离脚本动作与 AI 沙箱助手，一条流水线自动完成批量匹配、改名归档与外挂歌词同步。

---

## 🧩 核心特性

| 模块 | 能力一览 |
| --- | --- |
| **本地曲库 & 轻量试听** | 多目录扫描与后台监听、SQLite 索引缓存、列表/宫格视图、双向拖放（拖入入库 / 拖出到外部软件）；顶部细线拖拽进度条、两行逐字动画歌词与窄窗平滑滚动，支持指定音频输出设备 |
| **22 项标签 & 批量匹配** | 支持多格式音频标签读写与封面替换；可按字段掩码与「仅补空白」策略批量匹配，手动候选流式返回、自动匹配全局评分 |
| **逐字歌词工作台** | 预览 / 逐句 / 原文 / 打轴四模式；支持 TTML 结构化分组、主唱/对唱声部与背景人声、英语连字音节拆分、简繁转换、波形/频谱预览与真实音频时钟鼓点校准 |
| **插件化搜索 & 多线程下载** | 兼容 **`.mdpkg` 扩展包**、**LX `.js` 音源**（适配 `pdone/lx-music-source` 等社区规范）、**Lyrico `.zip`** 与 **Folium 2 音源类 ZIP**；支持 1–16 连接分段下载、自定义命名模板与三级目录归档、音源健康检测与失效子音源提醒 |
| **自动化工作台 & AI 助手** | 流程图与列表双视图、跨文件 1–64 线程并行、预检防覆盖与同名外挂歌词联动；内置 OpenAI 兼容 AI 助手，支持隔离沙箱自动试跑校验 |
| **外观与主题** | 在「设置 → 外观 → 主题风格库」切换 12 套主题，支持浅色、深色和跟随系统。在「玻璃与透明度」分别调节侧栏和主画布，在 Windows 上还可选亚克力、云母、深云母或纯色。最大化保留任务栏。系统关闭透明效果或启用高对比度时使用纯色，保留已选材质。 |
| **统一备份 & 应用内更新** | 一键打包导出/恢复扩展包、自定义动作与流程（自动剔除 API Key 与系统凭据）；支持 **Windows 便携版 / 安装版** 与 **macOS `.app` 安装版** 的 SHA-256 校验与一键重启升级 |

---

## 📦 下载与安装

前往 [**GitHub Releases**](https://github.com/Starway-air/MusicD/releases/latest) 获取对应平台的最新版本：

| 平台 | 推荐安装包 | 便携版 | 应用内自动更新 |
| --- | --- | --- | --- |
| **Windows x64** | `MusicDesk-<ver>-windows-x64-setup.exe`（Inno Setup 向导） | `MusicDesk-<ver>-windows-x64-portable.zip` / `musicdesk.exe` | 优先使用匹配的增量包，失败后自动下载完整安装程序或便携 EXE |
| **macOS Apple Silicon (M 系列)** | `MusicDesk-<ver>-macos-arm64.dmg` | `MusicDesk-<ver>-macos-arm64.zip` | 校验下载后自动替换 `.app` 并重启 |
| **macOS Intel** | `MusicDesk-<ver>-macos-x86_64.dmg` | `MusicDesk-<ver>-macos-x86_64.zip` | 校验下载后自动替换 `.app` 并重启 |

在「设置 → 关于」检查更新。Windows 会显示下载方式、大小和进度，下载期间可以取消。更新准备好后，点「重启以更新」。增量包只替换主程序，需要当前 EXE 与发布基准完全一致。没有匹配补丁、补丁损坏或目标校验失败时会改用完整包。尚不支持增量更新的旧客户端先按原方式完整升级一次。macOS 继续使用完整 ZIP。

> [!NOTE]
> **macOS 首次打开提示**：若发行包未使用 Apple 商业公证证书（默认 ad-hoc 签名），首次启动如遇「已损坏」或来源拦截提示，可在「系统设置 → 隐私与安全性」点击允许，或执行：
> ```bash
> xattr -cr /Applications/MusicDesk.app
> ```

---

## 🔌 插件与音源生态

打开「设置 → 扩展包 → 插件市场」，按名称、作者或标签搜索，也可按分类筛选。点「安装」或「更新」后先核对包内容与冲突，确认导入后生效。「已安装」页可管理、停用或卸载扩展，订阅包仍从原订阅更新。

默认目录随应用提供，联网时可刷新。目录只包含扩展信息，安装需要联网下载。首次启动保持零内置搜索源。右上角的市场设置可切换到自定义 HTTPS 索引或恢复默认地址。

MusicDesk 采用独立隔离的 QuickJS worker 执行外部脚本，所有 API Key 与敏感参数均存入操作系统凭据库，绝不写入明文配置或备份压缩包。

- **从应用内导入**：在顶栏或「设置 → 扩展包」拖入文件、选择本地包或粘贴订阅链接，支持 `.mdpkg`、混装 `.zip`、LX `.js`、Lyrico `.zip`、Folium 2 音源 `.zip`、`.mdaction.js` 与 `.mdflow.json`。
- **Lyrico 插件**支持传统脚本与 Host API 5 的 ES 模块。导入 [官方插件包](https://github.com/Replica0110/Lyrico-Plugins/releases) 后，在「设置 → 扩展包 → 已安装」打开插件，按需配置标签、歌词或封面来源。本地单插件声明了更新地址时，可点击「使用插件更新地址」并保存。详见[兼容范围](docs/lyrics-and-sources.md#lyrico-插件)。
- **示例外部音源**：仓库内提供了独立外部插件 [plugins/chksz-music-source.js](plugins/chksz-music-source.js)，导入后可在插件详情的原生表单中配置个人凭据。
- **精细控制**：多平台 LX 音源支持按子音源粒度独立开关、优先级拖拽排序与搜索筛选。

---

## 🛠 从源码构建

### Windows（MSVC）

需要稳定版 Rust 工具链、Visual Studio C++ Build Tools 与 Windows SDK（含 `fxc.exe` / `rc.exe`）：

```powershell
$env:GPUI_FXC_PATH = 'D:\Windows Kits\10\bin\<版本号>\x64\fxc.exe'
cargo run -p musicdesk
```

### macOS

需要稳定版 Rust 工具链与 Xcode Command Line Tools：

```bash
cargo run -p musicdesk
```

### 验证与本地打包

```bash
cargo fmt --all -- --check
cargo clippy -p musicdesk --all-targets --locked -- -D warnings
cargo test -p musicdesk --locked
cargo build -p musicdesk --release --locked
```

- Windows 打包脚本：[packaging/windows/package-windows.ps1](packaging/windows/package-windows.ps1)（Inno Setup 6 安装包 + 便携 ZIP + 单文件）
- macOS 打包脚本：[packaging/macos/package-macos.sh](packaging/macos/package-macos.sh)（`.app` + `.dmg` + `.zip`）
- [发布工作流](.github/workflows/release.yml) 根据 SemVer 标签打包。可在 `docs/releases/vX.Y.Z.md` 编写该版更新说明，缺省时由 GitHub 生成。三份应用内更新清单都指向对应标签的正式发布页。

---

## 📚 进阶文档

- [插件市场与增量更新](docs/market-and-updates.md) — 索引格式、打包验证、版本匹配与回退规则
- [架构说明](docs/architecture.md) — 模块边界、数据流与技术实现
- [界面与交互流](docs/ui-workflows.md) — 搜索、曲库、工作台与歌词界面说明
- [标签与歌词来源](docs/lyrics-and-sources.md) — 元数据字段、来源能力与歌词格式
- [自动化工作台脚本](docs/workbench-scripts.md) — 流程/动作模型与 QuickJS 沙箱宿主 API

---

## 📄 开源许可

本项目基于 [MIT License](LICENSE) 开源。界面组件参考并改编自 `quiet.md`（MIT），图标采用 Lucide（ISC），其余第三方许可通知详见 [licenses/](licenses/) 目录及应用内「设置 → 关于」。
