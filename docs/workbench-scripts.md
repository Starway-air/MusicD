# 工作台流程与动作

本文区分已实现能力与后续执行器设计。用户界面见 [ui-workflows.md](ui-workflows.md)，数据和文件安全约定见 [architecture.md](architecture.md)，交接状态见 [handoff.md](handoff.md)。

## 当前实现

- 流程按顺序处理工作集内的文件；每个文件按步骤顺序执行，流程并行度限制同时处理的文件数。
- 当前生产执行器支持标签模板重命名、复制和移动。执行前重新构建计划，拒绝路径逃逸、批内重复目标和已存在目标；不覆盖文件。移动在目标复制成功后才删除源文件。
- 流程状态存于 `workbench.json`，动作定义存于 `actions.json`。保留旧流程内嵌动作格式的读取迁移。流程包使用 `.mdflow.json`；动作包使用 `.mdaction.zip`。
- 动作 schema 可声明输入类型、显示名、必填、默认值、提示和枚举项；流程编辑器据此显示控件。保存动作定义时校验并迁移引用流程中的参数值。
- 动作包和流程包导入前检查 ID/版本、权限声明及冲突，供用户审阅；拒绝的导入不应部分写入。
- 自定义源码可在独立 QuickJS worker 中运行 JSON 样例。worker 不提供文件、网络或系统能力，因此样例通过不代表它能在生产流程中执行。
- 内置动作实现位于 Rust 执行器中。动作库可编辑允许覆盖的名称、目标和参数元数据，并恢复默认值；不能编辑或热替换 Rust 执行代码。内置动作参数 ID 和类型受对应执行器约束。

动作定义包含类别、版本、输入/输出描述、目标、权限、资源范围、并发/错误策略与实现哈希等元数据；这些声明不代表执行器已经实现其能力。未接入执行器的动作必须在预览/执行前明确阻止，不能空跑或报告成功。

## 生产自定义动作的完成条件

自定义脚本目前不是生产动作。要接入流程执行，至少需要先完成以下宿主合同：

- 独立版本化 worker；限定内存、运行时间、消息大小、日志和并发，worker 退出后正确释放资源。
- 只向动作暴露用户授权的文件/标签能力；路径必须限制在工作集或用户指定根目录，默认禁止覆盖。
- 输入输出按声明 schema 验证；对取消、进度、逐文件结果、结构化错误和运行记录定义稳定协议。
- 包更新前展示源码版本/哈希和权限变化；流程包不能携带密钥、用户参数、绝对路径或媒体内容。
- 用真实文件夹具验证拒绝越权路径、覆盖、伪造输出、超时和 worker 崩溃，并证明失败不会误报成功。

目前动作 schema、包导入审阅和纯 JSON 样例 worker 已有实现；以上生产权限宿主和流程脚本执行尚未完成。插件来源 worker 服务另一套协议和用途，不能直接作为通用动作沙箱。

## 编辑器设计

当前采用线性步骤列表和选中步骤参数面板，步骤顺序与逐文件顺序执行一致；支持整行拖动、双击流程编辑和相对选中动作前/后插入。自由连线 DAG 会增加分支、依赖和运行状态模型，当前执行器没有这些语义，因此不纳入现有流程编辑器。

参数优先使用声明式控件：有限选项用下拉选择，布尔值用开关/复选控件，只有自由文本才输入字符串；自由文本可配置 placeholder。动作设计与流程使用分离：动作定义提供稳定 ID、可读名称和 schema，流程仅保存动作引用和用户参数。

## 开源交互参考

- [Node-RED Editor Guide](https://nodered.org/docs/user-guide/editor) 与 [node editing](https://nodered.org/docs/user-guide/editor/workspace/nodes)：动作列表与属性面板分区、选中节点后配置。
- [n8n workflow editor](https://docs.n8n.io/build/understand-workflows/create-and-run-workflows)：按节点配置输入和执行顺序。只借鉴交互；不引入其商业许可源码。
- [MusicBrainz Picard file naming](https://picard-docs.musicbrainz.org/v2.13/en/config/options_filerenaming_editor.html)：通过示例显示命名模板输出。Picard 为 GPL-2.0，不复制实现。
- [beets path formats](https://beets.readthedocs.io/en/stable/reference/pathformat.html)：标签变量用于目标路径。参考路径模板表达，不搬运实现代码。

参考资料用于界面和行为决策，不是 MusicDesk 已实现其全部功能的证明。代码复用按各项目许可证及 `licenses/` 通知执行。
