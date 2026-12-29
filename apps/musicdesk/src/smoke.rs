//! Offline, debug-only UI fixture. Uses an isolated settings directory and no API key.
use crate::*;
use gpui::{Render, ScrollHandle, div, rgb};
use gpui_component::input::TextInput;
use gpui_component::scroll::ScrollableElement;

/// Use the app's own DPI context, so that rounding in an external observer
/// cannot mask a clipped client edge or a gap next to the taskbar.
#[cfg(windows)]
pub(crate) fn record_window_geometry(window: &Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::{
        Foundation::{HWND, POINT, RECT},
        Graphics::{
            Dwm::{DWMWA_SYSTEMBACKDROP_TYPE, DwmGetWindowAttribute},
            Gdi::{
                ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO,
                MonitorFromWindow,
            },
        },
        UI::WindowsAndMessaging::{GetClientRect, IsZoomed},
    };
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*ENABLED.get_or_init(|| std::env::var_os("MUSICDESK_TEST_WINDOW_PROBE").is_some()) {
        return;
    }
    let Ok(RawWindowHandle::Win32(handle)) =
        HasWindowHandle::window_handle(window).map(|handle| handle.as_raw())
    else {
        return;
    };
    let hwnd = handle.hwnd.get() as HWND;
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let mut client = RECT::default();
    let mut origin = POINT::default();
    let mut backdrop = -1_i32;
    // All queries are read-only. The window and buffers live through the calls.
    let zoomed = unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if GetMonitorInfoW(monitor, &mut info) == 0
            || GetClientRect(hwnd, &mut client) == 0
            || ClientToScreen(hwnd, &mut origin) == 0
        {
            return;
        }
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE as u32,
            (&raw mut backdrop).cast(),
            size_of::<i32>() as u32,
        );
        IsZoomed(hwnd) != 0
    };
    let edges = |r: RECT| [r.left, r.top, r.right, r.bottom];
    let client = [
        origin.x,
        origin.y,
        origin.x + client.right,
        origin.y + client.bottom,
    ];
    let work = edges(info.rcWork);
    let monitor = edges(info.rcMonitor);
    let snapshot = (zoomed, client, work, monitor, backdrop);
    type Geometry = (bool, [i32; 4], [i32; 4], [i32; 4], i32);
    thread_local! {
        static LAST: std::cell::Cell<Option<Geometry>> = const { std::cell::Cell::new(None) };
    }
    if LAST.replace(Some(snapshot)) != Some(snapshot) {
        eprintln!(
            "window zoomed={zoomed} client={client:?} work={work:?} monitor={monitor:?} backdrop={backdrop}"
        );
    }
}

struct InputScrollProbe {
    fields: [Entity<crate::WrappedInputState>; 4],
    scrollers: [ScrollHandle; 4],
}

impl Render for InputScrollProbe {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let names = [
            "Single line",
            "AutoGrow fits",
            "Fixed overflow",
            "AutoGrow overflow",
        ];
        div()
            .size_full()
            .bg(rgb(0xf4f4f4))
            .text_color(rgb(0x111111))
            .p_4()
            .flex()
            .gap_4()
            .children(
                self.fields
                    .iter()
                    .zip(&self.scrollers)
                    .zip(names)
                    .enumerate()
                    .map(|(index, ((field, scroller), name))| {
                        let input = TextInput::new(field).w_full();
                        div()
                            .id(("wheel-probe", index))
                            .relative()
                            .w(px(160.))
                            .h(px(152.))
                            .flex_none()
                            .track_scroll(scroller)
                            .overflow_y_scrollbar()
                            .child(div().h(px(26.)).child(name))
                            .child(
                                div()
                                    .relative()
                                    .w_full()
                                    .children(ui::layout_probe(format!("wheel-input-{index}")))
                                    .child(if index == 2 { input.h(px(88.)) } else { input }),
                            )
                            .child(div().h(px(240.)).bg(rgb(0xdce5f5)).child("Outer content"))
                    }),
            )
    }
}

pub(crate) fn input_scroll_probe(cx: &mut App) {
    let scrollers: [ScrollHandle; 4] = std::array::from_fn(|_| ScrollHandle::new());
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(820.), px(320.)),
                cx,
            ))),
            titlebar: Some(gpui::TitlebarOptions {
                title: Some("MusicDesk Input Scroll Probe".into()),
                ..Default::default()
            }),
            ..Default::default()
        },
        |window, cx| {
            let short = ui::wrapped_input(window, cx, 1, 2, "Search");
            let fitted = ui::wrapped_input(window, cx, 1, 2, "Short text");
            let fixture = (0..40)
                .map(|index| format!("Line {index}"))
                .collect::<Vec<_>>()
                .join("\n");
            let fixed = ui::wrapped_input(window, cx, 4, 4, "Fixed overflow");
            fixed.update(cx, |state, cx| state.set_value(fixture.clone(), window, cx));
            let growing = ui::wrapped_input(window, cx, 1, 12, "AutoGrow overflow");
            growing.update(cx, |state, cx| state.set_value(fixture, window, cx));
            let view = cx.new(|_| InputScrollProbe {
                fields: [short, fitted, fixed, growing],
                scrollers,
            });
            cx.new(|cx| gpui_component::Root::new(view, window, cx))
        },
    )
    .detach();
}

