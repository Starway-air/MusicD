use super::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub(crate) struct DraftSession {
    id: String,
    original: WorkbenchState,
    selected: Option<String>,
    undo: Vec<(WorkbenchState, String)>,
    epoch: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Proposal {
    #[serde(default)]
    workflow_id: Option<String>,
    name: String,
    file_mode: WorkFilePolicy,
    #[serde(default)]
    runtime_inputs: Vec<ActionInput>,
    steps: Vec<ProposedStep>,
    #[serde(default)]
    edges: Vec<WorkflowEdge>,
    #[serde(default)]
    actions: Vec<ProposedAction>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProposedStep {
    #[serde(default)]
    id: Option<String>,
    action_id: String,
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default)]
    parameters: serde_json::Map<String, Value>,
    #[serde(default)]
    parallelism: Option<usize>,
    #[serde(default)]
    x: Option<i32>,
    #[serde(default)]
    y: Option<i32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProposedAction {
    id: String,
    name: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    inputs: Vec<ActionInput>,
    #[serde(default)]
    outputs: Vec<ActionOutput>,
    #[serde(default)]
    output_labels: BTreeMap<String, String>,
    source: String,
    #[serde(default)]
    required_capabilities: Vec<String>,
}

fn path_like(value: &str) -> bool {
    value.contains(":\\")
        || value.contains(":/")
        || value.contains("\\\\")
        || value.starts_with('/')
}

pub(super) fn runtime_binding(value: &Value) -> Option<&str> {
    value
        .as_object()
        .filter(|map| map.len() == 1)?
        .get("$input")?
        .as_str()
}

pub(super) fn step_output_binding(value: &Value) -> Option<(&str, &str)> {
    let from = value
        .as_object()
        .filter(|map| map.len() == 1)?
        .get("$from")?
        .as_object()?;
    Some((from.get("step")?.as_str()?, from.get("output")?.as_str()?))
}

pub(super) fn check_bindings(flow: &Workflow, revisions: &[CustomAction]) -> Result<()> {
    for step in &flow.steps {
        let Some(action) = resolve_action(step, revisions) else {
            continue;
        };
        for field in &action.inputs {
            let Some(id) = step.parameters.get(&field.id).and_then(runtime_binding) else {
                continue;
            };
            let input = flow
                .runtime_inputs
                .iter()
                .find(|i| i.id == id)
                .with_context(|| format!("{} 引用了已移除的运行输入 {id}", field.label))?;
            if input.kind.canonical() != field.kind.canonical()
                || (field.required && !input.required)
                || input.choices.iter().any(|c| {
                    !super::choice_options::has_choice_value(
                        &field.choices,
                        super::choice_options::choice_value(c),
                    )
                })
            {
                bail!("运行输入 {} 与动作参数 {} 不兼容", input.label, field.label);
            }
        }
    }
    Ok(())
}

pub(super) fn check_output_bindings(flow: &Workflow, revisions: &[CustomAction]) -> Result<()> {
    let check =
        |from_step: &str, from_output: &str, to_index: usize, to_input: &str| -> Result<()> {
            let (index, source) = flow
                .steps
                .iter()
                .enumerate()
                .find(|(_, step)| step.id == from_step)
                .with_context(|| format!("找不到上游步骤 {from_step}"))?;
            let target = &flow.steps[to_index];
            if index >= to_index {
                bail!("步骤 {} 的上游 {} 必须排在它之前", target.id, source.id);
            }
            if target.enabled && !source.enabled {
                bail!("步骤 {} 引用了已停用的上游 {}", target.id, source.id);
            }
            let output = resolve_action(source, revisions)
                .and_then(|action| action.outputs.iter().find(|port| port.id == from_output))
                .with_context(|| format!("找不到上游端口 {from_step}.{from_output}"))?;
            let input = resolve_action(target, revisions)
                .and_then(|action| action.inputs.iter().find(|port| port.id == to_input))
                .with_context(|| format!("找不到下游端口 {}.{to_input}", target.id))?;
            let compatibility = action_source::check_port_compatibility(output.kind, input.kind);
            if !compatibility.is_usable() {
                bail!(
                    "{from_step}.{from_output} → {}.{to_input}：{}",
                    target.id,
                    compatibility.label()
                );
            }
            Ok(())
        };
    for (index, step) in flow.steps.iter().enumerate() {
        for (input, binding) in &step.parameters {
            if let Some((source, output)) = step_output_binding(binding) {
                check(source, output, index, input)?;
            }
        }
    }
    let mut connected = HashSet::new();
    for edge in &flow.edges {
        let index = flow
            .steps
            .iter()
            .position(|step| step.id == edge.to_step_id)
            .with_context(|| format!("找不到连线目标步骤 {}", edge.to_step_id))?;
        if !connected.insert((&edge.to_step_id, &edge.to_input)) {
            bail!("目标端口 {}.{} 有多个连接", edge.to_step_id, edge.to_input);
        }
        check(&edge.from_step_id, &edge.from_output, index, &edge.to_input)?;
        if flow.steps[index]
            .parameters
            .get(&edge.to_input)
            .and_then(step_output_binding)
            != Some((&edge.from_step_id, &edge.from_output))
        {
            bail!(
                "步骤 {} 的连线与参数 {} 的绑定不一致",
                edge.to_step_id,
                edge.to_input
            );
        }
    }
    Ok(())
}

fn redact(value: &mut Value, paths: &mut Vec<String>) {
    match value {
        Value::String(text) if path_like(text) => {
            let index = paths
                .iter()
                .position(|previous| previous == text)
                .unwrap_or_else(|| {
                    paths.push(text.clone());
                    paths.len() - 1
                });
            *text = format!("{{{{local_path_{}}}}}", index + 1);
        }
        Value::Array(items) => items.iter_mut().for_each(|v| redact(v, paths)),
        Value::Object(map) => map.values_mut().for_each(|v| redact(v, paths)),
        _ => (),
    }
}

fn restore_paths(value: &mut Value, paths: &[String]) -> Result<()> {
    match value {
        Value::String(text) if text.contains("{{local_path_") => {
            for (index, path) in paths.iter().enumerate() {
                *text = text.replace(&format!("{{{{local_path_{}}}}}", index + 1), path);
            }
            if text.contains("{{local_path_") {
                bail!("回复引用了不存在的本地路径");
            }
        }
        Value::Array(items) => {
            for item in items {
                restore_paths(item, paths)?;
            }
        }
        Value::Object(map) => {
            for item in map.values_mut() {
                restore_paths(item, paths)?;
            }
        }
        _ => (),
    }
    Ok(())
}

impl crate::MusicDesk {
    pub(super) fn open_action_sample(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.check_designer_source()?;
        let action = self.action_from_designer(cx)?;
        let mut fields = HashMap::new();
        for input in &action.inputs {
            let value = action_input_default(input)
                .as_ref()
                .map(value_to_input_text)
                .unwrap_or_default();
            let field = if matches!(input.kind, InputKind::Number | InputKind::Boolean) {
                cx.new(|cx| {
                    InputState::new(window, cx)
                        .default_value(value)
                        .placeholder(input.placeholder.clone().unwrap_or_default())
                })
            } else {
                let entity = crate::ui::wrapped_input(
                    window,
                    cx,
                    1,
                    4,
                    input.placeholder.clone().unwrap_or_default(),
                );
                entity.update(cx, |state, cx| state.set_value(value, window, cx));
                entity
            };
            cx.observe(&field, |_, _, cx| cx.notify()).detach();
            fields.insert(input.id.clone(), field);
        }
        let flow = Workflow {
            name: format!("样例 · {}", action.name),
            runtime_inputs: action.inputs.clone(),
            work_files: Some(WorkFilePolicy::None),
            ..Workflow::default()
        };
        self.workbench_run_dialog = Some(RunDialog {
            id: new_id(),
            sample_action: Some(action),
            include_files: false,
            flow,
            files: Vec::new(),
            fields,
            plan: None,
            retry_plan: None,
            row_limit: 1,
            selecting_tracks: false,
            track_filter_input: None,
            result_filter: ResultRowFilter::All,
            output_review: None,
            show_steps: false,
            show_log: false,
            show_advanced_inputs: false,
            permission_confirmed: false,
            open_choice: None,
            busy: false,
            executing: false,
            progress: Arc::new(run_plan::RunProgress::default()),
            report: None,
            error: None,
        });
        cx.notify();
        Ok(())
    }
    pub(super) fn toggle_runtime_parameter(
        &mut self,
        step_id: &str,
        field: &ActionInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut inputs = match self.workbench_flow_inputs_from_editor(cx) {
            Ok(inputs) => inputs,
            Err(error) => {
                self.show_toast(&format!("运行输入定义有误：{error:#}"), true, cx);
                return;
            }
        };
        let version = self
            .workbench_ui
            .flow_version_input
            .read(cx)
            .value()
            .trim()
            .to_owned();
        let Some(flow) = self
            .workbench_state
            .workflows
            .iter_mut()
            .find(|f| Some(&f.id) == self.workbench_selected.as_ref())
        else {
            return;
        };
        let Some(step) = flow.steps.iter_mut().find(|s| s.id == step_id) else {
            return;
        };
        if let Some(id) = step
            .parameters
            .get(&field.id)
            .and_then(runtime_binding)
            .map(str::to_owned)
        {
            step.parameters.remove(&field.id);
            if let Some(value) = action_input_default(field) {
                step.parameters.insert(field.id.clone(), value);
            }
            if !flow
                .steps
                .iter()
                .flat_map(|s| s.parameters.values())
                .any(|v| runtime_binding(v) == Some(&id))
            {
                inputs.retain(|i| i.id != id);
            }
        } else {
            let mut input = field.clone();
            input.id = format!("run_{}", new_id());
            step.parameters
                .insert(field.id.clone(), json!({"$input":input.id}));
            inputs.push(input);
        }
        flow.runtime_inputs = inputs;
        flow.version = version;
        let updated = flow.clone();
        self.workbench_load_flow_inputs(&updated, window, cx);
        self.workbench_select_step(step_id, window, cx);
    }
    pub(crate) fn workbench_begin_draft(&mut self) {
        if self.workbench_draft.is_none() {
            self.workbench_flow_show_inputs = false;
            self.workbench_draft = Some(DraftSession {
                id: new_id(),
                original: self.workbench_state.clone(),
                selected: self.workbench_selected.clone(),
                undo: Vec::new(),
                epoch: 0,
            });
        }
    }

    fn restore_design(&mut self, state: WorkbenchState) {
        self.workbench_state.workflows = state.workflows;
        self.workbench_state.custom_actions = state.custom_actions;
        self.workbench_state.action_history = state.action_history;
    }

    pub(crate) fn workbench_has_unsaved_draft(&self, cx: &App) -> bool {
        let Some(session) = self.workbench_draft.as_ref() else {
            return false;
        };
        if session.epoch > 0 || !session.undo.is_empty() {
            return true;
        }
        if self.workbench_state.workflows != session.original.workflows
            || self.workbench_state.custom_actions != session.original.custom_actions
            || self.workbench_state.action_history != session.original.action_history
        {
            return true;
        }
        let Some(original_flow) = session
            .original
            .workflows
            .iter()
            .find(|flow| Some(&flow.id) == self.workbench_selected.as_ref())
        else {
            return true;
        };
        match self.editor_flow(cx) {
            Ok(current_flow) => &current_flow != original_flow,
            Err(_) => true,
        }
    }

    pub(crate) fn workbench_discard_draft(&mut self) {
        if let Some(session) = self.workbench_draft.take() {
            self.restore_design(session.original);
            self.workbench_selected = session.selected;
            self.workbench_selected_step = None;
            self.workbench_ui.pending_step_fields.clear();
            self.workbench_ui.flow_issues_open = false;
        }
    }

    pub(super) fn workbench_commit_draft(&mut self, cx: &mut Context<Self>) -> bool {
        if let Err(error) = save_state(&mut self.workbench_state) {
            self.show_toast(&format!("流程未保存：{error:#}"), true, cx);
            return false;
        }
        self.workbench_draft = None;
        self.workbench_ui.pending_step_fields.clear();
        self.workbench_ui.flow_issues_open = false;
        true
    }

    pub(super) fn stage_editor(&mut self, cx: &mut Context<Self>) -> Result<String> {
        let flow = self.editor_flow(cx)?;
        let revisions = self.workbench_action_revisions();
        check_bindings(&flow, &revisions)?;
        validate_workflow(
            &flow,
            &revisions
                .iter()
                .map(|a| a.id.as_str())
                .chain(flow.steps.iter().map(|s| s.action_id.as_str()))
                .collect(),
        )?;
        for step in &flow.steps {
            let action = resolve_action(step, &revisions).with_context(|| {
                format!("找不到动作修订 {} {}", step.action_id, step.action_version)
            })?;
            validate_action(action)?;
            if step.enabled
                && let Some(reason) = action_block_reason(action)
            {
                bail!("步骤「{}」：{reason}", action.name);
            }
            validate_step_parameters(step, action)?;
        }
        let id = flow.id.clone();
        if let Some(existing) = self
            .workbench_state
            .workflows
            .iter_mut()
            .find(|f| f.id == id)
        {
            *existing = flow;
        }
        Ok(id)
    }

    pub(super) fn editor_flow(&self, cx: &App) -> Result<Workflow> {
        let mut flow = self
            .workbench_state
            .workflows
            .iter()
            .find(|f| Some(&f.id) == self.workbench_selected.as_ref())
            .cloned()
            .context("请打开流程草稿")?;
        flow.name = self
            .workbench_name_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        flow.version = self
            .workbench_ui
            .flow_version_input
            .read(cx)
            .value()
            .trim()
            .to_owned();
        flow.parallelism = self
            .workbench_parallelism_input
            .read(cx)
            .value()
            .parse()
            .context("并行度应为 1 到 64")?;
        flow.runtime_inputs = self.workbench_flow_inputs_from_editor(cx)?;
        let revisions = self.workbench_action_revisions();
        for step in &mut flow.steps {
            if self.workbench_selected_step.as_deref() == Some(step.id.as_str()) {
                let raw = self
                    .workbench_ui
                    .step_parallelism_input
                    .read(cx)
                    .value()
                    .trim()
                    .to_owned();
                step.parallelism = if raw.is_empty() {
                    None
                } else {
                    let parsed: usize = raw.parse().context("步骤并行度应为 1 到 64")?;
                    if !(1..=64).contains(&parsed) {
                        bail!("步骤并行度应为 1 到 64");
                    }
                    Some(parsed)
                };
            }
            if let (Some(action), Some(fields)) = (
                resolve_action(step, &revisions),
                self.workbench_step_fields(step),
            ) {
                for input in &action.inputs {
                    if step.parameters.get(&input.id).is_some_and(|value| {
                        runtime_binding(value).is_some() || step_output_binding(value).is_some()
                    }) {
                        continue;
                    }
                    let Some(field) = fields.get(&input.id) else {
                        continue;
                    };
                    let text = field.read(cx).value().to_string();
                    if let Some(value) = input_validation::field_value(input, &text)
                        .with_context(|| format!("参数「{}」", input.label))?
                    {
                        step.parameters.insert(input.id.clone(), value);
                    } else {
                        step.parameters.remove(&input.id);
                    }
                }
            }
        }
        Ok(flow)
    }

    fn context_parts(&self, cx: &App) -> Result<(String, Value, Vec<String>)> {
        let draft = self.workbench_draft.as_ref().context("草稿已关闭")?;
        let flow = self.editor_flow(cx)?;
        let catalog = self
            .workbench_action_library_items()
            .into_iter()
            .map(|a| {
                json!({
                    "id": a.id,
                    "name": a.name,
                    "version": a.version,
                    "description": a.description,
                    "inputs": a.inputs,
                    "outputs": a.outputs,
                    "output_labels": a.output_labels,
                    "status": action_execution_status(&a)
                })
            })
            .collect::<Vec<_>>();
        let mut info = json!({
            "flow": {
                "name": flow.name,
                "file_mode": flow.work_file_policy(),
                "runtime_inputs": flow.runtime_inputs,
                "steps": flow.steps.iter().map(|s| json!({
                    "id": s.id,
                    "action_id": s.action_id,
                    "parameters": s.parameters,
                    "parallelism": s.parallelism
                })).collect::<Vec<_>>(),
                "edges": flow.edges,
            },
            "catalog": catalog,
            "capabilities": [
                "rename", "copy", "move", "skip",
                "directory_snapshot", "parse_playlist",
                "download_tracks", "auto_match", "filter_audio",
                "fs_scan", "fs_read", "fs_write",
                "tags_read", "tags_write", "lyrics", "cover",
                "search", "http", "path", "run_program", "shutdown"
            ]
        });
        let originals = &draft.original.custom_actions;
        let editable=self.workbench_state.custom_actions.iter().filter(|action| !originals.iter().any(|old|old.id==action.id)).map(|action| {
            let source=match &action.implementation {ActionImplementation::Script{source}=>source.as_str(),_=>""};
            json!({"id":action.id,"name":action.name,"inputs":action.inputs,"source":source,"required_capabilities":action.required_capabilities})
        }).collect::<Vec<_>>();
        info["editable_actions"] = json!(editable);
        let key = serde_json::to_vec(&(&draft.id, draft.epoch, &flow, &info))?;
        let mut paths = Vec::new();
        redact(&mut info, &mut paths);
        Ok((format!("{:x}", Sha256::digest(key)), info, paths))
    }

    fn home_context_parts(&self) -> Result<(String, Value, Vec<String>)> {
        let catalog = self
            .workbench_action_library_items()
            .into_iter()
            .map(|a| {
                json!({
                    "id": a.id,
                    "name": a.name,
                    "version": a.version,
                    "description": a.description,
                    "inputs": a.inputs,
                    "outputs": a.outputs,
                    "output_labels": a.output_labels,
                    "status": action_execution_status(&a)
                })
            })
            .collect::<Vec<_>>();
        let workflows = self
            .workbench_state
            .workflows
            .iter()
            .map(|f| {
                json!({
                    "id": f.id,
                    "name": f.name,
                    "file_mode": f.work_file_policy(),
                    "steps": f.steps.len()
                })
            })
            .collect::<Vec<_>>();
        let mut info = json!({
            "mode": "home",
            "selected_assets_count": self.workbench_selected_assets.len(),
            "total_assets_count": self.workbench_state.assets.len(),
            "workflows": workflows,
            "catalog": catalog,
            "capabilities": [
                "rename", "copy", "move", "skip",
                "directory_snapshot", "parse_playlist",
                "download_tracks", "auto_match", "filter_audio",
                "fs_scan", "fs_read", "fs_write",
                "tags_read", "tags_write", "lyrics", "cover",
                "search", "http", "path"
            ]
        });
        let key = serde_json::to_vec(&(&workflows, &self.workbench_state.custom_actions))?;
        let mut paths = Vec::new();
        redact(&mut info, &mut paths);
        Ok((format!("home:{:x}", Sha256::digest(key)), info, paths))
    }

    pub(super) fn workbench_ai_context(&self, cx: &App) -> Result<(String, Value, Vec<String>)> {
        if self.workbench_draft.is_some() {
            self.context_parts(cx)
        } else {
            self.home_context_parts()
        }
    }

    fn display_draft(&mut self, flow: &Workflow, window: &mut Window, cx: &mut Context<Self>) {
        self.workbench_name_input
            .update(cx, |i, cx| i.set_value(flow.name.clone(), window, cx));
        self.workbench_parallelism_input.update(cx, |i, cx| {
            i.set_value(flow.parallelism.to_string(), window, cx)
        });
        self.workbench_load_flow_inputs(flow, window, cx);
        self.workbench_selected_step = None;
        cx.notify();
    }

    fn apply_action_deltas(
        &mut self,
        upserts: Vec<CustomAction>,
        deletes: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<String> {
        let mut logs = Vec::new();
        for id in &deletes {
            if !is_builtin_action_id(id) {
                self.workbench_state.custom_actions.retain(|a| a.id != *id);
                self.workbench_state.action_history.retain(|a| a.id != *id);
                logs.push(format!("删除动作 · {id}"));
            }
        }
        for action in upserts {
            if let Some(pos) = self
                .workbench_state
                .custom_actions
                .iter()
                .position(|a| a.id == action.id)
            {
                self.workbench_state.custom_actions[pos] = action.clone();
                logs.push(format!("更新动作 · {}（{}）", action.name, action.id));
            } else {
                self.workbench_state.custom_actions.push(action.clone());
                logs.push(format!("新增动作 · {}（{}）", action.name, action.id));
            }
            if self.workbench_action_selected_id.as_deref() == Some(action.id.as_str()) {
                self.workbench_select_action(&action.id, window, cx);
            }
        }
        logs
    }

    fn append_custom_actions(&mut self, actions: Vec<CustomAction>) {
        for action in actions {
            if let Some(pos) = self
                .workbench_state
                .custom_actions
                .iter()
                .position(|a| a.id == action.id)
            {
                self.workbench_state.custom_actions[pos] = action;
            } else {
                self.workbench_state.custom_actions.push(action);
            }
        }
    }

    pub(super) fn workbench_apply_agent_outcome(
        &mut self,
        origin: (&str, Option<&str>, &[String]),
        delta: (Vec<CustomAction>, Vec<String>, Option<Value>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(String, Option<Value>)> {
        let (base, origin_flow_id, origin_paths) = origin;
        let (upserts, deletes, mut bundle) = delta;
        let editing_same_flow = self.workbench_draft.is_some()
            && origin_flow_id.is_some()
            && self.workbench_selected.as_deref() == origin_flow_id;

        if editing_same_flow {
            let (current, _, paths) = self.context_parts(cx)?;
            if current != base {
                bail!("回复基于旧版本，当前草稿已变更");
            }
            let previous = self.editor_flow(cx)?;
            let before = {
                let mut snapshot = self.workbench_state.clone();
                if let Some(index) = snapshot.workflows.iter().position(|f| f.id == previous.id) {
                    snapshot.workflows[index] = previous.clone();
                }
                snapshot
            };
            let saved_actions = self.workbench_state.custom_actions.clone();
            let mut logs = self.apply_action_deltas(upserts, deletes, window, cx);
            if let Some(mut raw_bundle) = bundle.take()
                && let Err(err) = (|| -> Result<()> {
                    restore_paths(&mut raw_bundle, &paths)?;
                    let proposal: Proposal =
                        serde_json::from_value(raw_bundle).context("无法读取流程草稿")?;
                    let revisions = self.workbench_action_revisions();
                    let (flow, new_actions) = assemble(proposal, &previous, revisions)?;
                    let index = self
                        .workbench_state
                        .workflows
                        .iter()
                        .position(|f| f.id == previous.id)
                        .context("草稿已关闭")?;
                    self.workbench_state.workflows[index] = flow.clone();
                    self.append_custom_actions(new_actions);
                    self.display_draft(&flow, window, cx);
                    logs.push(format!(
                        "更新流程草稿 · {}（{} 步）",
                        flow.name,
                        flow.steps.len()
                    ));
                    Ok(())
                })()
            {
                self.workbench_state.custom_actions = saved_actions;
                return Err(err);
            }
            self.workbench_draft.as_mut().unwrap().epoch += 1;
            let key = self.context_parts(cx)?.0;
            let undo = &mut self.workbench_draft.as_mut().unwrap().undo;
            if undo.len() == 16 {
                undo.remove(0);
            }
            undo.push((before, key));
            return Ok((
                if logs.is_empty() {
                    "流程与动作库没有变更".into()
                } else {
                    logs.join("\n")
                },
                None,
            ));
        }

        // User started in Workbench Home or switched away from the originating flow.
        let mut logs = self.apply_action_deltas(upserts, deletes, window, cx);
        let mut deferred_bundle = None;
        if let Some(mut raw_bundle) = bundle.take() {
            restore_paths(&mut raw_bundle, origin_paths)?;
            let has_target_flow = raw_bundle
                .get("workflow_id")
                .and_then(Value::as_str)
                .is_some();
            if self.workbench_draft.is_none() && (origin_flow_id.is_none() || has_target_flow) {
                let proposal: Proposal =
                    serde_json::from_value(raw_bundle).context("无法读取流程草稿")?;
                let target_flow_id = proposal.workflow_id.clone();
                let revisions = self.workbench_action_revisions();
                if let Some(existing_idx) = target_flow_id.as_deref().and_then(|tid| {
                    self.workbench_state
                        .workflows
                        .iter()
                        .position(|f| f.id == tid)
                }) {
                    let previous = self.workbench_state.workflows[existing_idx].clone();
                    let (flow, new_actions) = assemble(proposal, &previous, revisions)?;
                    let name = flow.name.clone();
                    let steps_len = flow.steps.len();
                    self.append_custom_actions(new_actions);
                    self.workbench_state.workflows[existing_idx] = flow;
                    save_state(&mut self.workbench_state)?;
                    logs.push(format!("已更新流程 · {name}（{steps_len} 步）"));
                } else {
                    let template = Workflow {
                        id: new_id(),
                        ..Default::default()
                    };
                    let (flow, new_actions) = assemble(proposal, &template, revisions)?;
                    let name = flow.name.clone();
                    let steps_len = flow.steps.len();
                    let flow_id = flow.id.clone();
                    self.append_custom_actions(new_actions);
                    self.workbench_state.workflows.push(flow);
                    save_state(&mut self.workbench_state)?;
                    self.workbench_selected = Some(flow_id);
                    logs.push(format!("已新建流程 · {name}（{steps_len} 步）"));
                }
            } else {
                if !logs.is_empty() && self.workbench_draft.is_none() {
                    save_state(&mut self.workbench_state)?;
                }
                deferred_bundle = Some(raw_bundle);
                logs.push("已生成流程草稿（你已切换视图，可在回复卡片点击应用）".into());
            }
        } else if !logs.is_empty() && self.workbench_draft.is_none() {
            save_state(&mut self.workbench_state)?;
        }

        Ok((
            if logs.is_empty() {
                "对话完成，未修改动作与流程".into()
            } else {
                logs.join("\n")
            },
            deferred_bundle,
        ))
    }

    pub(super) fn workbench_apply_staged_bundle(
        &mut self,
        bundle: Value,
        create_new: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<String> {
        let proposal: Proposal =
            serde_json::from_value(bundle).context("无法解析保存的流程草稿")?;
        let revisions = self.workbench_action_revisions();
        if !create_new && self.workbench_draft.is_some() {
            let previous = self.editor_flow(cx)?;
            let before = {
                let mut snapshot = self.workbench_state.clone();
                if let Some(index) = snapshot.workflows.iter().position(|f| f.id == previous.id) {
                    snapshot.workflows[index] = previous.clone();
                }
                snapshot
            };
            let (flow, new_actions) = assemble(proposal, &previous, revisions)?;
            let index = self
                .workbench_state
                .workflows
                .iter()
                .position(|f| f.id == previous.id)
                .context("未找到当前编辑中的流程")?;
            self.workbench_state.workflows[index] = flow.clone();
            self.append_custom_actions(new_actions);
            self.display_draft(&flow, window, cx);
            if let Some(draft) = self.workbench_draft.as_mut() {
                draft.epoch += 1;
            }
            if let Ok((key, _, _)) = self.context_parts(cx)
                && let Some(draft) = self.workbench_draft.as_mut()
            {
                if draft.undo.len() == 16 {
                    draft.undo.remove(0);
                }
                draft.undo.push((before, key));
            }
            return Ok(format!("已应用到当前草稿：{}", flow.name));
        }
        let template = Workflow {
            id: new_id(),
            ..Default::default()
        };
        let (flow, new_actions) = assemble(proposal, &template, revisions)?;
        let new_id = flow.id.clone();
        let name = flow.name.clone();
        self.append_custom_actions(new_actions);
        if self.workbench_draft.is_some() {
            self.workbench_discard_draft();
        }
        self.workbench_state.workflows.push(flow);
        save_state(&mut self.workbench_state)?;
        self.open_workflow(&new_id, window, cx);
        Ok(format!("已新建并打开流程：{name}"))
    }

    pub(super) fn workbench_undo_ai(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.context_parts(cx).ok().map(|v| v.0);
        let Some(session) = self.workbench_draft.as_mut() else {
            return;
        };
        let Some((_, applied)) = session.undo.last() else {
            self.show_toast("没有可撤销的 AI 修改", false, cx);
            return;
        };
        if key.as_ref() != Some(applied) {
            self.show_toast("草稿已有手动修改，保留当前版本", false, cx);
            return;
        }
        let (before, _) = session.undo.pop().unwrap();
        session.epoch += 1;
        self.restore_design(before);
        if let Some(flow) = self
            .workbench_state
            .workflows
            .iter()
            .find(|f| Some(&f.id) == self.workbench_selected.as_ref())
            .cloned()
        {
            self.display_draft(&flow, window, cx);
        }
        if let Ok((key, _, _)) = self.context_parts(cx)
            && let Some(last) = self
                .workbench_draft
                .as_mut()
                .and_then(|s| s.undo.last_mut())
        {
            last.1 = key;
        }
    }
}

fn assemble(
    proposal: Proposal,
    previous: &Workflow,
    revisions: Vec<CustomAction>,
) -> Result<(Workflow, Vec<CustomAction>)> {
    let (flow, additions) = assemble_for_validation(proposal, previous, revisions.clone())?;
    let revisions: Vec<_> = revisions
        .into_iter()
        .chain(additions.iter().cloned())
        .collect();
    for step in &flow.steps {
        let action = resolve_action(step, &revisions)
            .with_context(|| format!("缺少动作或固定修订：{}", step.action_id))?;
        validate_step_parameters(step, action)?;
    }
    validate_workflow(&flow, &revisions.iter().map(|a| a.id.as_str()).collect())?;
    check_bindings(&flow, &revisions)?;
    Ok((flow, additions))
}

pub(super) fn workflow_for_validation(
    draft: &Value,
    actions: &[CustomAction],
) -> Result<(Workflow, Vec<CustomAction>)> {
    let proposal = serde_json::from_value(draft.clone()).context("草稿格式无效")?;
    assemble_for_validation(proposal, &Workflow::default(), actions.to_vec())
}

fn assemble_for_validation(
    proposal: Proposal,
    previous: &Workflow,
    mut revisions: Vec<CustomAction>,
) -> Result<(Workflow, Vec<CustomAction>)> {
    if proposal.steps.len() > 256
        || proposal.actions.len() > 32
        || proposal.runtime_inputs.len() > 64
    {
        bail!("一次修改最多支持 256 个步骤、32 个新动作和 64 项输入");
    }
    let mut additions = Vec::new();
    for new in proposal.actions {
        if revisions.iter().any(|a| a.id == new.id) {
            bail!("动作 {} 已存在，请直接引用或使用新 ID", new.id);
        }
        let mut action = action_manifest_template();
        action.id = new.id;
        action.name = new.name;
        if !new.version.trim().is_empty() {
            action.version = new.version.trim().to_owned();
        }
        action.description = new.description;
        action.inputs = new.inputs;
        action.outputs = new.outputs;
        action.output_labels = new.output_labels;
        let unknown = new
            .required_capabilities
            .iter()
            .filter(|s| !super::is_supported_capability(s))
            .cloned()
            .collect::<Vec<_>>();
        action.required_capabilities = if new.required_capabilities.is_empty() {
            None
        } else {
            Some(new.required_capabilities)
        };
        if unknown.is_empty() {
            if new.source.trim().is_empty() || new.source.len() > ACTION_SOURCE_LIMIT {
                bail!("{} 缺少有效脚本", action.name);
            }
            action.implementation = ActionImplementation::Script { source: new.source };
        } else {
            action.description = format!("缺少宿主能力：{}", unknown.join("、"));
        }
        action.implementation_hash = implementation_digest(&action.code, &action.implementation);
        validate_action(&action)?;
        revisions.push(action.clone());
        additions.push(action);
    }
    let mut flow = previous.clone();
    flow.name = proposal.name;
    flow.requires_files = proposal.file_mode == WorkFilePolicy::Required;
    flow.work_files = Some(proposal.file_mode);
    flow.runtime_inputs = proposal.runtime_inputs;
    flow.edges = proposal.edges;
    let mut unused = previous.steps.iter().collect::<Vec<_>>();
    flow.steps.clear();
    for proposed in proposal.steps {
        let old = unused
            .iter()
            .position(|s| s.action_id == proposed.action_id)
            .map(|idx| unused.remove(idx));
        let mut step = old.cloned().unwrap_or_default();
        if let Some(id) = proposed.id.filter(|s| !s.trim().is_empty()) {
            step.id = id;
        }
        step.action_id = proposed.action_id;
        if let Some(enabled) = proposed.enabled {
            step.enabled = enabled;
        }
        step.parameters = proposed.parameters;
        if proposed.parallelism.is_some() {
            step.parallelism = proposed.parallelism;
        }
        if proposed.x.is_some() {
            step.x = proposed.x;
        }
        if proposed.y.is_some() {
            step.y = proposed.y;
        }
        if let Some(action) = resolve_action(&step, &revisions) {
            step.action_version = action.version.clone();
        }
        flow.steps.push(step);
    }
    Ok((flow, additions))
}

pub(super) fn action_sample_plan(
    action: &CustomAction,
    inputs: &serde_json::Map<String, Value>,
) -> RunPlan {
    let sample = PathBuf::from(r"C:\MusicDesk\Sample\Evening.flac");
    let effect = (|| -> Result<PathBuf> {
        if let Some(reason) = action_block_reason(action) {
            bail!("{}：{}", action.name, reason);
        }
        let step = WorkflowStep {
            action_id: action.id.clone(),
            action_version: action.version.clone(),
            parameters: inputs.clone(),
            ..Default::default()
        };
        if action.implementation == ActionImplementation::DirectorySnapshot {
            return Ok(PathBuf::from(
                inputs
                    .get("directory")
                    .and_then(Value::as_str)
                    .context("请选择目录")?,
            ));
        }
        let resolved = resolve_step(&step, action, &Default::default())?;
        if matches!(
            action.implementation,
            ActionImplementation::RunProgram | ActionImplementation::PowerOperation
        ) {
            return system_actions::prepare(&action.implementation, &resolved, &Default::default())
                .map(|command| PathBuf::from(command.preview()));
        }
        let metadata = crate::library::TrackMetadata {
            title: "Evening".into(),
            artist: "示例歌手".into(),
            album: "示例专辑".into(),
            ..Default::default()
        };
        if matches!(action.implementation, ActionImplementation::Script { .. }) {
            return run_script_instruction(
                action,
                &resolved,
                &Default::default(),
                &sample,
                &metadata,
                180,
                4096,
            )
            .map(|p| p.0);
        }
        crate::workbench_actions::run(
            &crate::workbench_actions::StepContext {
                current: &sample,
                step: &resolved,
                metadata: &metadata,
                duration_seconds: 180,
                size_bytes: 4096,
            },
            &action.implementation,
        )
        .map(|p| p.target)
    })();
    let row = match effect {
        Ok(target) => PreviewRow::success(sample, Some(target)),
        Err(error) => PreviewRow::failure(sample, format!("{error:#}")),
    };
    RunPlan::sample(row)
}

#[cfg(test)]
mod tests {
    use super::{
        Proposal, WorkbenchState, Workflow, assemble, redact, resolve_action, resolve_step,
        restore_paths,
    };
    use serde_json::json;

    #[test]
    fn private_paths_roundtrip_and_unknown_placeholders_fail() {
        let original = json!({"inputs":["D:\\Personal\\Artist", "D:\\Personal\\Artist"]});
        let mut safe = original.clone();
        let mut paths = Vec::new();
        redact(&mut safe, &mut paths);
        assert!(!safe.to_string().contains("Personal"));
        assert_eq!(paths.len(), 1);
        restore_paths(&mut safe, &paths).unwrap();
        assert_eq!(safe, original);
        assert!(restore_paths(&mut json!("{{local_path_7}}"), &paths).is_err());
    }

    #[test]
    fn typed_dialog_input_reaches_ai_script_without_string_coercion() {
        let flag = json!({"id":"enabled","label":"启用","kind":"boolean","required":true,"default_value":null});
        let proposal:Proposal=serde_json::from_value(json!({"name":"复制","file_mode":"required","runtime_inputs":[flag.clone()],"actions":[{"id":"local.copy","name":"复制","inputs":[flag],"source":"function run(){return {kind:'skip'}}","required_capabilities":["skip"]}],"steps":[{"action_id":"local.copy","parameters":{"enabled":{"$input":"enabled"}}}]})).unwrap();
        let (flow, added) = assemble(
            proposal,
            &Workflow::default(),
            WorkbenchState::default().revisions(),
        )
        .unwrap();
        let step = &flow.steps[0];
        let action = resolve_action(step, &added).unwrap();
        let actual =
            resolve_step(step, action, json!({"enabled":false}).as_object().unwrap()).unwrap();
        assert_eq!(actual.parameters["enabled"], json!(false));
        assert!(
            resolve_step(
                step,
                action,
                json!({"enabled":"false"}).as_object().unwrap()
            )
            .is_err()
        );
    }

    #[test]
    fn proposal_step_coordinates_survive_assemble() {
        let proposal: Proposal = serde_json::from_value(json!({
            "name": "自由拖拽坐标保留",
            "file_mode": "required",
            "actions": [{
                "id": "user.drag_node",
                "name": "拖拽节点",
                "source": "function run(){return {kind:'skip'}}",
                "required_capabilities": ["skip"]
            }],
            "steps": [{
                "id": "step_a",
                "action_id": "user.drag_node",
                "x": 420,
                "y": 180
            }]
        }))
        .unwrap();
        let (flow, _) = assemble(
            proposal,
            &Workflow::default(),
            WorkbenchState::default().revisions(),
        )
        .unwrap();
        assert_eq!(flow.steps[0].x, Some(420));
        assert_eq!(flow.steps[0].y, Some(180));
    }
}
