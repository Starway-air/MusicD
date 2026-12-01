use super::{
    ActionImplementation, CustomAction, WorkbenchState, WorkflowBundle, builtin_action_definition,
    builtin_action_ids, current_builtin_definition, is_builtin_action_id, resolve_action,
    state_path,
};
use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::de::DeserializeOwned;
use std::{fs, io::ErrorKind, path::Path};

impl WorkbenchState {
    pub(crate) fn flow_import_conflicts(&self, bundle: &WorkflowBundle) -> Vec<String> {
        bundle
            .workflows
            .iter()
            .filter_map(|incoming| {
                let current = self
                    .workflows
                    .iter()
                    .find(|current| current.id == incoming.id)?;
                let mut same_content = incoming.clone();
                same_content.version.clone_from(&current.version);
                crate::import_version::requires_override(
                    &incoming.version,
                    &current.version,
                    &same_content != current,
                )
                .then(|| {
                    format!(
                        "流程「{}」 {} → {}",
                        current.name, current.version, incoming.version
                    )
                })
            })
            .chain(
                bundle
                    .custom_actions
                    .iter()
                    .filter_map(|action| self.action_import_conflict(action)),
            )
            .collect()
    }

    pub(crate) fn install_imported_bundle(
        &mut self,
        bundle: WorkflowBundle,
        force: bool,
    ) -> Result<()> {
        bundle.validate()?;
        let conflicts = self.flow_import_conflicts(&bundle);
        if !force && !conflicts.is_empty() {
            bail!("{}，需要确认覆盖", conflicts.join("；"));
        }
        let mut package_heads = std::collections::HashMap::<String, String>::new();
        for action in &bundle.custom_actions {
            let version = package_heads
                .entry(action.id.clone())
                .or_insert_with(|| action.version.clone());
            if !crate::import_version::requires_override(&action.version, version, true) {
                version.clone_from(&action.version);
            }
        }
        for action in bundle.custom_actions {
            if package_heads.get(&action.id) == Some(&action.version) {
                self.install_imported_action(action, force)?;
            } else {
                let pinned = self.revisions().into_iter().find(|installed| {
                    installed.id == action.id && installed.version == action.version
                });
                if pinned
                    .as_ref()
                    .is_some_and(|installed| installed != &action)
                {
                    self.action_history.retain(|installed| {
                        installed.id != action.id || installed.version != action.version
                    });
                    if let Some(index) = self.custom_actions.iter().position(|installed| {
                        installed.id == action.id && installed.version == action.version
                    }) {
                        self.custom_actions.remove(index);
                    }
                    self.action_history.push(action);
                } else {
                    self.install_revision(action, false)?;
                }
            }
        }
        for flow in bundle.workflows {
            if let Some(current) = self
                .workflows
                .iter_mut()
                .find(|current| current.id == flow.id)
            {
                let mut comparable = flow.clone();
                comparable.version.clone_from(&current.version);
                if comparable != *current
                    || !crate::import_version::requires_override(
                        &flow.version,
                        &current.version,
                        true,
                    )
                {
                    *current = flow;
                }
            } else {
                self.workflows.push(flow);
            }
        }
        Ok(())
    }

    pub(crate) fn action_import_conflict(&self, incoming: &CustomAction) -> Option<String> {
        let revisions = self.revisions();
        let head = revisions
            .iter()
            .find(|installed| installed.id == incoming.id)?;
        let pinned_conflict = revisions.iter().any(|installed| {
            installed.id == incoming.id
                && installed.version == incoming.version
                && installed != incoming
        });
        let mut same_content = incoming.clone();
        same_content.version.clone_from(&head.version);
        (pinned_conflict
            || crate::import_version::requires_override(
                &incoming.version,
                &head.version,
                &same_content != head,
            ))
        .then(|| {
            format!(
                "动作「{}」 {} → {}",
                incoming.name, head.version, incoming.version
            )
        })
    }

    pub(crate) fn install_imported_action(
        &mut self,
        action: CustomAction,
        force: bool,
    ) -> Result<()> {
        if let Some(conflict) = self.action_import_conflict(&action)
            && !force
        {
            bail!("{conflict}，需要确认覆盖");
        }
        if let Some(head) = self.custom_actions.iter().find(|head| head.id == action.id) {
            if head == &action {
                return Ok(());
            }
            let mut comparable = action.clone();
            comparable.version.clone_from(&head.version);
            if !force
                && &comparable == head
                && crate::import_version::requires_override(&action.version, &head.version, true)
            {
                return self.install_revision(action, false);
            }
        }
        for actions in [&mut self.custom_actions, &mut self.action_history] {
            if let Some(index) = actions
                .iter()
                .position(|old| old.id == action.id && old.version == action.version)
            {
                actions.remove(index);
            }
        }
        if let Some(head) = self
            .custom_actions
            .iter_mut()
            .find(|head| head.id == action.id)
        {
            self.action_history.push(std::mem::replace(head, action));
        } else {
            self.custom_actions.push(action);
        }
        Ok(())
    }