impl MusicDesk {
    pub(crate) fn seed_ui_fixture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(directory) =
            std::env::var_os("MUSICDESK_TEST_DATA_DIR").map(std::path::PathBuf::from)
        else {
            return;
        };
        if let Ok(value) = std::env::var("MUSICDESK_TEST_SIDEBAR_WIDTH")
            && let Ok(width) = value.parse::<f32>()
        {
            self.settings.sidebar_width = width;
        }
        if std::env::var("MUSICDESK_TEST_PAGE").is_ok_and(|page| {
            page.starts_with("workbench")
                || matches!(
                    page.as_str(),
                    "library-folders-dialog"
                        | "library-folders-collapsed"
                        | "match-report"
                        | "queue"
                        | "unconfirmed"
                )
        }) {
            self.settings.animations_enabled = false;
            ui::set_animations_enabled(false);
        }
        #[cfg(target_os = "windows")]
        if !crate::profile::enabled() {
            let dialog = match std::env::var("MUSICDESK_TEST_PAGE").as_deref() {
                Ok("library-folders-scroll") => Some("library-folders"),
                Ok("workbench-folders-dialog") => Some("workbench-folders"),
                Ok("match-report-long") => Some("match-report"),
                _ => None,
            };
            if let Some(dialog) = dialog {
                probe_dialog_scroll(window, cx, dialog);
            }
        }
        if std::env::var("MUSICDESK_TEST_PAGE").as_deref() == Ok("update-transfer") {
            self.probe_update_transfer(directory, cx);
            return;
        }
        if let Ok(page) = std::env::var("MUSICDESK_TEST_PAGE")
            && self.seed_package_dialog_fixture(&page, window, cx)
        {
            return;
        }
        if std::env::var("MUSICDESK_TEST_PAGE").as_deref() == Ok("audition-playback") {
            self.probe_audition_playback(directory, cx);
            return;
        }
        let directory = directory.join("tracks");
        let _ = std::fs::create_dir_all(&directory);
        self.settings.library_directory = Some(directory.clone());
        let mut tracks = Vec::new();
        let mixed_files = std::env::var("MUSICDESK_TEST_PAGE").as_deref() == Ok("workbench-mixed");
        for index in 0..160 {
            let mut song = Song {
                provider_id: "chksz",
                platform: ["netease", "qq", "kugou"][index % 3],
                source_name: ["网易云音乐", "QQ 音乐", "酷狗音乐"][index % 3],
                id: index.to_string(),
                title: format!(
                    "夜航 · 测试曲目 {index:03}{}",
                    if index == 0 {
                        " · 一首需要两行显示且不会挤掉歌手与专辑的很长的歌曲名称"
                    } else {
                        ""
                    }
                ),
                artist: "远山与风".into(),
                album: "玻璃窗外的音乐".into(),
                duration_seconds: Some(213),
                cover_url: None,
            };
            if index == 0 && std::env::var("MUSICDESK_TEST_PAGE").as_deref() == Ok("unconfirmed") {
                let mut source = plugins::install::make_pub(
                    plugins::Kind::Lx,
                    serde_json::json!({"id":"lx.layout-detail", "name":"布局夹具", "capabilities":["musicUrl"]}),
                    String::new(),
                    None,
                ).unwrap();
                source.sources = serde_json::json!({"wy":{"actions":["musicUrl"],"qualities":["128k","320k","flac"]}});
                song.id =
                    serde_json::json!({"plugin": source.id, "sourceCode": "wy", "songId": "0"})
                        .to_string();
                song.provider_id = "lx";
                plugins::seed_test_plugin(source);
            }
            let audio_folder =
                if std::env::var("MUSICDESK_TEST_PAGE").as_deref() == Ok("library-grouped") {
                    directory.join(format!("专辑组-{:02}", index / 8))
                } else if mixed_files && index < 32 {
                    directory.join("Folder")
                } else {
                    directory.clone()
                };
            let _ = std::fs::create_dir_all(&audio_folder);
            let path = audio_folder.join(format!("{:03}.mp3", index));
            if !path.exists() {
                let _ = std::fs::write(&path, include_bytes!("../tests/fixtures/tone.mp3"));
            }
            let metadata=library::TrackMetadata{title:song.title.clone(),artist:song.artist.clone(),album:song.album.clone(),lyrics:"[ar:远山与风]\n[00:00.000]风穿过城市\n[00:00.050]我们沿着夜色前行\n[00:00.100]直到天亮".into(),..Default::default()};
            let _ = library::write_selected_fields(
                &path,
                &metadata,
                &[
                    library::MetadataField::Title,
                    library::MetadataField::Artist,
                    library::MetadataField::Album,
                    library::MetadataField::Lyrics,
                ],
            );
            tracks.push(library::LibraryTrack {
                path,
                metadata,
                duration_seconds: 213,
                writable: true,
                modified_time: 0,
                created_time: 0,
            });
            if index < 18 {
                let quality = default_quality(&song).to_owned();
                self.previews.insert(
                    format!("{}:{quality}", song.key()),
                    workspace::QualityPreview::Ready {
                        size_loading: false,
                        descriptor: Box::new(domain::DownloadDescriptor {
                            url: "https://example.invalid/music".into(),
                            format: "flac".into(),
                            song: song.clone(),
                            embedded_lyrics: None,
                            size_bytes: Some(28000000),
                        }),
                        size: Some(28000000),
                        at: std::time::Instant::now(),
                    },
                );
                self.results.push(song.clone());
            }
            if index < 3 {
                self.downloads.push(download::QueueItem {
                    transferring: index == 0,
                    song,
                    quality: "无损".into(),
                    status: if index == 0 { "下载中" } else { "已完成" }.into(),
                    received: if index == 0 { 12000000 } else { 28000000 },
                    total: Some(28000000),
                    done: index != 0,
                    failed: false,
                    cancel: Arc::new(AtomicBool::new(false)),
                    path: Some(tracks[index].path.clone()),
                });
            }
        }
        self.set_library_tracks(tracks);
        self.selected_search = Some(0);
        #[cfg(debug_assertions)]
        if std::env::var("MUSICDESK_TEST_PAGE").as_deref() == Ok("search-filter") {
            self.search_source_filter
                .toggle(&crate::plugins::builtin_key(1));
        }
        match std::env::var("MUSICDESK_TEST_PAGE").as_deref() {
            Ok("command-palette") => {
                self.page = Page::Library;
                self.toggle_command_palette(window, cx);
            }
            Ok("workbench-ai-e2e") => {
                self.page = Page::Workbench;
                self.start_ai_acceptance(window, cx);
            }
            Ok(
                "workbench"
                | "workbench-editor"
                | "workbench-editor-chat"
                | "workbench-actions"
                | "workbench-catalog"
                | "workbench-parameters"
                | "workbench-find"
                | "workbench-action-review"
                | "workbench-flow-review"
                | "workbench-controls"
                | "workbench-run"
                | "workbench-run-path"
                | "workbench-run-error"
                | "workbench-run-e2e"
                | "workbench-script-e2e"
                | "workbench-folders-dialog"
                | "workbench-mixed"
                | "workbench-scroll",
            ) => {
                self.page = Page::Workbench;
                if matches!(
                    std::env::var("MUSICDESK_TEST_PAGE").as_deref(),
                    Ok("workbench-editor" | "workbench-editor-chat")
                ) {
                    self.workbench_open_editor(cx);
                    self.workbench_chat_open = std::env::var("MUSICDESK_TEST_PAGE").as_deref()
                        == Ok("workbench-editor-chat");
                }
                if matches!(
                    std::env::var("MUSICDESK_TEST_PAGE").as_deref(),
                    Ok("workbench-actions"
                        | "workbench-catalog"
                        | "workbench-parameters"
                        | "workbench-find"
                        | "workbench-action-review")
                ) {
                    self.workbench_show_catalog(cx);
                }
                self.workbench_state.folders = self
                    .library_paths
                    .first()
                    .and_then(|path| path.parent())
                    .map(|path| {
                        vec![workbench::WorkspaceFolder {
                            path: path.to_path_buf(),
                            monitor: false,
                        }]
                    })
                    .unwrap_or_default();
                if mixed_files {
                    // A collapsed folder plus the manual group fits in the full-height pane.
                    let folder = directory.join("Folder");
                    self.workbench_state.folders = vec![workbench::WorkspaceFolder {
                        path: folder.clone(),
                        monitor: false,
                    }];
                    self.workbench_state.assets = (0..42)
                        .map(|i| {
                            let parent = if i < 32 { &folder } else { &directory };
                            parent.join(format!("{i:03}.mp3"))
                        })
                        .collect();
                } else {
                    self.workbench_state.assets =
                        self.library_paths.iter().take(24).cloned().collect();
                }
                if matches!(
                    std::env::var("MUSICDESK_TEST_PAGE").as_deref(),
                    Ok("workbench-run"
                        | "workbench-run-path"
                        | "workbench-run-error"
                        | "workbench-run-e2e"
                        | "workbench-script-e2e")
                ) {
                    self.workbench_selected_assets
                        .extend(self.workbench_state.assets.iter().cloned());
                }
                let mut flow = workbench::Workflow {
                    name: "批量重命名示例".into(),
                    ..Default::default()
                };
                flow.steps.push(workbench::WorkflowStep {
                    action_id: "musicdesk.rename_file".into(),
                    parameters: [("pattern".into(), "{title}-{artist}.{ext}".into())]
                        .into_iter()
                        .collect(),
                    ..Default::default()
                });
                if std::env::var("MUSICDESK_TEST_PAGE").as_deref() == Ok("workbench-editor") {
                    for index in 0..18 {
                        flow.steps.push(workbench::WorkflowStep {
                            action_id: [
                                "musicdesk.rename_file",
                                "musicdesk.copy_file",
                                "musicdesk.move_file",
                            ][index % 3]
                                .into(),
                            ..Default::default()
                        });
                    }
                }
                self.workbench_selected = Some(flow.id.clone());
                self.workbench_selected_step = Some(flow.steps[0].id.clone());
                self.workbench_state.workflows = vec![flow];
                if std::env::var("MUSICDESK_TEST_PAGE").as_deref() == Ok("workbench-run-error") {
                    self.workbench_state.workflows[0].steps[0].parameters =
                        [("pattern".into(), "{missing_token}.{ext}".into())]
                            .into_iter()
                            .collect();
                    let flow_id = self.workbench_state.workflows[0].id.clone();
                    self.workbench_prepare_run(&flow_id, window, cx);
                }
                if std::env::var("MUSICDESK_TEST_PAGE").as_deref() == Ok("workbench-script-e2e") {
                    self.workbench_state.custom_actions.push(workbench::CustomAction {
                        id: "smoke.script".into(),
                        name: "脚本重命名".into(),
                        version: "1.0.0".into(),
                        description: "验收脚本动作".into(),
                        group: String::new(),
                        target: workbench::ActionTarget::AudioFile,
                        license: "MIT".into(),
                        category: workbench::ActionCategory::ObjectAction,
                        inputs: vec![workbench::ActionInput {
                            id: "suffix".into(),
                            label: "后缀".into(),
                            kind: workbench::InputKind::Text,
                            required: false,
                            advanced: false,
                            default_value: Some("-script".into()),
                            placeholder: None,
                            validation: None,
                            choices: Vec::new(),
                        }],
                        outputs: Vec::new(),
                        output_labels: Default::default(),
                        resource_scope: Default::default(),
                        concurrency_policy: Default::default(),
                        idempotent: false,
                        error_policy: Default::default(),
                        permissions: Vec::new(),
                        required_capabilities: None,
                        implementation_hash: String::new(),
                        code: String::new(),
                        implementation: workbench::ActionImplementation::Script {
                            source: "function run(ctx, item, input) {\n  const suffix = input.suffix || \"\";\n  return { kind: \"rename\", name: `${item.stem}${suffix}.${item.extension}` };\n}".into(),
                        },
                    });
                    self.workbench_state.workflows[0].steps = vec![workbench::WorkflowStep {
                        action_id: "smoke.script".into(),
                        parameters: [("suffix".into(), "-script".into())].into_iter().collect(),
                        ..Default::default()
                    }];
                }
                if std::env::var("MUSICDESK_TEST_PAGE").as_deref() == Ok("workbench-run-e2e") {
                    self.workbench_state.workflows[0].runtime_inputs =
                        vec![workbench::ActionInput {
                            id: "suffix".into(),
                            label: "文件名后缀".into(),
                            kind: workbench::InputKind::Text,
                            required: true,
                            advanced: false,
                            default_value: Some("-live".into()),
                            placeholder: None,
                            validation: None,
                            choices: Vec::new(),
                        }];
                    self.workbench_state.workflows[0].steps = vec![workbench::WorkflowStep {
                        action_id: "musicdesk.rename_file".into(),
                        parameters: [("pattern".into(), "{title}{input:suffix}.{ext}".into())]
                            .into_iter()
                            .collect(),
                        ..Default::default()
                    }];
                }
                if matches!(
                    std::env::var("MUSICDESK_TEST_PAGE").as_deref(),
                    Ok("workbench-run" | "workbench-run-path")
                ) {
                    // The run form combines selected files and run-time inputs.
                    self.workbench_state.workflows[0].runtime_inputs =
                        vec![workbench::ActionInput {
                            id: "suffix".into(),
                            label: "文件名后缀".into(),
                            kind: workbench::InputKind::Text,
                            required: true,
                            advanced: false,
                            default_value: Some("-live".into()),
                            placeholder: Some("例如 -live".into()),
                            validation: None,
                            choices: Vec::new(),
                        }];
                    self.workbench_state.workflows[0]
                        .runtime_inputs
                        .push(workbench::ActionInput {
                            id: "tags".into(),
                            label: "标记".into(),
                            kind: workbench::InputKind::MultiChoice,
                            required: false,
                            advanced: true,
                            default_value: Some(String::new()),
                            placeholder: None,
                            validation: None,
                            choices: vec!["人声".into(), "伴奏".into(), "现场".into()],
                        });
                    if std::env::var("MUSICDESK_TEST_PAGE").as_deref() == Ok("workbench-run-path") {
                        let input = &mut self.workbench_state.workflows[0].runtime_inputs[0];
                        input.kind = workbench::InputKind::Folder;
                        input.label = "目标目录".into();
                        input.default_value = None;
                        input.placeholder = Some("选择目录".into());
                    }
                    let flow_id = self.workbench_state.workflows[0].id.clone();
                    self.workbench_selected = Some(flow_id.clone());
                    self.workbench_prepare_run(&flow_id, window, cx);
                }
                if std::env::var("MUSICDESK_TEST_PAGE").as_deref() == Ok("workbench-editor")
                    && let Some(flow) = self.workbench_state.workflows.first().cloned()
                {
                    let mut flow = flow;
                    flow.runtime_inputs = vec![workbench::ActionInput {
                        id: "suffix".into(),
                        label: "文件名后缀".into(),
                        kind: workbench::InputKind::Text,
                        required: true,
                        advanced: false,
                        default_value: Some("-live".into()),
                        placeholder: Some("例如 -live".into()),
                        validation: None,
                        choices: Vec::new(),
                    }];
                    if let Some(slot) = self.workbench_state.workflows.first_mut() {
                        slot.runtime_inputs = flow.runtime_inputs.clone();
                    }
                    self.workbench_load_flow_inputs(&flow, window, cx);
                    self.workbench_selected = Some(flow.id.clone());
                }
                if std::env::var("MUSICDESK_TEST_PAGE").as_deref() == Ok("workbench-folders-dialog")
                {
                    self.workbench_state.folders = (1..=24)
                        .map(|index| workbench::WorkspaceFolder {
                            path: directory.join(format!("Workspace-{index:02}")),
                            monitor: false,
                        })
                        .collect();
                    self.open_overlay(crate::overlays::Overlay::WorkbenchFolders, cx);
                }
                if std::env::var("MUSICDESK_TEST_PAGE").as_deref() == Ok("workbench-scroll") {
                    // Set the actual offset before render. scroll_to_item can be
                    // a no-op when the destination is already visible.
                    gpui_component::scroll::ScrollHandleOffsetable::set_offset(
                        &self.scrollers.workbench,
                        gpui::point(px(0.), px(-120.)),
                    );
                    let template = self.workbench_state.workflows[0].clone();
                    self.workbench_state.workflows = (0..32)
                        .map(|index| {
                            let mut flow = template.clone();
                            flow.id = format!("smoke-flow-{index:02}");
                            flow.name = format!("示例流程 {index:02}");
                            flow
                        })
                        .collect();
                }
                let selected_step = self.workbench_selected_step.clone().unwrap();
                self.workbench_select_step(&selected_step, window, cx);
                if matches!(
                    std::env::var("MUSICDESK_TEST_PAGE").as_deref(),
                    Ok("workbench-actions"
                        | "workbench-catalog"
                        | "workbench-parameters"
                        | "workbench-find"
                        | "workbench-action-review"
                        | "workbench-flow-review")
                ) {
                    self.workbench_state.custom_actions = vec![workbench::CustomAction {
                        id: "smoke.rename".into(),
                        name: "样例整理动作".into(),
                        version: "1.0.0".into(),
                        description: "布局验收用样例定义".into(),
                        group: String::new(),
                        target: workbench::ActionTarget::AudioFile,
                        license: "MIT".into(),
                        category: workbench::ActionCategory::ObjectAction,
                        inputs: vec![
                            workbench::ActionInput {
                                id: "suffix".into(),
                                label: "后缀".into(),
                                kind: workbench::InputKind::Text,
                                required: true,
                                advanced: false,
                                default_value: Some("live".into()),
                                placeholder: Some("例如：附加到文件名末尾".into()),
                                validation: None,
                                choices: Vec::new(),
                            },
                            workbench::ActionInput {
                                id: "mode".into(),
                                label: "整理方式".into(),
                                kind: workbench::InputKind::Choice,
                                required: true,
                                advanced: false,
                                default_value: Some("copy".into()),
                                placeholder: None,
                                validation: None,
                                choices: vec!["copy".into(), "move".into()],
                            },
                        ],
                        outputs: Vec::new(),
                        output_labels: Default::default(),
                        resource_scope: workbench::ResourceScope::PerFile,
                        concurrency_policy: workbench::ConcurrencyPolicy::SerializeByResource,
                        idempotent: false,
                        error_policy: workbench::ErrorPolicy::Stop,
                        permissions: vec![workbench::ActionPermission::FileRead],
                        required_capabilities: None,
                        implementation_hash: String::new(),
                        code: String::new(),
                        implementation: workbench::ActionImplementation::Script {
                            source: "function run(ctx, item, input) {\n  const suffix = input.suffix || \"\";\n  return { kind: \"rename\", name: `${item.stem}${suffix}.${item.extension}` };\n}".into(),
                        },
                    }];
                    self.workbench_action_selected_id = Some("smoke.rename".into());
                    let manifest = workbench::CustomAction {
                        code: String::new(),
                        ..self.workbench_state.custom_actions[0].clone()
                    };
                    self.workbench_action_manifest_input
                        .update(cx, |input, cx| {
                            input.set_value(
                                serde_json::to_string_pretty(&manifest).unwrap(),
                                window,
                                cx,
                            )
                        });
                    self.workbench_select_action("smoke.rename", window, cx);
                    match std::env::var("MUSICDESK_TEST_PAGE").as_deref() {
                        Ok("workbench-catalog") => self.workbench_action_tab = None,
                        Ok("workbench-parameters") => {
                            self.workbench_action_tab =
                                Some(workbench::action_catalog::DesignTab::Parameters);
                        }
                        Ok("workbench-find") => {
                            self.workbench_action_tab =
                                Some(workbench::action_catalog::DesignTab::Implementation);
                            self.workbench_ui
                                .action_source_input
                                .update(cx, |editor, cx| editor.open_find(window, cx));
                        }
                        _ => {}
                    }
                    if std::env::var("MUSICDESK_TEST_PAGE").as_deref() == Ok("workbench-actions") {
                        let sample = self.workbench_state.custom_actions[0].clone();
                        self.workbench_state
                            .custom_actions
                            .extend((1..=24).map(|index| workbench::CustomAction {
                                id: format!("smoke.action-{index}"),
                                name: format!("样例动作 {index}"),
                                ..sample.clone()
                            }));
                    }
                    if std::env::var("MUSICDESK_TEST_PAGE").as_deref()
                        == Ok("workbench-action-review")
                    {
                        let mut update = self.workbench_state.custom_actions[0].clone();
                        update.version = "1.1.0".into();
                        update
                            .permissions
                            .push(workbench::ActionPermission::Network);
                        self.workbench_pending_action_import =
                            Some(workbench::PendingActionImport {
                                actions: vec![update],
                                preserve_groups: true,
                            });
                    }
                }
                if std::env::var("MUSICDESK_TEST_PAGE").as_deref() == Ok("workbench-flow-review") {
                    self.workbench_pending_flow_import = Some(workbench::WorkflowBundle {
                        format_version: 1,
                        workflows: self.workbench_state.workflows.clone(),
                        custom_actions: self.workbench_state.custom_actions.clone(),
                    });
                }
                self.workbench_name_input.update(cx, |input, cx| {
                    input.set_value("批量重命名示例", window, cx)
                });
                self.workbench_parallelism_input
                    .update(cx, |input, cx| input.set_value("4", window, cx));
                self.workbench_parameter_input.update(cx, |input, cx| {
                    input.set_value("{title}-{artist}.{ext}", window, cx)
                });
            }
            Ok(
                "settings-plugins"
                | "settings-stage7-downloads"
                | "settings-stage7-plugin-group"
                | "settings-stage7-plugin-details"
                | "settings-lyrico"
                | "search-stage7",
            ) => {
                let stage_page = std::env::var("MUSICDESK_TEST_PAGE").unwrap_or_default();
                {
                    let plugin = |id: &str,
                                  name: &str,
                                  kind: crate::plugins::Kind,
                                  capabilities: &[&str],
                                  package_id: &str| {
                        crate::plugins::Plugin {
                            id: id.into(),
                            name: name.into(),
                            custom_name: None,
                            version: "1.2.0".into(),
                            kind,
                            enabled: true,
                            capabilities: capabilities.iter().map(|c| (*c).to_string()).collect(),
                            disabled_capabilities: Vec::new(),
                            disabled_sub_sources: Vec::new(),
                            sources: serde_json::Value::Null,
                            config: serde_json::Value::Null,
                            manifest: serde_json::Value::Null,
                            script: String::new(),
                            subscription: Some("https://example.com/plugins.json".into()),
                            auto_update: true,
                            interval_hours: 24,
                            checked_at: 0,
                            updated_at: 0,
                            last_error: None,
                            package_id: package_id.into(),
                            package_name: package_id.into(),
                        }
                    };
                    let mut music_plugin = plugin(
                        "custom.music",
                        "示例音乐来源",
                        crate::plugins::Kind::Lx,
                        &["musicUrl", "searchSongs"],
                        "示例插件包",
                    );
                    music_plugin.manifest = serde_json::json!({"configFields": [{
                        "key": "apiKey", "label": "示例 API Key", "type": "password",
                        "secret": true, "required": true
                    }]});
                    if stage_page == "settings-stage7-plugin-details" {
                        self.plugin_selected = Some(music_plugin.id.clone());
                        self.load_plugin_config_inputs(
                            &music_plugin,
                            serde_json::json!({"apiKey": "offline-demo-only"}),
                            window,
                            cx,
                        );
                    } else if stage_page == "settings-stage7-plugin-group" {
                        self.plugin_selected_group = Some(music_plugin.group_key());
                    }
                    crate::plugins::seed_test_plugin(music_plugin);
                    let mut lyric_plugin = plugin(
                        "custom.lyrics",
                        "示例歌词来源",
                        crate::plugins::Kind::Lyrico,
                        &["getLyrics", "searchCovers"],
                        "示例插件包",
                    );
                    if stage_page == "settings-lyrico" {
                        lyric_plugin.package_id = "lyrico-demo".into();
                        lyric_plugin.package_name = "Lyrico 测试包".into();
                        lyric_plugin.subscription = None;
                        lyric_plugin.auto_update = false;
                        lyric_plugin.manifest = serde_json::json!({
                            "apiVersion":5, "minHostApiVersion":5, "scriptType":"module",
                            "updateUrl":"https://example.com/catalog.json",
                            "configFields":[
                                {"key":"extra","title":"附加内容","type":"switch","defaultValue":"true","group":"歌词"},
                                {"key":"mode","title":"返回格式","type":"dropdown","defaultValue":"words",
                                 "options":[{"value":"words","label":"逐字歌词"},{"value":"lines","label":"逐行歌词"}],
                                 "dependency":{"match":{"key":"extra","value":"true"}},"group":"歌词"},
                                {"key":"apiKey","title":"访问令牌","type":"password","required":true,"group":"连接"},
                                {"key":"help","title":"配置说明","type":"markdown","defaultValue":"**示例** 仅用于离线验收。","group":"连接"}
                            ]
                        });
                        self.plugin_selected = Some(lyric_plugin.id.clone());
                        self.load_plugin_config_inputs(
                            &lyric_plugin,
                            serde_json::json!({"apiKey":"offline-demo-only"}),
                            window,
                            cx,
                        );
                    }
                    crate::plugins::seed_test_plugin(lyric_plugin);
                    crate::plugins::seed_test_plugin(plugin(
                        "custom.backup",
                        "备用来源",
                        crate::plugins::Kind::Lx,
                        &["musicUrl"],
                        "备用插件包",
                    ));
                }
                if stage_page == "search-stage7" {
                    self.page = Page::Search;
                    if let Some(song) = self.results.last() {
                        self.unplayable_songs.insert(song.key());
                    }
                } else {
                    self.page = Page::Settings;
                    self.settings_page = match stage_page.as_str() {
                        "settings-stage7-downloads" => preferences::SettingsPage::Downloads,
                        "settings-stage7-plugin-group" => preferences::SettingsPage::PluginGroup,
                        "settings-stage7-plugin-details" | "settings-lyrico" => {
                            preferences::SettingsPage::PluginDetails
                        }
                        _ => preferences::SettingsPage::Plugins,
                    };
                }
            }
            Ok("audition-stage7") => {
                self.page = Page::Library;
                let path = self.library_paths[0].clone();
                self.set_local_audition_queue(&path);
                self.audition.begin_loading(self.local_audition_track(path));
                let _ = self
                    .audition
                    .finish_loading(Ok(crate::audition::AuditionPlayback {
                        sink: rodio::Sink::new().0.into(),
                        duration_ms: 213_000,
                    }));
                let text = "风穿过城市，我沿着夜色前行，听见海岸的钟声和天亮前的潮水";
                let words = text
                    .chars()
                    .enumerate()
                    .map(|(index, character)| {
                        format!("({},{},0){character}", 1000 + index * 100, 100)
                    })
                    .collect::<String>();
                self.set_audition_lyrics(lyrics::Document::parse(&format!(
                    "[1000,3500]{words}\n[00:05.00]下一句也包含足够长的文本以测试试听栏的窄窗显示边界"
                )), 2500);
                self.audition_scrub_ratio = Some(0.012);
            }
            Ok("settings-plugin-group") => {
                self.page = Page::Settings;
                self.settings_page = preferences::SettingsPage::PluginGroup;
                if let Some(p) = plugins::summaries().plugins.first() {
                    self.plugin_selected_group = Some(p.group_key());
                }
            }
            Ok("settings-plugin-details") => {
                self.page = Page::Settings;
                self.settings_page = preferences::SettingsPage::PluginDetails;
                let plugin = crate::plugins::catalog().plugins.into_iter().next();
                if let Some(plugin) = plugin {
                    self.plugin_selected = Some(plugin.id.clone());
                    self.plugin_interval.update(cx, |s, cx| {
                        s.set_value(plugin.interval_hours.to_string(), window, cx)
                    });
                    self.plugin_config
                        .update(cx, |s, cx| s.set_value("{}", window, cx));
                } else {
                    self.settings_page = preferences::SettingsPage::Plugins;
                }
            }
            Ok("queue") => self.page = Page::Queue,
            Ok(
                "library"
                | "library-grouped"
                | "library-lazy"
                | "library-multi"
                | "library-list"
                | "library-wide-sidebar"
                | "library-menu"
                | "library-folders-dialog"
                | "library-folders-scroll"
                | "library-folders-collapsed"
                | "library-matching"
                | "match-report"
                | "match-report-long"
                | "overlay-stack",
            ) => {
                self.page = Page::Library;
                let folders_page = std::env::var("MUSICDESK_TEST_PAGE").unwrap_or_default();
                if folders_page == "library-matching" {
                    self.matching_busy = true;
                    self.match_done = 12;
                    self.match_total = 40;
                    self.match_success = 9;
                    self.watch_report = "已匹配 12/40 首 · 成功 9 首".into();
                }
                if folders_page == "overlay-stack" {
                    self.matching_busy = false;
                    self.candidate_searching = false;
                    self.match_report = Some(crate::actions::MatchReport {
                        total: 2,
                        success: 2,
                        failed: 0,
                        messages: Vec::new(),
                    });
                    self.overlays.push(crate::overlays::Overlay::LibraryFolders);
                    self.overlays.push(crate::overlays::Overlay::MatchPicker);
                    self.overlays.push(crate::overlays::Overlay::MatchReport);
                }
                if folders_page == "match-report-long" {
                    self.match_report = Some(crate::actions::MatchReport {
                        total: 40,
                        success: 0,
                        failed: 40,
                        messages: (1..=40)
                            .map(|i| format!("测试文件 {i:02} · 没有足够可信的候选"))
                            .collect(),
                    });
                    self.open_overlay(crate::overlays::Overlay::MatchReport, cx);
                }
                if folders_page == "match-report" {
                    self.match_report = Some(crate::actions::MatchReport {
                        total: 40,
                        success: 37,
                        failed: 3,
                        messages: vec![
                            "D:\\Music\\A\\broken.mp3：没有足够可信的候选，请手动选择".into(),
                            "D:\\Music\\B\\live.mp3：封面：该来源没有可用封面，请手动选择".into(),
                            "D:\\Music\\C\\dup.mp3：附加标签：来源超时".into(),
                        ],
                    });
                    self.open_overlay(crate::overlays::Overlay::MatchReport, cx);
                }
                if matches!(
                    folders_page.as_str(),
                    "library-folders-dialog"
                        | "library-folders-scroll"
                        | "library-folders-collapsed"
                ) {
                    if folders_page == "library-folders-scroll" {
                        self.settings.library_folders = (1..=8)
                            .map(|i| crate::settings::LibraryFolder {
                                path: directory.join(format!("Album-{i:02}")),
                                ..Default::default()
                            })
                            .collect();
                    }
                    if folders_page == "library-folders-collapsed"
                        && let Some(folder) = self.settings.library_folders.first()
                    {
                        self.library_folder_collapsed.insert(folder.path.clone());
                    }
                    self.open_overlay(crate::overlays::Overlay::LibraryFolders, cx);
                }
                self.settings.library_grid = std::env::var("MUSICDESK_TEST_PAGE").as_deref()
                    != Ok("library-list")
                    && std::env::var("MUSICDESK_TEST_PAGE").as_deref() != Ok("library-grouped");
                self.settings.library_group_by_folder =
                    std::env::var("MUSICDESK_TEST_PAGE").as_deref() == Ok("library-grouped");
                if self.settings.library_group_by_folder {
                    gpui_component::scroll::ScrollHandleOffsetable::set_offset(
                        &self.scrollers.library,
                        gpui::point(px(0.), px(-240.)),
                    );
                }
                if std::env::var("MUSICDESK_TEST_PAGE").as_deref() == Ok("library-wide-sidebar") {
                    self.settings.sidebar_width = 360.;
                }
                if std::env::var("MUSICDESK_TEST_PAGE").as_deref() == Ok("library-menu") {
                    self.library_menu = Some(crate::library_workspace::LibraryMenu {
                        path: self.library_paths[0].clone(),
                        position: gpui::point(
                            window.viewport_size().width - px(12.),
                            window.viewport_size().height - px(12.),
                        ),
                        selected: 0,
                    });
                }
                if std::env::var("MUSICDESK_TEST_PAGE").as_deref() == Ok("library-multi") {
                    self.selected_paths
                        .extend(self.library_paths.iter().take(3).cloned());
                }
                if folders_page == "library-lazy" {
                    // Exercise the placeholder path: the path list is known but
                    // no summary is resident, so rows must render "加载中…" and
                    // fill in through the background page loader.
                    self.library_fallback.clear();
                    self.library_cache.clear();
                    self.library_cache_order.clear();
                    self.library_loading.clear();
                    self.library_view_signature = Some(self.current_library_view_signature());
                }
            }
            Ok("library-debounce") => {
                self.page = Page::Library;
                let marker = directory.parent().unwrap().join("filter-result.json");
                cx.spawn_in(window, async move |this, cx| {
                    let initial = this.update_in(cx, |this, window, cx| {
                        let generation = this.library_view_generation;
                        for value in ["测", "测试曲", "测试曲目 00"] {
                            this.library_filter.update(cx, |s, cx| s.replace_all(value, window, cx));
                            this.ensure_library_view(cx);
                            assert_eq!(this.library_view_generation, generation);
                        }
                        generation
                    }).unwrap();
                    cx.background_executor().timer(std::time::Duration::from_millis(450)).await;
                    this.update_in(cx, |this, window, cx| {
                        assert_eq!(this.library_query, "测试曲目 00");
                        assert_eq!(this.library_paths.len(), 10);
                        assert_eq!(this.library_view_generation, initial + 1);
                        this.library_filter.update(cx, |s, cx| s.replace_all("", window, cx));
                        this.ensure_library_view(cx);
                        assert_eq!(this.library_paths.len(), 10);
                    }).unwrap();
                    cx.background_executor().timer(std::time::Duration::from_millis(450)).await;
                    let seed = this.update_in(cx, |this, _, _| {
                        assert!(this.library_query.is_empty());
                        assert_eq!(this.library_paths.len(), 160);
                        assert_eq!(this.library_view_generation, initial + 2);
                        let index = this.library_index.clone().expect("isolated library index");
                        let tracks = std::mem::take(&mut this.library_fallback);
                        this.runtime.spawn_blocking(move || {
                            for track in tracks {
                                crate::index::store_track(Some(&index), &track.path, 0, 0, &track);
                            }
                        })
                    }).unwrap();
                    seed.await.unwrap();
                    this.update_in(cx, |this, window, cx| {
                        this.library_filter.update(cx, |s, cx| s.set_value("测试曲目 00", window, cx));
                        this.focus_handle.focus(window, cx);
                        this.select_all_library(window, cx);
                        assert!(this.selected_paths.is_empty(), "must not select stale rows");
                    }).unwrap();
                    for _ in 0..50 {
                        cx.background_executor().timer(std::time::Duration::from_millis(80)).await;
                        if this.update_in(cx, |this, _, _| this.selected_paths.len() == 10).unwrap() {
                            break;
                        }
                    }
                    this.update_in(cx, |this, _, cx| {
                        assert_eq!(this.library_paths.len(), 10);
                        assert_eq!(this.selected_paths.len(), 10);
                        assert!(this.library_paths.iter().all(|path| this.selected_paths.contains(path)));
                        std::fs::write(marker, r#"{"queries_for_three_edits":1,"filtered":10,"cleared":160,"indexed_select_all":10,"passed":true}"#).unwrap();
                        cx.notify();
                    }).unwrap();
                }).detach();
            }
            Ok("library-actions") => {
                self.page = Page::Library;
                let path = self.library_paths[2].clone();
                let marker = directory.parent().unwrap().join("action-result.json");
                cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor()
                        .timer(std::time::Duration::from_secs(1))
                        .await;
                    this.update_in(cx, |this, window, cx| {
                        this.focus_handle.focus(window, cx);
                        window.dispatch_action(
                            Box::new(crate::library_workspace::LibraryCommand {
                                path: path.clone(),
                                command: 0,
                            }),
                            cx,
                        );
                        cx.notify();
                    })
                    .unwrap();
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(400))
                        .await;
                    this.update_in(cx, |this, window, cx| {
                        assert!(
                            this.editor_open,
                            "Context-menu action must reach the workspace handler"
                        );
                        assert_eq!(this.selected_library_path.as_ref(), Some(&path));
                        this.editor_open = false;
                        this.focus_handle.focus(window, cx);
                        window.dispatch_action(Box::new(crate::layout::SelectLibraryAll), cx);
                        cx.notify();
                    })
                    .unwrap();
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(400))
                        .await;
                    this.update_in(cx, |this, _, cx| {
                        assert_eq!(
                            this.selected_paths.len(),
                            160,
                            "Keyboard action must reach the library selection handler"
                        );
                        let _ = std::fs::write(
                            marker,
                            r#"{"context_action":true,"select_all_action":true,"passed":true}"#,
                        );
                        cx.notify();
                    })
                    .unwrap();
                })
                .detach();
            }
            Ok("library-shortcuts") => {
                use gpui::Focusable;
                self.page = Page::Library;
                self.library_filter
                    .update(cx, |s, cx| s.set_value("测试曲目 00", window, cx));
                self.focus_handle.focus(window, cx);
                self.select_all_library(window, cx);
                assert_eq!(
                    self.selected_paths.len(),
                    10,
                    "Select All must respect the visible filter"
                );
                self.library_filter.focus_handle(cx).focus(window, cx);
                self.library_filter
                    .update(cx, |s, cx| s.set_value("", window, cx));
                self.select_all_library(window, cx);
                assert_eq!(
                    self.selected_paths.len(),
                    10,
                    "Text-input focus must keep library selection intact"
                );
                self.focus_handle.focus(window, cx);
                self.select_all_library(window, cx);
                assert_eq!(self.selected_paths.len(), 160);
                let path = self.library_paths[3].clone();
                self.library_command(
                    &crate::library_workspace::LibraryCommand {
                        path: path.clone(),
                        command: 0,
                    },
                    window,
                    cx,
                );
                assert!(self.editor_open);
                assert_eq!(self.selected_library_path.as_ref(), Some(&path));
                self.select_all_library(window, cx);
                assert_eq!(
                    self.selected_paths.len(),
                    1,
                    "Select All must not change selection inside the editor"
                );
                self.editor_open = false;
                self.library_batch = true;
                let _ = std::fs::write(
                    directory.parent().unwrap().join("interaction-result.json"),
                    r#"{"filtered_all":10,"all":160,"text_focus_preserved":true,"editor_command":true,"passed":true}"#,
                );
            }
            Ok("open-file") => {
                self.page = Page::Queue;
                self.open_download(0, false, cx);
            }
            Ok(
                "settings"
                | "settings-appearance"
                | "settings-themes"
                | "settings-glass"
                | "settings-sources"
                | "settings-lyric-sources"
                | "settings-tag-sources"
                | "settings-cover-sources"
                | "settings-download-sources"
                | "settings-general"
                | "settings-ai-models"
                | "settings-about"
                | "settings-audio-outputs",
            ) => {
                self.page = Page::Settings;
                self.settings_page = match std::env::var("MUSICDESK_TEST_PAGE").as_deref() {
                    Ok("settings-appearance") => preferences::SettingsPage::Appearance,
                    Ok("settings-themes") => preferences::SettingsPage::ThemeGallery,
                    Ok("settings-glass") => preferences::SettingsPage::Glass,
                    Ok("settings-sources") => preferences::SettingsPage::Sources,
                    Ok("settings-lyric-sources") => preferences::SettingsPage::LyricSources,
                    Ok("settings-tag-sources") => preferences::SettingsPage::TagSources,
                    Ok("settings-cover-sources") => preferences::SettingsPage::CoverSources,
                    Ok("settings-download-sources") => preferences::SettingsPage::DownloadSources,
                    Ok("settings-general") => preferences::SettingsPage::General,
                    Ok("settings-ai-models") => preferences::SettingsPage::AiModels,
                    Ok("settings-about") => preferences::SettingsPage::About,
                    Ok("settings-audio-outputs") => preferences::SettingsPage::AudioOutputs,
                    _ => preferences::SettingsPage::Tags,
                };
                if std::env::var("MUSICDESK_TEST_PAGE").as_deref()
                    == Ok("settings-download-sources")
                {
                    let mut source = plugins::install::make_pub(
                        plugins::Kind::Lx,
                        serde_json::json!({"id":"lx.layout-sources", "name":"多平台来源示例", "capabilities":["musicUrl"]}),
                        String::new(), None,
                    ).unwrap();
                    source.sources = serde_json::json!({
                        "wy":{"actions":["musicUrl"],"qualities":["128k"]},
                        "tx":{"actions":["musicUrl"],"qualities":["320k"]}
                    });
                    plugins::seed_test_plugin(source);
                }
                if std::env::var("MUSICDESK_TEST_PAGE").as_deref() == Ok("settings-audio-outputs") {
                    self.audio_devices_loading = false;
                    self.audio_output_devices = vec![
                        "扬声器 (Realtek(R) Audio)".into(),
                        "耳机 (Steam Streaming Speakers)".into(),
                    ];
                }
            }
            Ok(
                "tags" | "tags-save" | "draft" | "lyrics" | "lyrics-words" | "lyrics-timing"
                | "lyrics-waveform" | "lyrics-follow" | "lyrics-center" | "lyrics-confirm"
                | "lyrics-raw" | "lyrics-preview" | "lyrics-structure" | "lyrics-ruby"
                | "lyrics-calibration" | "lyrics-workflows" | "lyrics-wrapped" | "candidates"
                | "cover-candidates" | "candidates-filter",
            ) => {
                let track = self
                    .library_track(&self.library_paths[0])
                    .cloned()
                    .expect("fixture track");
                self.selected_paths.insert(track.path.clone());
                self.select_library_track(track, window, cx);
                self.page = Page::Library;
                self.editor_open = true;
                self.editor_matching = true;
                self.library_fields = self.settings.match_fields;
                self.match_candidates_all = self
                    .results
                    .iter()
                    .enumerate()
                    .map(|(i, s)| matching::Candidate {
                        song: s.clone(),
                        score: 0.97 - i as f64 * 0.02,
                    })
                    .collect();
                self.candidate_path = self.selected_library_path.clone();
                if std::env::var("MUSICDESK_TEST_PAGE").as_deref() != Ok("tags-save") {
                    let cover = image::RgbImage::from_fn(256, 256, |x, y| {
                        image::Rgb([40 + (x / 2) as u8, 70 + (y / 2) as u8, 150])
                    });
                    let mut png = std::io::Cursor::new(Vec::new());
                    cover.write_to(&mut png, image::ImageFormat::Png).unwrap();
                    self.set_draft_cover(Some(Arc::new(png.into_inner())));
                    self.draft_original_cover = self.draft_cover.clone();
                }
                if matches!(
                    std::env::var("MUSICDESK_TEST_PAGE").as_deref(),
                    Ok("candidates" | "cover-candidates" | "candidates-filter")
                ) {
                    self.open_overlay(crate::overlays::Overlay::MatchPicker, cx);
                }
                if std::env::var("MUSICDESK_TEST_PAGE").as_deref() == Ok("cover-candidates") {
                    self.match_scope = workspace::MatchScope::Single(8);
                    if let Ok(url) = std::env::var("MUSICDESK_TEST_COVER_URL") {
                        for c in &mut self.match_candidates_all {
                            c.song.cover_url = Some(url.clone());
                        }
                    }
                }
                if std::env::var("MUSICDESK_TEST_PAGE").as_deref() == Ok("candidates-filter") {
                    self.match_source_filter
                        .toggle(&crate::plugins::builtin_key(1));
                }
                self.refresh_visible_candidates();
                if std::env::var("MUSICDESK_TEST_PAGE").as_deref() == Ok("draft") {
                    self.show_candidates = false;
                    self.chosen_candidate = Some(0);
                    self.library_fields = [
                        true, true, true, true, false, false, false, false, false, false, false,
                        false, false, false, false, false, false, false, false, false, false,
                        false,
                    ];
                    self.field_sources =
                        std::array::from_fn(|i| (i < 4).then(|| "网易云音乐 · 测试候选".into()));
                }
                if std::env::var("MUSICDESK_TEST_PAGE").as_deref() == Ok("tags-save") {
                    let fixture_path = self.library_paths[0].clone();
                    assert_eq!(self.tag_save_reason(cx), Some("没有可保存的修改"));
                    let original = self.title_input.read(cx).value().to_string();
                    self.title_input
                        .update(cx, |s, cx| s.set_value("手动修改", window, cx));
                    assert_eq!(self.tag_save_reason(cx), None);
                    if let Some(track) = self.library_track_mut(&fixture_path) {
                        track.writable = false;
                    }
                    assert_eq!(self.tag_save_reason(cx), Some("歌曲文件只读，无法保存"));
                    if let Some(track) = self.library_track_mut(&fixture_path) {
                        track.writable = true;
                    }
                    self.title_input
                        .update(cx, |s, cx| s.set_value(original, window, cx));
                    assert_eq!(self.tag_save_reason(cx), Some("没有可保存的修改"));
                    self.title_input
                        .update(cx, |s, cx| s.set_value("匹配候选", window, cx));
                    self.field_sources[0] = Some("测试来源".into());
                    self.draft_matched_values[0] = Some("匹配候选".into());
                    assert_eq!(self.tag_save_reason(cx), Some("没有可保存的修改"));
                    self.settings.overwrite_existing_tags = true;
                    assert_eq!(self.tag_save_reason(cx), None);
                    self.settings.overwrite_existing_tags = false;
                    self.field_sources[0] = None;
                    let original = self
                        .library_track(&fixture_path)
                        .map(|track| track.metadata.title.clone())
                        .unwrap_or_default();
                    self.title_input
                        .update(cx, |s, cx| s.set_value(original, window, cx));
                    let _ = std::fs::write(
                        directory.parent().unwrap().join("save-state-result.json"),
                        r#"{"clean_disabled":true,"changed_enabled":true,"reverted_disabled":true,"readonly_disabled":true,"policy_respected":true,"passed":true}"#,
                    );
                }
                if matches!(
                    std::env::var("MUSICDESK_TEST_PAGE").as_deref(),
                    Ok("lyrics"
                        | "lyrics-words"
                        | "lyrics-timing"
                        | "lyrics-waveform"
                        | "lyrics-follow"
                        | "lyrics-wrapped"
                        | "lyrics-confirm"
                        | "lyrics-raw"
                        | "lyrics-preview"
                        | "lyrics-structure"
                        | "lyrics-ruby"
                        | "lyrics-calibration"
                        | "lyrics-workflows")
                ) {
                    self.lyric_editor_open = true;
                    self.lyrics_input.update(cx,|s,cx|s.set_value("[1000,3000](1000,1000,0)风(2000,1000,0)穿(3000,1000,0)城\n[4000,3000](4000,1000,0)雨(5000,1000,0)落(6000,1000,0)下",window,cx));
                    if std::env::var("MUSICDESK_TEST_PAGE").as_deref() == Ok("lyrics-follow") {
                        let source = (0..90)
                            .map(|i| {
                                let t = i * 1000;
                                format!("[{t},1000]({t},500,0)第{i}句 ({} ,500,0)跟随播放", t + 500)
                                    .replace(" ,", ",")
                            })
                            .collect::<Vec<_>>()
                            .join("\n");
                        self.lyrics_input
                            .update(cx, |s, cx| s.set_value(source, window, cx));
                    }
                    if std::env::var("MUSICDESK_TEST_PAGE").as_deref() == Ok("lyrics-wrapped") {
                        let source = (0..30)
                            .map(|line| {
                                let time = line * 4000;
                                let words = (0..18)
                                    .map(|w| {
                                        format!(
                                            "({},{},0){} ",
                                            time + w * 200,
                                            200,
                                            [
                                                "Everything",
                                                "will",
                                                "be",
                                                "okay",
                                                "Supercalifragilisticexpialidocious",
                                                "今天风吹过城市",
                                                "three",
                                                "two",
                                                "one"
                                            ][w as usize % 9]
                                        )
                                    })
                                    .collect::<String>();
                                format!("[{time},4000]{words}")
                            })
                            .collect::<Vec<_>>()
                            .join("\n");
                        self.lyrics_input
                            .update(cx, |s, cx| s.set_value(source, window, cx));
                    }
                    self.lyric_document =
                        lyrics::Document::parse(&self.lyrics_input.read(cx).value());
                    self.lyric_select_line(0, window, cx);
                    self.lyric_mode =
                        if std::env::var("MUSICDESK_TEST_PAGE")
                            .as_deref()
                            .is_ok_and(|p| {
                                p == "lyrics-timing"
                                    || p == "lyrics-wrapped"
                                    || p == "lyrics-waveform"
                                    || p == "lyrics-follow"
                            })
                        {
                            lyrics::Mode::Timing
                        } else {
                            lyrics::Mode::Lines
                        };
                    let page = std::env::var("MUSICDESK_TEST_PAGE").unwrap_or_default();
                    if page == "lyrics-timing"
                        || page == "lyrics-waveform"
                        || page == "lyrics-follow"
                        || page == "lyrics-wrapped"
                    {
                        self.lyric_word_capture = true;
                    }
                    if page == "lyrics-words" {
                        self.lyric_mode = lyrics::Mode::Words;
                        self.lyric_word_select(0, window, cx);
                    }
                    if page == "lyrics-preview" {
                        self.lyric_mode = lyrics::Mode::Preview;
                    }
                    if page == "lyrics-structure"
                        || page == "lyrics-workflows"
                        || page == "lyrics-ruby"
                    {
                        let text = r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:s="http://www.w3.org/ns/ttml#styling" xmlns:m="http://www.w3.org/ns/ttml#metadata"><head><metadata><m:agent xml:id="v1"/></metadata></head><body><div><div><p begin="1s" end="4s" m:agent="v1"><span begin="1s" end="2s">beautiful </span><span begin="2s" end="4s">international</span></p></div><div><p begin="5s" end="8s"><span begin="5s" end="8s"><span s:ruby="container"><span s:ruby="base">城市</span><span s:ruby="text">cheng shi</span></span></span></p></div></div></body></tt>"#.to_owned();
                        self.lyric_document = lyrics::Document::parse(&text);
                        self.replace_lyric_source(text, window, cx);
                        self.lyric_mode = lyrics::Mode::Structure;
                        self.lyric_structure_select(
                            if page == "lyrics-ruby" { 8 } else { 2 },
                            window,
                            cx,
                        );
                        if page == "lyrics-workflows" {
                            self.lyric_structure_inputs[4]
                                .update(cx, |s, cx| s.set_value("Verse & chorus", window, cx));
                            assert!(self.flush_lyric_inputs(window, cx));
                            assert!(
                                self.lyrics_input
                                    .read(cx)
                                    .value()
                                    .contains("Verse &amp; chorus")
                            );
                            self.undo_lyric_edit(false, window, cx);
                            assert!(self.lyric_structure_inputs[4].read(cx).value().is_empty());
                            self.undo_lyric_edit(true, window, cx);
                            assert_eq!(
                                self.lyric_structure_inputs[4].read(cx).value(),
                                "Verse & chorus"
                            );
                            let rows = ttml_editor::entries(
                                &self.lyric_document.render(lyrics::Output::Ttml),
                            )
                            .unwrap();
                            let ruby = rows.iter().find(|e| e.ruby).unwrap().id;
                            self.lyric_structure_select(ruby, window, cx);
                            self.lyric_structure_inputs[7]
                                .update(cx, |s, cx| s.set_value("chéng shì", window, cx));
                            assert!(self.flush_lyric_inputs(window, cx));
                            self.lyric_mode = lyrics::Mode::Words;
                            self.lyric_document.prepare_syllables(0);
                            self.sync_lyric_document(window, cx);
                            self.lyric_select_line(0, window, cx);
                            self.lyric_word_select(0, window, cx);
                            assert!(self.lyric_document.lines[0].words.len() > 4);
                            assert!(self.lyrics_input.read(cx).value().contains("chéng shì"));
                            let before = self.lyrics_input.read(cx).value().to_string();
                            self.lyric_translation
                                .update(cx, |s, cx| s.set_value("同时编辑译文", window, cx));
                            self.lyric_word_text
                                .update(cx, |s, cx| s.set_value("BEAU", window, cx));
                            self.lyric_word_end
                                .update(cx, |s, cx| s.set_value("invalid", window, cx));
                            assert!(!self.flush_lyric_inputs(window, cx));
                            assert_eq!(self.lyrics_input.read(cx).value(), before);
                            let end =
                                lyrics::format_time(self.lyric_document.lines[0].words[0].end);
                            self.lyric_word_end
                                .update(cx, |s, cx| s.set_value(end, window, cx));
                            assert!(self.flush_lyric_inputs(window, cx));
                            assert_eq!(self.lyric_document.lines[0].translation, "同时编辑译文");
                            assert_eq!(self.lyric_document.lines[0].words[0].text, "BEAU");
                            let _ = std::fs::write(
                                directory
                                    .parent()
                                    .unwrap()
                                    .join("lyric-workflow-result.json"),
                                r#"{"pending_fields_applied":true,"undo_redo_sync":true,"ruby_persisted":true,"syllables_preserved":true,"atomic_sentence_word_edit":true,"invalid_pending_input_preserved":true,"passed":true}"#,
                            );
                        }
                    }
                    if page == "lyrics-calibration" {
                        self.open_overlay(crate::overlays::Overlay::Calibration, cx);
                        self.lyric_mode = lyrics::Mode::Preview;
                    }
                    if page == "lyrics-raw" {
                        self.lyric_mode = lyrics::Mode::Raw;
                    }
                    if page == "lyrics-confirm" {
                        self.lyric_output = lyrics::Output::Lrc;
                        self.lyric_output_intent = Some(2);
                    }
                    if page == "lyrics-waveform" || page == "lyrics-follow" {
                        let a = audio_analysis::analyze(
                            &self.library_paths[0],
                            &AtomicBool::new(false),
                        )
                        .unwrap();
                        self.lyric_audio_duration = a.duration_ms.max(10000);
                        self.lyric_analysis = Some(Arc::new(gpui::Image::from_bytes(
                            gpui::ImageFormat::Png,
                            a.png,
                        )));
                    }
                }
            }
            Ok("unconfirmed") => {
                self.page = Page::Search;
                for q in plugins::bridge::supported_qualities(&self.results[0]) {
                    self.previews.insert(
                        format!("{}:{}", self.results[0].key(), q.id),
                        workspace::QualityPreview::Error(
                            "暂时无法确认音质。请稍后重试，或选择其他来源。".repeat(8),
                        ),
                    );
                }
                self.toast = Some("已加入下载队列".into());
            }
            _ => {}
        }
        if std::env::var("MUSICDESK_TEST_PAGE").as_deref() == Ok("lyrics-center") {
            self.lyric_editor_open = true;
            self.lyric_mode = lyrics::Mode::Preview;
            let source = (0..90)
                .map(|i| format!("[{:02}:{:02}.000]第 {i} 句 · 居中跟随", i / 60, i % 60))
                .collect::<Vec<_>>()
                .join("\n");
            self.lyric_document = lyrics::Document::parse(&source);
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(500))
                    .await;
                let _ = this.update_in(cx, |this, window, cx| {
                    this.scrollers
                        .lyric_motion
                        .reveal(&this.scrollers.lyrics, 88, window, cx);
                    cx.notify();
                });
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(500))
                    .await;
                let _ = this.update_in(cx, |this, _, cx| {
                    this.scrollers.lyric_motion.request_reveal(88);
                    cx.notify();
                });
            })
            .detach();
        }
        self.status = "离线界面验证 · 160 首测试歌曲 · 不调用音乐 API".into();
    }
}

