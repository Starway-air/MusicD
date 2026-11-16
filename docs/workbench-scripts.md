# 工作台流程与动作

本文描述当前已经实现的流程/动作模型与执行边界。用户界面见 [ui-workflows.md](ui-workflows.md)，数据与文件安全约定见 [architecture.md](architecture.md)，当前验证状态见 [handoff.md](handoff.md)。

## 数据与迁移

- 流程存于 `workbench.json`，动作定义存于 `actions.json`；流程包是 `.mdflow.json`，动作包是 `.mdaction.zip`。
- 加载时兼容 v1 的流程内嵌动作与仅有 `code` 的动作，但**不会**把旧脚本当成可执行实现。
- 动作定义包含类别、版本、输入/输出描述、作用目标、权限、资源范围、并发/错误策略与实现哈希；这些元数据不代表执行器已经具备对应能力，未接入执行器的动作在预览/执行前会被明确阻止。

## 动作实现类型

`CustomAction.implementation` 决定执行行为，流程步骤只保存参数值：

| 类型 | 执行方 | 可编辑内容 |
| --- | --- | --- |
| `rename { pattern }` | Rust 执行器 | 模板、参数定义 |
| `move { destination }` / `copy { destination }` | Rust 执行器 | 目标模板、参数定义 |
| `script { source }` | QuickJS 沙箱 + Rust 宿主 | 脚本、参数定义 |
| `unsupported` | 无 | 只能查看；预览/执行会报错 |

- 内置动作固定自己的 Rust 实现，动作库里只能改名称、作用目标、参数元数据，并可恢复默认；执行代码不可替换。
- 自定义动作可以选择上表前三种实现；不存在“可编辑代码但实际不生效”的入口。
- 实现哈希覆盖 `code` 与 `implementation`，修改任一都会让旧哈希失效。

## 脚本动作

设计者编写：

```js
function run(ctx, item, input) {
  const suffix = input.suffix || "";
  return { kind: "rename", name: `${item.stem}${suffix}.${item.extension}` };
}
```

- `item`：`path / file_name / stem / extension / title / artist / album / duration_seconds / size_bytes / inputs`，其中 `inputs` 是流程运行期输入。
- `input`：本步骤参数，已按动作定义校验（必填、类型、选项、多选子集）。
- 返回值必须是执行指令：
  - `{ kind: "rename", name }`
  - `{ kind: "copy", destination }` / `{ kind: "move", destination }`（绝对目录）
  - `{ kind: "skip" }`
- 脚本在 QuickJS 中运行，不提供文件、网络或系统能力；宿主持有 IO 权限，先校验指令（重命名禁止路径分隔符，复制/移动必须是绝对路径且不含 `..`），再走预览、批内重复目标、已存在文件与并发冲突检查，最后落盘。脚本决定行为，但无法绕过覆盖保护。
- 当前实现按“每个文件一个宿主进程”执行脚本，大库预览会偏慢；批量宿主尚未实现。

## 参数与表单

参数（`ActionInput`）支持：

| 类型 | 流程/运行表单控件 |
| --- | --- |
| `text` | 文本框 |
| `number` | 数字输入（保存时校验可解析） |
| `boolean` | 复选/开关 |
| `choice` | 下拉选择，值必须属于 `choices` |
| `multi_choice` | 可点选 chip，保存为数组，元素必须属于 `choices` |
| `file` / `folder` | 文本框 + 原生文件/目录选择器 |

每个参数包含标识、显示名、必填、默认值与提示；流程编辑器按定义渲染控件，用户不需要看脚本或 JSON。

动作模板支持标签变量（`{title}`、`{artist}`、`{ext}` 等）以及 `{param:<id>}`、`{input:<id>}` 引用；引用会递归替换（内置模板引用步骤模板再引用运行期输入也能解析）。

## 流程与运行

- 流程按顺序处理工作集内的文件，`parallelism` 限制同时处理的文件数；每个文件按步骤顺序执行。
- 流程可声明 `requires_files` 与 `runtime_inputs`，三类可叠加：无需文件、先选文件、运行前填写输入。步骤作用于音频文件却没有选择文件时会被阻止。
- 运行按钮先弹出对话框：有运行期输入时先填表单，再生成逐文件预览（目标完整路径）；预览有错误时执行按钮禁用。点执行会重新构建计划、再次检查冲突与已存在文件，不覆盖任何文件。
- 不同流程只有在动作 ID 与规范化输入文件都重叠时才提示冲突。
- 每次执行追加一行 `workbench-runs.jsonl`（时间、流程、文件数、成功/失败、前 5 条错误）。没有独立的运行历史浏览界面。

## 动作库编辑器

动作库左侧列出内置与自定义动作（名称、ID、执行状态），右侧是四个编号设计区：

1. 基本信息：标题与作用目标；
2. 执行实现：内置只读说明，或自定义动作的实现类型 + 脚本/模板；
3. 自定义参数：参数列表与表单定义；
4. 表单预览：保存后流程编辑器将生成的控件清单。

脚本模板按三段注释组织：读取参数 → 计算目标 → 返回指令。保存动作时校验定义并迁移引用流程中的参数值；修改参数定义会同步清理/补回流程步骤里的参数值。

旧版只有 `code` 的动作在执行状态里显示“未接入执行器”，编辑器提供“转为脚本动作”入口：把旧源码（空的则用三段模板）填入脚本区，设计者检查返回值并保存后才变为可执行。

## 明确未实现

- 目录监视、自动/定时触发、逐对象进度与取消、运行历史浏览界面。
- 脚本批量执行宿主（当前为每文件一个进程）。
- 动作级权限声明与运行时能力授权（脚本本身无 IO 权限，但还没有按动作配置的权限宿主）。

## 开源参考

- [Node-RED Editor Guide](https://nodered.org/docs/user-guide/editor)：节点列表与属性面板分区、选中后配置。
- [n8n workflow editor](https://docs.n8n.io/build/understand-workflows/create-and-run-workflows)：按节点配置输入与执行顺序。只借鉴交互，不引入其许可源码。
- [MusicBrainz Picard file naming](https://picard-docs.musicbrainz.org/v2.13/en/config/options_filerenaming_editor.html)（GPL-2.0）与 [beets path formats](https://beets.readthedocs.io/en/stable/reference/pathformat.html)：命名模板与标签变量，仅参考表达方式，不复制实现。
- [Apple Shortcuts](https://support.apple.com/guide/shortcuts/welcome/ios) 的动作参数表单思路（专有软件，只参考交互）。

代码复用按各项目许可证及 `licenses/` 通知执行。
