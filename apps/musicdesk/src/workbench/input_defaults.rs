use super::{ActionInputEditor, InputKind, label};
use gpui::{prelude::*, *};
use gpui_component::{input::TextInput, popup_menu::PopupMenuExt};

#[derive(Clone, Copy, PartialEq, serde::Deserialize)]
pub(crate) enum InputEditorScope {
    Action,
    Flow,
}

#[derive(Clone, PartialEq, serde::Deserialize, Action)]
#[action(no_json)]
pub(crate) struct SetInputDefault {
    scope: InputEditorScope,
    index: usize,
    value: String,
}

pub(super) fn split_choices(value: &str) -> impl Iterator<Item = &str> {
    value
        .split('|')
        .map(str::trim)
        .filter(|part| !part.is_empty())
}

impl crate::MusicDesk {
    pub(crate) fn workbench_set_input_default(
        &mut self,
        selection: &SetInputDefault,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rows = match selection.scope {
            InputEditorScope::Action => &self.workbench_action_input_rows,
            InputEditorScope::Flow => &self.workbench_flow_input_rows,
        };
        if let Some(input) = rows.get(selection.index) {
            input.default_value.update(cx, |state, cx| {
                state.set_value(selection.value.clone(), window, cx)
            });
            cx.notify();
        }
    }

    pub(super) fn render_input_default(
        input: &ActionInputEditor,
        scope: InputEditorScope,
        index: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = match scope {
            InputEditorScope::Action => "action-input-default",
            InputEditorScope::Flow => "flow-input-default",
        };
        let field = &input.default_value;
        let current = field.read(cx).value().trim().to_string();
        let choices = input.choices.read(cx).value();
        let options: Vec<_> = split_choices(choices.as_ref())
            .map(super::choice_options::parse_choice_option)
            .collect();
        match input.kind {
            InputKind::Boolean | InputKind::Choice => {
                let mut choices = vec![(String::new(), "不指定默认值".into())];
                if input.kind == InputKind::Boolean {
                    choices.extend([("true".into(), "是".into()), ("false".into(), "否".into())]);
                } else {
                    choices.extend(options.into_iter().map(|opt| (opt.value, opt.label)));
                }
                let title = choices
                    .iter()
                    .find(|(value, _)| value == &current)
                    .map(|(_, title)| String::clone(title))
                    .unwrap_or_else(|| format!("默认值已失效：{current}"));
                crate::ui::SelectButton::new((id, index), title)
                    .w_full()
                    .min_w_0()
                    .popup_menu(move |mut menu, _, _| {
                        menu = menu.max_h(px(320.)).scrollable(true);
                        for (value, title) in &choices {
                            menu = menu.menu_with_check(
                                title.clone(),
                                value == &current,
                                Box::new(SetInputDefault {
                                    scope,
                                    index,
                                    value: value.clone(),
                                }),
                            );
                        }
                        menu
                    })
                    .into_any_element()
            }
            InputKind::MultiChoice => {
                let selected: Vec<_> = split_choices(&current).collect();
                let invalid: Vec<_> = selected
                    .iter()
                    .copied()
                    .filter(|value| !options.iter().any(|opt| opt.value == *value))
                    .collect();
                div()
                    .id((id, index))
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .when(options.is_empty(), |row| row.child(label("请先填写选项")))
                    .when(!invalid.is_empty(), |row| {
                        row.child(label(format!("默认值已失效：{}", invalid.join("、"))))
                    })
                    .when(!selected.is_empty(), |row| {
                        row.child(ui_button_clear(scope, index, cx))
                    })
                    .children(options.into_iter().enumerate().map(|(position, opt)| {
                        let checked = selected.iter().any(|part| *part == opt.value);
                        let new_value = if checked {
                            selected
                                .iter()
                                .copied()
                                .filter(|part| *part != opt.value)
                                .collect::<Vec<_>>()
                                .join("|")
                        } else {
                            selected
                                .iter()
                                .copied()
                                .chain(std::iter::once(opt.value.as_str()))
                                .collect::<Vec<_>>()
                                .join("|")
                        };
                        let selection = SetInputDefault {
                            scope,
                            index,
                            value: new_value,
                        };
                        crate::ui::filter_chip(
                            (
                                "input-default-option",
                                (scope as usize) * 10000 + index * 100 + position,
                            ),
                            opt.label,
                            checked,
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.workbench_set_input_default(&selection, window, cx);
                            },
                        ))
                    }))
                    .into_any_element()
            }
            InputKind::File | InputKind::Folder => {
                let field = field.clone();
                let directory = input.kind == InputKind::Folder;
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(TextInput::new(&field).flex_1().min_w_0())
                    .child(
                        crate::ui::icon_button(
                            (id, index),
                            if directory {
                                "folder-open"
                            } else {
                                "file-input"
                            },
                            if directory {
                                "选择默认目录"
                            } else {
                                "选择默认文件"
                            },
                        )
                        .on_click(cx.listener(move |_, _, window, cx| {
                            Self::workbench_pick_parameter_path(
                                field.clone(),
                                directory,
                                window,
                                cx,
                            );
                        })),
                    )
                    .into_any_element()
            }
            InputKind::Text
            | InputKind::Number
            | InputKind::Url
            | InputKind::Json
            | InputKind::Arguments
            | InputKind::TrackList
            | InputKind::AudioFileList => TextInput::new(field).w_full().into_any_element(),
        }
    }
}

fn ui_button_clear(
    scope: InputEditorScope,
    index: usize,
    cx: &mut Context<crate::MusicDesk>,
) -> Stateful<Div> {
    crate::ui::icon_button(
        ("clear-input-default", (scope as usize) * 1000 + index),
        "x",
        "清除默认值",
    )
    .on_click(cx.listener(move |this, _, window, cx| {
        this.workbench_set_input_default(
            &SetInputDefault {
                scope,
                index,
                value: String::new(),
            },
            window,
            cx,
        );
    }))
}