impl MusicDesk {
    fn probe_audition_playback(&mut self, directory: std::path::PathBuf, cx: &mut Context<Self>) {
        use crate::audition::AuditionStatus;
        use std::time::{Duration, Instant};

        self.page = Page::Library;
        let broken = directory.join("missing.wav");
        let first = directory.join("first.wav");
        let second = directory.join("second.wav");
        self.audition_local_track(broken, cx);
        cx.spawn(async move |this, cx| {
            let deadline = Instant::now() + Duration::from_secs(20);
            let mut stage = 0;
            let result = loop {
                cx.background_executor()
                    .timer(Duration::from_millis(40))
                    .await;
                let advance = this.update(cx, |this, cx| {
                    let snap = this.audition.snapshot();
                    match (stage, snap.status) {
                        (0, AuditionStatus::Error(_)) if this.toast.is_some() => {
                            this.audition_local_track(first.clone(), cx);
                        }
                        (1, AuditionStatus::Playing) if snap.position_ms > 80 => {
                            this.audition_local_track(first.clone(), cx);
                        }
                        (2, AuditionStatus::Paused) => {
                            this.audition_local_track(first.clone(), cx);
                        }
                        (3, AuditionStatus::Playing) => {
                            this.audition_local_track(second.clone(), cx);
                        }
                        (4, AuditionStatus::Playing)
                            if this.audition.playback_for_local(&second).is_some() =>
                        {
                            this.stop_audition(cx);
                        }
                        (5, AuditionStatus::Idle) => return Ok(true),
                        (stage, AuditionStatus::Error(error)) if stage != 0 => return Err(error),
                        _ => return Ok(false),
                    }
                    stage += 1;
                    Ok(false)
                });
                match advance {
                    Ok(Ok(true)) => break "ok: error, play, pause, resume, switch, stop".into(),
                    Ok(Ok(false)) if Instant::now() < deadline => {}
                    Ok(Ok(false)) => break format!("timeout at stage {stage}"),
                    Ok(Err(error)) => break format!("error at stage {stage}: {error}"),
                    Err(error) => break error.to_string(),
                }
            };
            let _ = cx
                .background_executor()
                .spawn(async move { std::fs::write(directory.join("audition-probe.txt"), result) })
                .await;
        })
        .detach();
    }