    pub(crate) fn revisions(&self) -> Vec<CustomAction> {
        let mut actions = self.custom_actions.clone();
        for default in builtin_action_ids()
            .into_iter()
            .filter_map(current_builtin_definition)
        {
            if !actions.iter().any(|action| action.id == default.id) {
                actions.push(default);
            }
        }
        actions.extend(self.action_history.iter().cloned());
        for default in builtin_action_ids()
            .into_iter()
            .filter_map(builtin_action_definition)
        {
            if !actions
                .iter()
                .any(|action| action.id == default.id && action.version == default.version)
            {
                actions.push(default);
            }
        }
        actions
    }

    pub(crate) fn install_revision(&mut self, action: CustomAction, promote: bool) -> Result<()> {
        if let Some(existing) = self
            .revisions()
            .iter()
            .find(|existing| existing.id == action.id && existing.version == action.version)
        {
            if existing != &action {
                bail!("动作 {} 的修订 {} 内容冲突", action.id, action.version);
            }
            return Ok(());
        }
        if let Some(head) = self
            .custom_actions
            .iter_mut()
            .find(|head| head.id == action.id)
        {
            if promote {
                self.action_history.push(std::mem::replace(head, action));
            } else {
                self.action_history.push(action);
            }
        } else if !promote && builtin_action_definition(&action.id).is_some() {
            self.action_history.push(action);
        } else {
            self.custom_actions.push(action);
        }
        Ok(())
    }

    fn upgrade_legacy_definitions(&mut self) {
        // Drop stale non-script snapshots of built-in actions (for example older persisted
        // `Unsupported` entries for `musicdesk.run_program` / `musicdesk.shutdown`, or older
        // schemas using removed InputKind variants) so built-in definitions always stay current.
        self.custom_actions.retain(|action| {
            if !is_builtin_action_id(&action.id) {
                return true;
            }
            if matches!(action.implementation, ActionImplementation::Script { .. }) {
                return true;
            }
            let Some(factory) = current_builtin_definition(&action.id) else {
                return true;
            };
            if matches!(action.implementation, ActionImplementation::Unsupported)
                && !matches!(factory.implementation, ActionImplementation::Unsupported)
            {
                return false;
            }
            // If it's a built-in native action stored in custom_actions without user script
            // overrides, let the current built-in definition take precedence unless user
            // explicitly customized metadata (like group/name/description) on a valid impl.
            let has_legacy_kinds = action.inputs.iter().any(|i| i.kind != i.kind.canonical())
                || action.outputs.iter().any(|o| o.kind != o.kind.canonical());
            !has_legacy_kinds
        });
        for action in &mut self.custom_actions {
            canonicalize_action_kinds(action);
        }
        for action in &mut self.action_history {
            if is_builtin_action_id(&action.id)
                && matches!(action.implementation, ActionImplementation::Unsupported)
                && let Some(factory) = current_builtin_definition(&action.id)
                && !matches!(factory.implementation, ActionImplementation::Unsupported)
            {
                *action = factory;
            } else {
                canonicalize_action_kinds(action);
            }
        }
        for flow in &mut self.workflows {
            for input in &mut flow.runtime_inputs {
                input.kind = input.kind.canonical();
            }
        }
    }

    fn pin_unversioned(&mut self) {
        let revisions = self.revisions();
        for step in self.workflows.iter_mut().flat_map(|flow| &mut flow.steps) {
            if step.action_version.is_empty()
                && let Some(action) = resolve_action(step, &revisions)
            {
                step.action_version = action.version.clone();
            }
        }
    }
}

fn canonicalize_action_kinds(action: &mut CustomAction) {
    for input in &mut action.inputs {
        input.kind = input.kind.canonical();
    }
    for output in &mut action.outputs {
        output.kind = output.kind.canonical();
    }
}

fn legacy_json<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    match fs::read(path) {
        Ok(bytes) => {
            Ok(Some(serde_json::from_slice(&bytes).with_context(|| {
                format!("请恢复损坏的旧文件 {}", path.display())
            })?))
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("读取 {}", path.display())),
    }
}

fn open(path: &Path) -> Result<Connection> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let db = Connection::open(path.with_file_name("workbench.sqlite3"))?;
    db.execute_batch("CREATE TABLE IF NOT EXISTS workspace (id INTEGER PRIMARY KEY CHECK(id=1), generation INTEGER NOT NULL, document BLOB NOT NULL)")?;
    Ok(db)
}

