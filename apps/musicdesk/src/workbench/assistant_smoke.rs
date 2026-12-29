use super::{ModelProfile, MusicDesk};
use anyhow::{Context as _, Result, ensure};
use gpui::{prelude::*, *};
use std::{path::Path, time::Duration};

impl MusicDesk {
    pub(crate) fn start_ai_acceptance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = std::env::var_os("MUSICDESK_TEST_DATA_DIR").map(std::path::PathBuf::from)
        else {
            return;
        };
        let Ok(port) = std::env::var("MUSICDESK_AI_TEST_PORT")
            .unwrap_or_default()
            .parse::<u16>()
        else {
            return;
        };
        let profile = ModelProfile {
            id: "isolated-ui".into(),
            name: "兼容服务夹具".into(),
            endpoint: format!("http://127.0.0.1:{port}/v1"),
            model: "musicdesk-fixture".into(),
        };
        self.workbench_ai.edit(Some(&profile), window, cx);
        let saved = self.ai_save_profile(window, cx);
        if let Err(error) = saved {
            let _ = std::fs::write(
                root.join("ai-result.json"),
                serde_json::json!({"success":false,"error":error.to_string()}).to_string(),
            );
            return;
        }
        self.ai_probe(cx);
        let source = root.join("inputs").join("private-test-recording.wav");
        self.workbench_state.assets = vec![source, root.join("inputs/unselected-recording.wav")];
        self.workbench_add_flow(window, cx);
        self.workbench_chat_open = true;
        cx.spawn_in(window,async move|view,cx|{
            let mut stage=0u8;
            let mut result=Err(anyhow::anyhow!("等待兼容服务或运行结果超时"));
            for _ in 0..600 {
                cx.background_executor().timer(Duration::from_millis(100)).await;
                match view.update_in(cx,|this,window,cx|this.ai_acceptance_step(&root,stage,window,cx)) {
                    Ok(Ok(9))=>{result=Ok(());break;},
                    Ok(Ok(next))=>stage=next,
                    Ok(Err(err))|Err(err)=>{result=Err(err);break;}
                }
            }
            let report=serde_json::json!({"success":result.is_ok(),"stage":stage,"error":result.err().map(|err|format!("{err:#}"))});
            let _=std::fs::write(root.join("ai-result.json"),report.to_string());
        }).detach();
    }

    fn ai_acceptance_step(
        &mut self,
        root: &Path,
        stage: u8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<u8> {
        let thread = self.ai_thread();
        let last = self
            .workbench_ai
            .turns
            .get(&thread)
            .and_then(|turns| turns.last())
            .map(|turn| turn.text.clone())
            .unwrap_or_default();
        let set_prompt =
            |this: &mut Self, text: &str, window: &mut Window, cx: &mut Context<Self>| {
                this.workbench_ai
                    .prompt
                    .update(cx, |input, cx| input.set_value(text.to_owned(), window, cx));
                this.send_workbench_prompt(window, cx);
            };
        match stage {
            0 => {
                if self.workbench_ai.probe.is_some() {
                    return Ok(stage);
                }
                ensure!(
                    self.settings_status.contains("连接成功"),
                    "测试连接失败：{}",
                    self.settings_status
                );
                set_prompt(
                    self,
                    "按歌手归档，空值放到未知歌手，运行时选择目录",
                    window,
                    cx,
                );
                Ok(1)
            }
            1..=4 if self.workbench_ai.chat.is_some() => Ok(stage),
            1 => {
                ensure!(
                    self.workbench_name_input.read(cx).value() == "按歌手归档",
                    "创建失败：{last}"
                );
                set_prompt(self, "改成按专辑归档", window, cx);
                Ok(2)
            }
            2 => {
                ensure!(
                    self.workbench_name_input.read(cx).value() == "按专辑归档",
                    "修改失败：{last}"
                );
                self.workbench_undo_ai(window, cx);
                ensure!(
                    self.workbench_name_input.read(cx).value() == "按歌手归档",
                    "撤销没有恢复动作和流程"
                );
                set_prompt(self, "慢回复用于验证", window, cx);
                self.workbench_name_input
                    .update(cx, |input, cx| input.set_value("手动编辑", window, cx));
                Ok(3)
            }
            3 => {
                ensure!(
                    self.workbench_name_input.read(cx).value() == "手动编辑"
                        && last.contains("旧版本"),
                    "过期回复未正确识别：{last}"
                );
                set_prompt(self, "测试断流", window, cx);
                Ok(4)
            }
            4 => {
                ensure!(
                    self.workbench_name_input.read(cx).value() == "手动编辑"
                        && self.workbench_ai.prompt.read(cx).value() == "测试断流",
                    "连接中断改变草稿或清除了重试内容"
                );
                set_prompt(self, "测试取消", window, cx);
                Ok(5)
            }
            5 => {
                ensure!(self.workbench_ai.chat.is_some(), "取消前请求已结束：{last}");
                self.cancel_workbench_ai(cx);
                self.workbench_name_input
                    .update(cx, |input, cx| input.set_value("按歌手归档", window, cx));
                self.stage_editor(cx)?;
                ensure!(self.workbench_commit_draft(cx), "草稿保存失败");
                self.workbench_return_home(cx);
                self.replace_workbench_state(crate::workbench::load_state());
                let id = self
                    .workbench_state
                    .workflows
                    .iter()
                    .find(|flow| flow.name == "按歌手归档")
                    .context("重新读取后没有找到流程")?
                    .id
                    .clone();
                self.workbench_selected_assets.clear();
                self.workbench_prepare_run(&id, window, cx);
                ensure!(
                    self.workbench_run_dialog.is_none(),
                    "空选时打开了需要文件的流程"
                );
                self.workbench_selected_assets
                    .insert(root.join("inputs/private-test-recording.wav"));
                self.workbench_prepare_run(&id, window, cx);
                let fields = &self
                    .workbench_run_dialog
                    .as_ref()
                    .context("运行对话框未打开")?
                    .fields;
                fields
                    .get("archive_root")
                    .context("运行表单缺少目录字段")?
                    .update(cx, |input, cx| {
                        input.set_value(
                            root.join("archive").to_string_lossy().into_owned(),
                            window,
                            cx,
                        )
                    });
                self.workbench_preview_run(cx);
                Ok(6)
            }
            6 => {
                let dialog = self
                    .workbench_run_dialog
                    .as_ref()
                    .context("运行对话框已关闭")?;
                if dialog.busy {
                    return Ok(stage);
                }
                ensure!(
                    dialog.error.is_none() && dialog.plan.is_some(),
                    "没有可执行的预览：{:?}",
                    dialog.error
                );
                let plan = dialog.plan.as_ref().unwrap();
                ensure!(
                    plan.rows.len() == 1
                        && plan.rows[0].source == root.join("inputs/private-test-recording.wav"),
                    "预览超出本次选中的文件"
                );
                ensure!(
                    plan.executable(),
                    "规划阻塞：{:?}",
                    plan.rows
                        .iter()
                        .map(|row| (&row.source, &row.error))
                        .collect::<Vec<_>>()
                );
                ensure!(!root.join("archive").exists(), "预览写入了文件");
                self.workbench_execute_from_dialog(window, cx);
                Ok(7)
            }
            7 if self.workbench_busy => Ok(stage),
            7 => {
                ensure!(
                    self.workbench_run_dialog
                        .as_ref()
                        .and_then(|dialog| dialog.error.as_ref())
                        .is_none(),
                    "运行对话框报告执行错误"
                );
                let original = std::fs::read(root.join("inputs/private-test-recording.wav"))?;
                let copy = std::fs::read(root.join("archive/未知歌手/private-test-recording.wav"))
                    .context("归档目录缺少预期的音频副本")?;
                ensure!(copy == original, "输出音频与原件内容不同");
                Ok(9)
            }
            _ => anyhow::bail!("未知的验收阶段 {stage}"),
        }
    }
}
