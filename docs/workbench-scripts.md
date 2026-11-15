# 工作台自定义动作脚本接口草案

状态：接口草案；动作定义编辑、独立动作库和 `.mdaction.zip` 导入/导出已有首版。动作可选择音频文件、自动化流程、本地曲库或系统作为目标；动作参数可通过图形编辑器声明类型、默认值、文本提示和枚举值；流程编辑器据此生成输入框、下拉选择或布尔控件。动作保存后会校验并更新引用该动作的流程步骤。单独动作包导入会显示版本及权限差异并要求用户确认。动作库可在独立受限 worker 中运行 JSON 样例，但 worker 不暴露文件、网络或系统能力。自定义源码尚不能通过工作流执行；流程 v1 可引用并携带已安装的动作定义，流程包导入现在会先审阅新增动作的版本、许可证和权限，冲突时整包拒绝，确认后才安装。生产工作流执行器和完整权限宿主仍待实现，本文件不代表这些能力已可用于生产流程。

## 设计目标

自定义动作是一种可分享的工作台能力；流程只是对动作的顺序和参数赋值。动作包与流程包分离，流程包可以携带未安装的动作实现，但导入时须先显示来源、版本、权限和文件变更范围，再由用户确认安装。插件代码属于受信任代码，执行放在独立进程，不把进程内 JS 运行时当安全边界。

## 拟定动作包

动作包为 ZIP，包含 `manifest.json`、入口 JS 文件和可选 README/许可证。清单建议字段：

```json
{
  "formatVersion": 1,
  "id": "example.normalize-tags",
  "name": "标准化标签",
  "version": "1.0.0",
  "license": "MIT",
  "entry": "action.js",
  "capabilities": ["audio.metadata.read", "audio.metadata.write"],
  "inputs": [
    { "id": "trimWhitespace", "type": "boolean", "label": "清理首尾空格", "default": true }
  ]
}
```

入口提供 `async function run(ctx, item, input)`，返回结构化结果，不直接打印密钥或写任意路径。计划的上下文能力为：`ctx.log(level, message)`、`ctx.checkCancelled()`、`ctx.reportProgress(value)`、`ctx.metadata.read()`、`ctx.metadata.write(patch)`、`ctx.files.copy/move/rename(...)` 和 `ctx.match.search(query, fields)`。每个能力需在清单声明并经用户授权；写标签沿用 MusicDesk 的字段可写验证和覆盖设置。

## 执行约定

- 输入由 JSON Schema 子集描述：文字、数字、布尔、文件夹、文件和枚举。图形编辑器据 schema 生成控件，同时保留高级 JSON/代码视图；动作必须给出参数校验和错误信息。
- 文件读取仅限已导入工作集。写入目标必须落在用户明确选择的根目录，默认禁止覆盖。网络和外部程序默认关闭，不能从工作流导出 API Key、密码或 Windows 凭据引用的实际值。
- 每个动作有稳定 ID、语义版本、哈希和最小宿主 API 版本。重新导入同 ID 不同哈希的代码须视作更新并显示差异；流程包锁定动作版本，缺失版本时预览阻止执行。
- 宿主以 JSON Lines 传递请求、进度、日志、取消和结果；限制脚本时间、内存、日志量、输入输出大小。取消在文件边界和动作检查点生效，执行结果按文件记录。
- 自定义动作功能包和自动化流程包分别导入/导出。流程包只携带所引用动作的实现与许可证，不携带用户配置、密钥、绝对文件路径或文件内容。

## 开源参考

[Node-RED Editor Guide](https://nodered.org/docs/user-guide/editor) 将 palette、workspace、sidebars 分区；[Node editing](https://nodered.org/docs/user-guide/editor/workspace/nodes) 说明双击节点后在 Properties 面板编辑配置；[n8n workflow editor](https://docs.n8n.io/build/understand-workflows/create-and-run-workflows) 也采用选中画布节点并配置节点参数的工作流。MusicDesk 采用线性步骤列表与选中步骤配置面板，不采用自由画布，因为当前每个文件上的动作严格按顺序执行；Node-RED 使用 Apache-2.0，n8n 当前源码许可和商业条款与 MIT 不同，本项目只参考交互，不引入代码。

[Picard file naming editor](https://picard-docs.musicbrainz.org/v2.13/en/config/options_filerenaming_editor.html) 用 Before/After 样例显示命名脚本的实际输出；[Picard scripting](https://picard-docs.musicbrainz.org/en/latest/variables/variables.html) 与 [beets path formats](https://beets.readthedocs.io/en/stable/reference/pathformat.html) 使用标签变量表达目标路径。MusicDesk 借鉴变量模板和预览实际目标的原则，不复制 Picard 的 GPL-2.0 实现；beets 为 MIT。当前实现范围与未实现项见 [架构说明](architecture.md#自动化工作台首阶段2026-11-14) 和 [交接记录](handoff.md)。


## 2026-11-15 流程模型与资源冲突约定

当前代码仍只有手动触发的 rename/copy/move 执行器。动作定义模型包含 Trigger、Filter、ObjectAction、GlobalAction、Verify 五类；清单声明输入/输出、版本、资源范围、并发策略、错误策略和权限。流程包与独立动作包已可分别导入/导出，脚本包格式落地为 ZIP，含 `manifest.json` 和入口源码；当前 manifest schema 仍使用 MusicDesk serde JSON 结构。自定义脚本与自动触发器均未执行。后续有 worker 时，触发输出再由有版本的对象包传给线性节点链，首版不引入复杂 DAG 编辑器。

动作清单额外定义 `resourceScope`（per_file、path_prefix、global）、`concurrencyPolicy`（parallel_safe、serialize_by_resource、ask_on_overlap、exclusive）和 `idempotent`。同一资源的写动作由执行器锁住，不让脚本自行绕过。交互流程发现冲突先询问；后台流程按策略排队、跳过或替换尚未开始的同资源任务，不可依赖无人值守弹窗。运行记录保存版本、输入摘要、对象结果、耗时、错误和重试次数，不保存文件内容或密钥。

后台触发以 OS 文件通知作为首选，稳定性确认后只提交新增/变化文件；低频定时器采用单个 Tokio 调度器等待下一截止时间，支持启动时、文件稳定后、间隔和每日时间窗等触发。文件系统通知丢失时再由较长恢复周期校准。触发器具备去重键与节流设置；空闲期间不扫描曲库、不解码音频、不唤醒 GPU。关机、外部程序等全局副作用动作默认关闭，允许用户在使用参数编辑时明确选择启用。

动作设计视图负责编辑代码、输入/输出 schema、权限及资源并发声明，并提供本地样例测试；流程使用视图只展示 schema 派生出的待填参数，不要求用户理解代码。`*.mdaction.zip` 单独分发动作，`*.mdflow.json` 保存流程引用与用户填写值；选择“携带未安装动作”导出时再附动作源码、许可证与哈希。导入需先列出替换/新增动作及权限差异，更新失败保留旧版本。

实现参考：[Node-RED flow concepts](https://nodered.org/docs/user-guide/concepts)、[Node-RED editor](https://nodered.org/docs/user-guide/editor/workspace)、[Temporal workflow execution](https://docs.temporal.io/workflows)。Temporal 的集群式持久执行不适合当前桌面程序体积，MusicDesk 仅借鉴可观测运行、重试和并发资源建模。