fn load(path: &Path) -> Result<WorkbenchState> {
    let mut db = open(path)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let saved = tx
        .query_row(
            "SELECT generation, document FROM workspace WHERE id=1",
            [],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, Vec<u8>>(1)?)),
        )
        .optional()?;
    if let Some((generation, document)) = saved {
        let mut state: WorkbenchState = serde_json::from_slice(&document)?;
        state.generation = generation;
        state.upgrade_legacy_definitions();
        return Ok(state);
    }
    let mut state: WorkbenchState = legacy_json(path)?.unwrap_or_default();
    if let Some(actions) = legacy_json(&path.with_file_name("actions.json"))? {
        state.custom_actions = actions;
    }
    for step in state.workflows.iter_mut().flat_map(|flow| &mut flow.steps) {
        if step.action_version.is_empty()
            && !state
                .custom_actions
                .iter()
                .any(|action| action.id == step.action_id)
            && let Some(factory) = builtin_action_definition(&step.action_id)
        {
            step.action_version = factory.version;
        }
    }
    state.upgrade_legacy_definitions();
    state.pin_unversioned();
    tx.execute(
        "INSERT INTO workspace VALUES (1,1,?1)",
        [serde_json::to_vec(&state)?],
    )?;
    tx.commit()?;
    state.generation = 1;
    Ok(state)
}

pub fn load_state() -> WorkbenchState {
    load(&state_path()).unwrap_or_else(|error| WorkbenchState {
        storage_error: Some(format!("{error:#}")),
        ..Default::default()
    })
}

fn save(path: &Path, state: &mut WorkbenchState) -> Result<()> {
    if let Some(error) = &state.storage_error {
        bail!("工作台读取失败，保留原数据：{error}");
    }
    let mut db = open(path)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut saved = state.clone();
    saved.pin_unversioned();
    if tx.execute(
        "UPDATE workspace SET document=?1, generation=generation+1 WHERE id=1 AND generation=?2",
        params![serde_json::to_vec(&saved)?, state.generation],
    )? != 1
    {
        bail!("工作台已被其他实例修改，请重新打开后合并更改");
    }
    tx.commit()?;
    saved.generation += 1;
    *state = saved;
    Ok(())
}

pub fn save_state(state: &mut WorkbenchState) -> Result<()> {
    save(&state_path(), state)
}

#[cfg(test)]
pub(crate) fn load_state_at(path: &Path) -> Result<WorkbenchState> {
    load(path)
}

#[cfg(test)]
pub(crate) fn save_state_at(path: &Path, state: &mut WorkbenchState) -> Result<()> {
    save(path, state)
}