    /// Driven only by verify-windows-update.ps1 against its loopback server.
    /// Exercise the same actions as the About page, stopping before installation.
    fn probe_update_transfer(&mut self, directory: std::path::PathBuf, cx: &mut Context<Self>) {
        use crate::update::UpdateState;
        let url = reqwest::Url::parse(&std::env::var("MUSICDESK_UPDATE_URL").unwrap()).unwrap();
        assert_eq!(url.host_str(), Some("127.0.0.1"));
        self.page = Page::Settings;
        self.settings_page = preferences::SettingsPage::About;
        self.settings.auto_update = false;
        self.settings.animations_enabled = false;
        ui::set_animations_enabled(false);
        self.check_app_update(true, cx);
        cx.spawn(async move |this, cx| {
            let mut cancelled_at = 0;
            let mut retried = false;
            for _ in 0..300 {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(75))
                    .await;
                let done = this
                    .update(cx, |this, cx| {
                        match &this.updater.state {
                            UpdateState::Downloading {
                                downloaded, total, ..
                            } if cancelled_at == 0 && *downloaded > 0 && downloaded < total => {
                                cancelled_at = *downloaded;
                                this.cancel_app_update(cx);
                            }
                            UpdateState::Available(_) if cancelled_at > 0 && !retried => {
                                retried = true;
                                this.download_app_update(cx);
                            }
                            UpdateState::Ready { info, path } => {
                                assert!(cancelled_at > 0 && retried);
                                assert_eq!(
                                    path.parent(),
                                    Some(directory.join("updates").as_path())
                                );
                                let result = serde_json::json!({
                                    "passed": true, "cancelled_at": cancelled_at,
                                    "retried": retried, "size": info.download_size(),
                                    "version": info.version, "delta": info.delta.is_some(),
                                });
                                std::fs::write(
                                    directory.join("transfer-result.json"),
                                    result.to_string(),
                                )
                                .unwrap();
                                return true;
                            }
                            UpdateState::Failed(error) => {
                                let result = serde_json::json!({"passed": false, "reason": error});
                                std::fs::write(
                                    directory.join("transfer-result.json"),
                                    result.to_string(),
                                )
                                .unwrap();
                                return true;
                            }
                            _ => {}
                        }
                        false
                    })
                    .unwrap();
                if done {
                    return;
                }
            }
            std::fs::write(
                directory.join("transfer-result.json"),
                r#"{"passed":false,"reason":"timeout"}"#,
            )
            .unwrap();
        })
        .detach();
    }

    fn seed_package_dialog_fixture(
        &mut self,
        page: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use crate::{overlays::Overlay, packages as pkg};

        let count = 48;
        match page {
            "plugin-market" => {
                self.page = Page::Settings;
                self.settings_page = preferences::SettingsPage::Plugins;
                self.settings.animations_enabled = false;
                ui::set_animations_enabled(false);
                self.market.active = true;
                let (index, origin) = pkg::market::snapshot(pkg::market::DEFAULT_INDEX)
                    .expect("bundled market index must be valid");
                self.market.index = Some(index);
                self.market.origin = origin;
                return true;
            }
            "workbench-action-picker" => {
                self.page = Page::Workbench;
                self.workbench_add_flow(window, cx);
                let actions = (0..count).map(|index| {
                    let mut action = workbench::action_source::parse_action_source(
                        &format!("/**\n * @musicdesk-action\n * @id user.layout-picker-{index:02}\n * @name 布局夹具\n * @version 1.0.0\n */\nfunction run() {{ return true; }}"), None,
                    ).unwrap();
                    action.name = if index % 2 == 0 { "短".into() } else { "很长的动作名称用于测试文本溢出".repeat(10) };
                    action.description = if index % 2 == 0 { String::new() } else { "包含中文与 Action Picker 的动作描述。".repeat(12) };
                    action.group = "布局夹具".into();
                    action
                });
                self.workbench_state.custom_actions.extend(actions);
                self.workbench_open_action_picker(Some(0), window, cx);
                if let Some(picker) = self.workbench_ui.action_picker.as_mut() {
                    picker.group_filter = Some("布局夹具".into());
                }
                #[cfg(target_os = "windows")]
                probe_action_picker_wheel(window, cx);
                return true;
            }
            "package-bulk-export" | "package-bulk-export-empty" => {
                self.replace_workbench_state(workbench::WorkbenchState::default());
                if page == "package-bulk-export" {
                    let action_count = 16usize.min(count);
                    let flow_count = count.saturating_sub(action_count);
                    let actions = (0..action_count).map(|index| {
                        let mut action = workbench::action_source::parse_action_source(
                            &format!("/**\n * @musicdesk-action\n * @id user.layout-export-{index:02}\n * @name 导出夹具\n * @version 1.0.0\n */\nfunction run() {{ return true; }}"),
                            None,
                        )
                        .unwrap();
                        action.name = if index % 2 == 0 {
                            "短".into()
                        } else {
                            "很长的动作名称用于测试文本溢出".repeat(12)
                        };
                        action
                    });
                    self.workbench_state.custom_actions.extend(actions);
                    self.workbench_state.workflows = (0..flow_count)
                        .map(|index| workbench::Workflow {
                            id: format!("fixture-{index}"),
                            name: if index % 2 == 0 {
                                "短".into()
                            } else {
                                "很长的流程名称用于测试文本溢出".repeat(12)
                            },
                            ..Default::default()
                        })
                        .collect();
                }
                self.open_bulk_export(window, cx);
            }
            "package-import" => {
                self.open_unified_import(window, cx);
            }
            "package-import-preview" => {
                self.open_unified_import(window, cx);
                let parsed = pkg::ParsedPackage {
                    package_id: "demo.preview".into(),
                    name: "扩展包预览测试".into(),
                    version: "1.0.0".into(),
                    author: String::new(),
                    description: String::new(),
                    homepage: String::new(),
                    source_kind: pkg::PackageSourceKind::MusicDeskPackage,
                    subscription_url: None,
                    plugins: Vec::new(),
                    actions: Vec::new(),
                    workflows: (0..count)
                        .map(|index| workbench::Workflow {
                            id: format!("fixture-{index}"),
                            name: if index % 2 == 0 {
                                "短".into()
                            } else {
                                "很长的导入流程名称用于测试文本溢出".repeat(12)
                            },
                            ..Default::default()
                        })
                        .collect(),
                    notes: Vec::new(),
                    restore: None,
                };
                let preview =
                    pkg::build_import_preview(parsed, &plugins::summaries(), &self.workbench_state);
                self.package_ui
                    .import_options
                    .push(pkg::ImportOptions::default_from_preview(&preview));
                self.package_ui.import_previews.push(preview);
            }
            "package-uninstall" => {
                self.package_ui.uninstall_plan = Some(pkg::UninstallPlan {
                    package_id: "demo.uninstall".into(),
                    package_name: "卸载扩展包测试".into(),
                    plugins: Vec::new(),
                    actions: (0..count)
                        .map(|index| pkg::AssetRef {
                            id: format!("action-{index}"),
                            name: format!("测试动作 {index:02}"),
                            version: "1.0.0".into(),
                        })
                        .collect(),
                    workflows: Vec::new(),
                    external_action_usages: Vec::new(),
                    external_plugin_usages: Vec::new(),
                });
                self.open_overlay(Overlay::PackageUninstall, cx);
            }
            "package-action-warning" => {
                let usages = (0..count)
                    .map(|index| pkg::ExternalActionUsage {
                        action_id: "demo.action".into(),
                        action_name: "测试动作".into(),
                        workflow_id: format!("fixture-{index}"),
                        workflow_name: format!("测试流程 {index:02}"),
                        step_ids: vec!["first".into(), "second".into()],
                    })
                    .collect();
                self.package_ui.action_delete_pending = Some((vec!["demo.action".into()], usages));
                self.open_overlay(Overlay::PackageUninstall, cx);
            }
            "package-plugin-warning" => {
                let usages = (0..count)
                    .map(|index| pkg::ExternalPluginUsage {
                        plugin_id: "lx.fixture".into(),
                        plugin_name: "测试来源".into(),
                        workflow_id: format!("fixture-{index}"),
                        workflow_name: format!("测试流程 {index:02}"),
                        step_ids: vec!["first".into(), "second".into()],
                    })
                    .collect();
                self.package_ui.plugin_delete_pending = Some(("lx.fixture".into(), usages));
                self.open_overlay(Overlay::PackageUninstall, cx);
            }
            "package-header-collapsed" => self.settings.sidebar_open = false,
            _ => return false,
        }
        self.page = Page::Library;
        self.settings.animations_enabled = false;
        ui::set_animations_enabled(false);
        if let Some(overlay) = self.overlays.top() {
            let handle = window.window_handle();
            cx.spawn(async move |view, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(750))
                    .await;
                let _ = handle.update(cx, |_, window, cx| {
                    window.dispatch_keystroke(gpui::Keystroke::parse("escape").unwrap(), cx);
                });
                let _ = view.update(cx, |this, _| {
                    let state = &this.package_ui;
                    let passed = !this.overlay_open(overlay)
                        && state.import_error.is_none()
                        && state.import_previews.is_empty()
                        && state.import_options.is_empty()
                        && state.import_active_index == 0
                        && !state.import_show_advanced
                        && this.export_stage_cleared_for_probe()
                        && state.uninstall_plan.is_none()
                        && state.action_delete_pending.is_none()
                        && state.plugin_delete_pending.is_none();
                    if let Some(directory) = std::env::var_os("MUSICDESK_TEST_DATA_DIR") {
                        let marker =
                            std::path::PathBuf::from(directory).join("package-dialog-result.json");
                        let _ = std::fs::write(
                            marker,
                            serde_json::json!({"passed": passed}).to_string(),
                        );
                    }
                });
            })
            .detach();
        }
        true
    }
}

