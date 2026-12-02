# MusicD 版本号与 GitHub Release 规范（SemVer 2.0.0）

仓库所有公开发布与版本标签必须严格遵循 [语义化版本 2.0.0](https://semver.org/lang/zh-CN/)。

## 1. 版本号格式与递增规则

- 核心格式：`MAJOR.MINOR.PATCH`（三段非负整数，禁止前导零），Git 标签统一加小写前缀 `v`（如 `v1.0.0`）。
- 可选后缀：
  - 先行版本号（Pre-release）：`-alpha.1`、`-beta.2`、`-rc.1`（如 `v1.1.0-rc.1`），GitHub Release 必须标记为 **Pre-release**，不得作为正式稳定版分发给应用内自动更新。
  - 编译元数据（Build metadata）：`+build.1`（仅用于构建标识，不参与版本优先级比较）。
- 递增准则：
  - **MAJOR（主版本号）**：不兼容的配置迁移、协议/脚本宿主重大破坏性变更，或软件大阶段重构。
  - **MINOR（次版本号）**：向下兼容的新功能、重要界面或扩展能力上线。
  - **PATCH（修订号）**：向下兼容的 Bug 修复、CI/打包脚本修正与性能优化。

## 2. 已发布版本不可变原则

- 一旦某个 `vX.Y.Z` 标签已在 GitHub Releases 产出公开资产（或已有用户下载），**绝对禁止**使用 `git tag -f` / `git push -f` 覆写该标签，也不得替换已发布 Release 中的安装包二进制。
- 任何线上问题或打包修正都必须先递增 `Cargo.toml` 的 `[workspace.package].version`（及同步 `Cargo.lock` 中 `musicdesk` 包版本），再打新的更高版本标签发布。
- 仅在某个全新版本号**尚未产出任何成功 Release 资产**的 CI 调试阶段，方可在用户知情下顺延修复并重试；正式发布后一律只增不改。

## 3. 仓库版本一致性约束

- 打 `v*` 标签前，必须核对以下四处完全一致（忽略标签前缀 `v`）：
  1. 根目录 `Cargo.toml` 的 `[workspace.package].version`
  2. `Cargo.lock` 中 `name = "musicdesk"` 的 `version`
  3. 附注 Git 标签 `v<version>`
  4. 打包产出的安装器/归档文件名及 `update-*.json` 中的 `version` 字段
- 禁止在未同步更新 `Cargo.toml` 版本（导致 `CARGO_PKG_VERSION` 与发布标签不一致，进而引起应用内自更新死循环）的情况下直接推送正式发布标签。