#[cfg(test)]
mod tests {
    use super::{builtin_action_definition, fs, load, save};
    use crate::workbench::{
        CustomAction, WorkbenchState, Workflow, WorkflowBundle, WorkflowStep, new_id,
        resolve_action,
    };
    use std::path::PathBuf;

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("musicdesk-store-{}", new_id()));
            fs::create_dir(&root).unwrap();
            Self(root)
        }
        fn path(&self) -> PathBuf {
            self.0.join("workbench.json")
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            for name in ["workbench.json", "actions.json", "workbench.sqlite3"] {
                let _ = fs::remove_file(self.0.join(name));
            }
            let _ = fs::remove_dir(&self.0);
        }
    }

    fn action() -> CustomAction {
        CustomAction {
            id: "user.organize".into(),
            ..builtin_action_definition("musicdesk.copy_file").unwrap()
        }
    }

    #[test]
    fn migrate_pin_then_save_action_and_flow_without_stale_overwrite() {
        let fixture = Fixture::new();
        let original = action();
        let flow = Workflow {
            steps: vec![WorkflowStep {
                action_id: original.id.clone(),
                ..Default::default()
            }],
            ..Default::default()
        };
        fs::write(
            fixture.path(),
            serde_json::to_vec(&WorkbenchState {
                workflows: vec![flow],
                ..Default::default()
            })
            .unwrap(),
        )
        .unwrap();
        fs::write(
            fixture.0.join("actions.json"),
            serde_json::to_vec(&[&original]).unwrap(),
        )
        .unwrap();
        let mut first = load(&fixture.path()).unwrap();
        let mut stale = load(&fixture.path()).unwrap();
        let step = first.workflows[0].steps[0].clone();
        assert_eq!(step.action_version, original.version);
        let mut changed = original.clone();
        changed.version = "revision-2".into();
        changed.name = "新名称".into();
        first.install_revision(changed.clone(), true).unwrap();
        first.workflows[0].steps.push(WorkflowStep {
            id: new_id(),
            action_version: changed.version.clone(),
            ..step.clone()
        });
        save(&fixture.path(), &mut first).unwrap();
        stale.workflows.clear();
        assert!(save(&fixture.path(), &mut stale).is_err());
        let reloaded = load(&fixture.path()).unwrap();
        assert_eq!(resolve_action(&step, &reloaded.revisions()), Some(&changed));
        let exported =
            WorkflowBundle::from_workflow(&reloaded.workflows[0], &reloaded.revisions()).unwrap();
        assert_eq!(exported.custom_actions, vec![changed]);
        assert_eq!(
            WorkflowBundle::decode(&exported.encode().unwrap()).unwrap(),
            exported
        );
        assert!(fixture.path().exists());
    }

    #[test]
    fn damaged_legacy_library_can_be_repaired_and_migration_retried() {
        let fixture = Fixture::new();
        let legacy = fixture.0.join("actions.json");
        fs::write(&legacy, b"partial json").unwrap();
        assert!(
            load(&fixture.path())
                .unwrap_err()
                .to_string()
                .contains("actions.json")
        );
        fs::write(&legacy, serde_json::to_vec(&[action()]).unwrap()).unwrap();
        let state = load(&fixture.path()).unwrap();
        assert_eq!(state.custom_actions, vec![action()]);
    }

    #[test]
    fn database_error_leaves_both_workflow_and_action_unchanged() {
        let fixture = Fixture::new();
        let mut modified = load(&fixture.path()).unwrap();
        let saved = modified.clone();
        modified.custom_actions.push(action());
        modified.workflows.push(Workflow::default());
        super::open(&fixture.path()).unwrap().execute_batch("CREATE TRIGGER fail_update BEFORE UPDATE ON workspace BEGIN SELECT RAISE(ABORT,'test write failure'); END").unwrap();
        assert!(save(&fixture.path(), &mut modified).is_err());
        assert_eq!(modified.generation, saved.generation);
        assert_eq!(load(&fixture.path()).unwrap(), saved);
    }

    #[test]
    fn factory_script_capabilities_survive_export_and_reject_undeclared_operations() {
        let action = super::current_builtin_definition("musicdesk.copy_file").unwrap();
        assert!(matches!(
            &action.implementation,
            crate::workbench::ActionImplementation::Copy { .. }
        ));
        let exported = crate::workbench::encode_action_package(&action).unwrap();
        assert_eq!(
            crate::workbench::decode_action_package(&exported).unwrap(),
            action
        );
        assert!(crate::workbench::check_capability(&action, "copy").is_ok());
        assert!(crate::workbench::check_capability(&action, "move").is_err());
    }

    #[test]
    fn stale_unsupported_system_builtins_and_legacy_kinds_upgrade_on_load() {
        let fixture = Fixture::new();
        let mut stale_run = builtin_action_definition("musicdesk.run_program").unwrap();
        stale_run.implementation = crate::workbench::ActionImplementation::Unsupported;
        let mut stale_shutdown = builtin_action_definition("musicdesk.shutdown").unwrap();
        stale_shutdown.implementation = crate::workbench::ActionImplementation::Unsupported;
        let mut legacy_custom = action();
        legacy_custom.inputs.push(crate::workbench::ActionInput {
            id: "tracks".into(),
            label: "曲目".into(),
            kind: crate::workbench::InputKind::TrackList,
            required: false,
            advanced: true,
            default_value: Some("[]".into()),
            placeholder: None,
            choices: Vec::new(),
            validation: None,
        });
        fs::write(
            fixture.path(),
            serde_json::to_vec(&WorkbenchState {
                custom_actions: vec![stale_run, stale_shutdown, legacy_custom],
                ..Default::default()
            })
            .unwrap(),
        )
        .unwrap();
        let loaded = load(&fixture.path()).unwrap();
        let items = loaded.action_library_items();
        let run_prog = items
            .iter()
            .find(|a| a.id == "musicdesk.run_program")
            .unwrap();
        let shutdown = items.iter().find(|a| a.id == "musicdesk.shutdown").unwrap();
        assert_eq!(
            run_prog.implementation,
            crate::workbench::ActionImplementation::RunProgram
        );
        assert_eq!(
            shutdown.implementation,
            crate::workbench::ActionImplementation::PowerOperation
        );
        assert!(run_prog.inputs.iter().any(|input| input.advanced));
        assert!(shutdown.inputs.iter().any(|input| input.advanced));
        let migrated_custom = items.iter().find(|a| a.id == "user.organize").unwrap();
        assert_eq!(
            migrated_custom.inputs.last().unwrap().kind,
            crate::workbench::InputKind::Json
        );
        assert!(migrated_custom.inputs.last().unwrap().advanced);
    }
}