#[cfg(target_os = "windows")]
fn probe_action_picker_wheel(window: &Window, cx: &mut Context<MusicDesk>) {
    let Some(directory) = std::env::var_os("MUSICDESK_TEST_DATA_DIR").map(std::path::PathBuf::from)
    else {
        return;
    };
    let handle = window.window_handle();
    cx.spawn(async move |_, cx| {
        cx.background_executor().timer(std::time::Duration::from_millis(750)).await;
        let layout = directory.join("layout-bounds.json");
        let snapshot = || -> Option<serde_json::Value> {
            serde_json::from_slice(&std::fs::read(&layout).ok()?).ok()
        };
        let before = handle.update(cx, |_, window, cx| {
            window.draw(cx).clear(cx);
            let before = snapshot()?;
            post_panel_wheel(window, &before["action-picker-panel-body"], -240).then_some(before)
        }).ok().flatten();
        cx.background_executor().timer(std::time::Duration::from_millis(350)).await;
        let result = handle.update(cx, |_, window, cx| -> Option<serde_json::Value> {
            window.draw(cx).clear(cx);
            let after = snapshot()?;
            let before = before?;
            let before_y = before["action-picker-row-0"]["y"].as_f64()?;
            let after_y = after["action-picker-row-0"]["y"].as_f64()?;
            let fixed_footer = before["action-picker-panel-footer"] == after["action-picker-panel-footer"];
            let passed = after_y < before_y - 1. && fixed_footer;
            Some(serde_json::json!({"passed": passed, "before_y": before_y, "after_y": after_y, "fixed_footer": fixed_footer}))
        }).ok().flatten().unwrap_or_else(|| serde_json::json!({"passed": false}));
        let _ = std::fs::write(directory.join("action-picker-wheel-result.json"), result.to_string());
    }).detach();
}

#[cfg(target_os = "windows")]
fn probe_dialog_scroll(window: &Window, cx: &mut Context<MusicDesk>, dialog: &'static str) {
    let Some(directory) = std::env::var_os("MUSICDESK_TEST_DATA_DIR").map(std::path::PathBuf::from)
    else {
        return;
    };
    let handle = window.window_handle();
    cx.spawn(async move |_, cx| {
        let viewport = format!("{dialog}-viewport");
        let content = format!("{dialog}-content");
        let mut positions = Vec::new();
        let mut bounds = None;
        // Repaint after each wheel event even if the test window is in the background.
        for delta in [-12_000, 12_000, 0] {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(600))
                .await;
            let sample = handle
                .update(cx, |_, window, cx| {
                    window.draw(cx).clear(cx);
                    let layout: serde_json::Value = serde_json::from_slice(
                        &std::fs::read(directory.join("layout-bounds.json")).ok()?,
                    )
                    .ok()?;
                    let area = layout.get(&viewport)?;
                    let body = layout.get(&content)?;
                    if area != bounds.get_or_insert_with(|| area.clone())
                        || (delta != 0 && !post_panel_wheel(window, area, delta))
                    {
                        return None;
                    }
                    let offset = area["y"].as_f64()? - body["y"].as_f64()?;
                    let limit = body["height"].as_f64()? - area["height"].as_f64()?;
                    Some((offset, limit))
                })
                .ok()
                .flatten();
            if let Some(sample) = sample {
                positions.push(sample);
            }
        }
        let passed = matches!(positions.as_slice(),
            [(top, _), (bottom, limit), (back, _)]
            if top.abs() <= 1. && *limit > 1. && (limit-bottom).abs() <= 1. && back.abs() <= 1.);
        let result = serde_json::json!({"passed":passed, "samples":positions});
        let _ = std::fs::write(
            directory.join("dialog-scroll-result.json"),
            result.to_string(),
        );
    })
    .detach();
}

#[cfg(target_os = "windows")]
fn post_panel_wheel(window: &Window, body: &serde_json::Value, delta: i16) -> bool {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::{
        Foundation::{HWND, POINT},
        UI::WindowsAndMessaging::{PostMessageW, WM_MOUSEWHEEL},
    };
    #[link(name = "user32")]
    unsafe extern "system" {
        fn ClientToScreen(window: HWND, point: *mut POINT) -> i32;
    }
    let (Some(left), Some(top)) = (body["x"].as_f64(), body["y"].as_f64()) else {
        return false;
    };
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return false;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return false;
    };
    let hwnd = handle.hwnd.get() as HWND;
    let scale = f64::from(window.scale_factor());
    let mut position = POINT {
        x: ((left + 100.) * scale) as i32,
        y: ((top + 50.) * scale) as i32,
    };
    unsafe {
        if ClientToScreen(hwnd, &mut position) == 0 {
            return false;
        }
        let location = u32::from(position.x as u16) | (u32::from(position.y as u16) << 16);
        PostMessageW(
            hwnd,
            WM_MOUSEWHEEL,
            usize::from(delta as u16) << 16,
            location as i32 as isize,
        ) != 0
    }
}

/// Isolated diagnostic for source streaming and cover reuse; never reads a real API key.
pub(crate) fn source_probe() {
    let rt = tokio::runtime::Runtime::new().expect("probe runtime");
    let cap = std::env::args()
        .nth(2)
        .unwrap_or_else(|| "searchCovers".into());
    let keyword = std::env::args().nth(3).unwrap_or_else(|| "fixture".into());
    rt.block_on(async {
        let start = std::time::Instant::now();
        if cap == "cover" {
            let (a,b) = tokio::join!(matching::fetch_cover(Some(&keyword)), matching::fetch_cover(Some(&keyword)));
            println!("{}", match (a,b) {
                (Ok(Some(a)), Ok(Some(b))) => serde_json::json!({"dimensions":thumbnails::dimensions(&a),"bytes":a.len(),"shared":Arc::ptr_eq(&a,&b),"elapsed_ms":start.elapsed().as_millis()}),
                _ => serde_json::json!({"error":"cover fetch failed"}),
            }); return;
        }
        let settings = settings::AppSettings { tag_sources: crate::sources::SourceSet::from_legacy([false; 11], std::array::from_fn(|i| i)), lyric_sources: crate::sources::SourceSet::from_legacy([false; 11], std::array::from_fn(|i| i)), plugin_match_capability: Some(cap), ..Default::default() };
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let task = tokio::spawn(async move {
            let provider = ChkszProvider::new(String::new())?;
            matching::search_candidates_stream(&provider, &keyword, &settings, Some(tx)).await
        });
        let mut batches = Vec::new();
        while let Some(rows) = rx.recv().await {
            batches.push(serde_json::json!({"elapsed_ms":start.elapsed().as_millis(),"rows":rows.len(),"sources":rows.iter().map(plugins::song_source_key).collect::<std::collections::BTreeSet<_>>(), "covers":rows.iter().filter(|s| s.cover_url.is_some()).count()}));
        }
        let result = task.await;
        println!("{}",serde_json::json!({"batches":batches,"total_ms":start.elapsed().as_millis(),"rows":result.ok().and_then(Result::ok).map(|r|r.len())}));
    });
}
