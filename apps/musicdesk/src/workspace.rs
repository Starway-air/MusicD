//! Consistent quiet.md-style workspaces built from the shared primitives and GPUI lists.
use crate::*;
use gpui::{prelude::*, *};
use gpui_component::{
    StyledExt, button::Button, input::TextInput, popup_menu::PopupMenuExt, scroll::ScrollbarAxis,
};
#[derive(Clone, PartialEq, serde::Deserialize, Action)]
#[action(no_json)]
pub(crate) struct LibraryOrdering {
    pub index: usize,
}
use std::time::Instant;
#[derive(Clone)]
pub enum QualityPreview {
    Loading,
    Ready {
        descriptor: Box<domain::DownloadDescriptor>,
        size: Option<u64>,
        size_loading: bool,
        at: Instant,
    },
    Error(String),
    Unavailable(String),
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MatchScope {
    Configured,
    Single(usize),
}
impl MatchScope {
    pub fn mask(self, settings: &settings::AppSettings) -> [bool; 22] {
        match self {
            Self::Configured => settings.match_fields,
            Self::Single(i) => std::array::from_fn(|index| index == i),
        }
    }
}
pub(crate) fn muted() -> Rgba {
    theme_color(0x85878c, 0x929599)
}
pub(crate) fn line() -> Rgba {
    theme_rgba(0x0000000e, 0xffffff12)
}
pub(crate) fn surface() -> Rgba {
    theme_color(0xf7f8fa, 0x242528)
}
pub(crate) fn label(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.))
        .text_color(muted())
        .child(text.into())
}
pub(crate) fn heading(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(20.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.into())
}
pub(crate) fn action(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Stateful<Div> {
    ui::button(id, text).h(px(30.)).text_size(px(12.))
}
pub(crate) fn chip(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    selected: bool,
) -> Stateful<Div> {
    action(id, text).when(selected, |d| {
        d.bg(theme_color(0xeaf1fd, 0x263b58))
            .text_color(theme_color(0x286ad5, 0xa3c7ff))
            .border_color(theme_color(0xcadcf8, 0x3a5478))
    })
}
pub(crate) fn empty(icon: &'static str, title: &'static str, desc: &'static str) -> Div {
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_3()
        .p_6()
        .child(ui::icon(icon, 32., muted()))
        .child(div().text_size(px(16.)).child(title))
        .child(label(desc))
}
fn panel() -> Div {
    div()
        .w(px(320.))
        .min_w_0()
        .flex_none()
        .h_full()
        .min_h_0()
        .flex()
        .flex_col()
        .border_l_1()
        .border_color(line())
        .px_5()
        .py_4()
        .gap_3()
        .overflow_hidden()
}
impl MusicDesk {
    pub(crate) fn render_search(
        &self,
        cx: &mut Context<Self>,
        _: Rgba,
        _: Rgba,
        _: Rgba,
    ) -> impl IntoElement {
        let indices = search_order::ordered_indices(
            &self.results,
            self.enabled_sources,
            self.settings.source_order,
            self.settings.search_sort,
            &self.search_query,
        );
        let count = indices.len();
        let view = cx.entity().downgrade();
        let list = uniform_list("search-results", count, move |range, _, cx| {
            view.update(cx, |this, cx| {
                range
                    .map(|row| {
                        let index = indices[row];
                        let song = &this.results[index];
                        div()
                            .id(("song", index))
                            .h(px(68.))
                            .w_full()
                            .px_4()
                            .flex()
                            .items_center()
                            .gap_3()
                            .border_b_1()
                            .border_color(line())
                            .cursor_pointer()
                            .when(this.selected_search == Some(index), |d| {
                                d.bg(theme_color(0xf0f5fd, 0x252e3a))
                            })
                            .hover(|s| s.bg(surface()))
                            .child(
                                div()
                                    .size(px(34.))
                                    .flex_none()
                                    .rounded(px(8.))
                                    .bg(surface())
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(ui::icon("music-2", 18., muted())),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .truncate()
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(song.title.clone()),
                                    )
                                    .child(
                                        label(format!("{} · {}", song.artist, song.album))
                                            .truncate(),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .flex()
                                    .flex_col()
                                    .items_end()
                                    .gap_1()
                                    .child(label(song.source_label()))
                                    .child(label(song.duration_text())),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.selected_search = Some(index);
                                let song = this.results[index].clone();
                                let quality = this
                                    .quality_by_song
                                    .get(&song.key())
                                    .cloned()
                                    .unwrap_or_else(|| default_quality(&song).into());
                                this.quality_by_song.insert(song.key(), quality);
                                this.inspect_qualities(song, cx);
                            }))
                            .into_any_element()
                    })
                    .collect()
            })
            .unwrap_or_default()
        })
        .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::FitList)
        .size_full();
        let list = div()
            .relative()
            .size_full()
            .child(list.track_scroll(self.scrollers.search.clone()))
            .child(
                self.scrollers
                    .search_motion
                    .region(crate::smooth_scroll::Target::Uniform(
                        self.scrollers.search.clone(),
                    )),
            )
            .child(crate::smooth_scroll::vertical_bar(
                &self.scrollers.search_bar,
                &self.scrollers.search,
            ));
        div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .px_6()
                    .pt_4()
                    .pb_4()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(heading("寻找下一首好音乐"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div().flex_1().max_w(px(560.)).min_w_0().child(
                                    TextInput::new(&self.search_input)
                                        .h(px(38.))
                                        .prefix(ui::icon("search", 16., muted())),
                                ),
                            )
                            .child(
                                action(
                                    "search-submit",
                                    if self.search_busy {
                                        "搜索中…"
                                    } else {
                                        "搜索"
                                    },
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        if !this.search_busy {
                                            this.search(cx);
                                        }
                                    },
                                )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .children(
                                ["网易云音乐", "QQ 音乐", "酷狗音乐"]
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, name)| {
                                        chip(("source", i), name, self.enabled_sources[i]).on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.toggle_source(i, cx)
                                            }),
                                        )
                                    }),
                            )
                            .child(div().flex_1())
                            .child(label(format!("{count} 首歌曲"))),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .overflow_hidden()
                    .border_t_1()
                    .border_color(line())
                    .child(
                        div()
                            .flex_1()
                            .flex_basis(px(0.))
                            .min_w_0()
                            .min_h_0()
                            .overflow_hidden()
                            .when(count > 0, |d| d.child(list))
                            .when(count == 0, |d| {
                                d.child(empty(
                                    "search",
                                    if self.search_busy {
                                        "正在聚合搜索…"
                                    } else {
                                        "从歌名或歌手开始"
                                    },
                                    "选择音乐来源，再挑选喜欢的音质",
                                ))
                            }),
                    )
                    .when_some(
                        self.selected_search
                            .and_then(|i| self.results.get(i))
                            .filter(|s| self.source_enabled(s.platform))
                            .cloned(),
                        |d, song| d.child(self.search_detail(song, cx)),
                    ),
            )
            .child(self.status_bar())
    }
    fn search_detail(&self, song: Song, cx: &mut Context<Self>) -> Div {
        let quality = self
            .quality_by_song
            .get(&song.key())
            .cloned()
            .unwrap_or_else(|| default_quality(&song).into());
        let preview = self.previews.get(&format!("{}:{quality}", song.key()));
        let ready = matches!(preview, Some(QualityPreview::Ready { .. }));
        let size = match preview {
            Some(QualityPreview::Loading) => "正在确认音质…".into(),
            Some(QualityPreview::Ready {
                size: Some(size),
                descriptor,
                ..
            }) => format!(
                "{} · {}",
                descriptor.format.to_uppercase(),
                download::size_text(*size)
            ),
            Some(QualityPreview::Ready {
                size: None,
                size_loading: true,
                ..
            }) => "地址已就绪 · 正在查询大小…".into(),
            Some(QualityPreview::Ready { .. }) => "来源未提供大小，下载时显示实际字节数".into(),
            Some(QualityPreview::Unavailable(reason)) => {
                format!("所选音质不可用：{reason}。请选择其他音质")
            }
            Some(QualityPreview::Error(e)) => e.clone(),
            None => "正在检查音质，请稍候".into(),
        };
        let content = div()
            .id("download-detail-content")
            .w_full()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .text_size(px(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(song.title.clone()),
            )
            .child(label(song.artist.clone()))
            .child(label(format!("{} · {}", song.album, song.source_label())))
            .child(label("音质 · 自动检查实际可用档位"))
            .child(
                div().flex().flex_wrap().gap_2().children(
                    song.qualities()
                        .iter()
                        .filter(|q| crate::plugins::bridge::quality_supported(&song, q.id))
                        .filter(|option| {
                            !matches!(
                                self.previews.get(&format!("{}:{}", song.key(), option.id)),
                                Some(QualityPreview::Unavailable(_))
                            )
                        })
                        .map(|option| {
                            let state = self.previews.get(&format!("{}:{}", song.key(), option.id));
                            let available = matches!(state, Some(QualityPreview::Ready { .. }));
                            let suffix = match state {
                                Some(QualityPreview::Ready { .. }) => "",
                                Some(QualityPreview::Error(_)) => " · 未确认",
                                _ => " · 检查中",
                            };
                            let picked = song.clone();
                            let id = option.id.to_owned();
                            chip(
                                ElementId::Name(format!("quality-{}", option.id).into()),
                                format!("{} · {}{suffix}", option.label, option.detail),
                                quality == option.id,
                            )
                            .when(!available, |d| d.opacity(0.4).cursor_default())
                            .when(available, |d| {
                                d.on_click(cx.listener(move |this, _, _, cx| {
                                    this.preview_quality(picked.clone(), id.clone(), cx)
                                }))
                            })
                        }),
                ),
            )
            .when(
                song.qualities().iter().all(|q| {
                    matches!(
                        self.previews.get(&format!("{}:{}", song.key(), q.id)),
                        Some(QualityPreview::Unavailable(_))
                    )
                }),
                |d| d.child(label("当前来源没有可下载的音质")),
            )
            .child(label(size))
            .when(
                song.qualities().iter().any(|q| {
                    matches!(
                        self.previews.get(&format!("{}:{}", song.key(), q.id)),
                        Some(QualityPreview::Error(_))
                    )
                }),
                |d| {
                    let retry = song.clone();
                    d.child(
                        ui::icon_button("retry-qualities", "refresh-cw", "重试未确认音质")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.inspect_qualities(retry.clone(), cx)
                            })),
                    )
                },
            );
        panel()
            .relative()
            .children(ui::layout_probe("detail"))
            .w(if self.compact_layout {
                px(280.)
            } else {
                px(320.)
            })
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(label("下载详情"))
                    .child(
                        ui::icon_button("close-download-detail", "x", "关闭下载详情").on_click(
                            cx.listener(|this, _, _, cx| {
                                this.selected_search = None;
                                cx.notify();
                            }),
                        ),
                    ),
            )
            // Scrollable itself requests 100% height; constrain it inside a flex item.
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .relative()
                    .children(ui::layout_probe("detail-scroll"))
                    .child(content.scrollable(ScrollbarAxis::Vertical)),
            )
            .child(
                div()
                    .relative()
                    .children(ui::layout_probe("detail-footer"))
                    .flex_none()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .pt_3()
                    .border_t_1()
                    .border_color(line())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(label("下载后自动补全标签"))
                            .child(
                                ui::switch("search-auto-tags", self.settings.auto_tag_downloads)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.settings.auto_tag_downloads =
                                            !this.settings.auto_tag_downloads;
                                        this.persist_preferences(cx);
                                    })),
                            ),
                    )
                    .child(
                        ui::primary_button(
                            "download-selected",
                            "download",
                            if ready {
                                "加入下载队列"
                            } else {
                                "等待音质确认"
                            },
                        )
                        .w_full()
                        .relative()
                        .children(ui::layout_probe("download-button"))
                        .flex_none()
                        .when(!ready, |d| d.opacity(0.4).cursor_default())
                        .when(ready, |d| {
                            d.on_click(cx.listener(move |this, _, _, cx| {
                                this.download_song(song.clone(), quality.clone(), cx)
                            }))
                        }),
                    ),
            )
    }
    pub(crate) fn render_queue(
        &self,
        cx: &mut Context<Self>,
        muted: Rgba,
        _: Rgba,
    ) -> impl IntoElement {
        div()
            .relative()
            .children(ui::layout_probe("queue"))
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .px_6()
                    .py_4()
                    .flex_none()
                    .flex()
                    .items_center()
                    .child(heading("好音乐，即将就绪"))
                    .child(div().flex_1())
                    .child(label(format!(
                        "{} 个任务 · {} 个完成",
                        self.downloads.len(),
                        self.downloads
                            .iter()
                            .filter(|i| i.done && !i.failed)
                            .count()
                    ))),
            )
            .child(
                div()
                    .relative()
                    .children(ui::layout_probe("queue-scroll"))
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(
                        div()
                            .id("download-queue-content")
                            .px_6()
                            .when(self.downloads.is_empty(), |d| {
                                d.child(empty(
                                    "download",
                                    "队列为空",
                                    "在音乐搜索中选择歌曲并加入下载",
                                ))
                            })
                            .children(self.downloads.iter().enumerate().map(|(index, item)| {
                                let progress = if item.done && !item.failed {
                                    1.
                                } else {
                                    item.total
                                        .filter(|n| *n > 0)
                                        .map(|total| {
                                            (item.received as f32 / total as f32).clamp(0., 1.)
                                        })
                                        .unwrap_or(0.)
                                };
                                let song = item.song.clone();
                                let quality = item.quality.clone();
                                let cancel = item.cancel.clone();
                                div()
                                    .py_4()
                                    .border_b_1()
                                    .border_color(line())
                                    .flex()
                                    .flex_col()
                                    .gap_3()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_3()
                                            .child(ui::icon("music-2", 20., muted))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .child(div().truncate().child(format!(
                                                        "{} · {}",
                                                        item.song.title, item.song.artist
                                                    )))
                                                    .child(label(format!(
                                                        "{} · {} · {}",
                                                        item.song.source_label(),
                                                        item.quality,
                                                        item.status
                                                    ))),
                                            )
                                            .when(!item.done, |d| {
                                                d.child(
                                                    ui::icon_button(
                                                        ("cancel-download", index),
                                                        "x",
                                                        "取消下载",
                                                    )
                                                    .on_click(move |_, _, _| {
                                                        cancel.store(true, Ordering::Relaxed);
                                                    }),
                                                )
                                            })
                                            .when(item.done && item.failed, |d| {
                                                d.child(
                                                    ui::icon_button(
                                                        ("retry-download", index),
                                                        "refresh-cw",
                                                        "重试下载",
                                                    )
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.download_song(
                                                            song.clone(),
                                                            quality.clone(),
                                                            cx,
                                                        )
                                                    })),
                                                )
                                            })
                                            .when(item.done && item.path.is_some(), |d| {
                                                d.child(
                                                    ui::icon_button(
                                                        ("open-download", index),
                                                        "file-audio",
                                                        "用默认播放器打开",
                                                    )
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.open_download(index, false, cx)
                                                    })),
                                                )
                                                .child(
                                                    ui::icon_button(
                                                        ("reveal-download", index),
                                                        "folder-open",
                                                        "打开所在文件夹",
                                                    )
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.open_download(index, true, cx)
                                                    })),
                                                )
                                            }),
                                    )
                                    .when(!item.done, |d| {
                                        d.child(
                                            div()
                                                .w_full()
                                                .h(px(4.))
                                                .rounded_full()
                                                .bg(surface())
                                                .overflow_hidden()
                                                .child(
                                                    div()
                                                        .h_full()
                                                        .w(relative(progress))
                                                        .rounded_full()
                                                        .bg(if item.failed {
                                                            rgb(0xe06a68)
                                                        } else {
                                                            rgb(0x3a85f7)
                                                        }),
                                                ),
                                        )
                                    })
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_3()
                                            .min_w_0()
                                            .child(
                                                label(
                                                    item.path
                                                        .as_ref()
                                                        .map(|p| p.display().to_string())
                                                        .unwrap_or_else(|| item.status.clone()),
                                                )
                                                .flex_1()
                                                .min_w_0()
                                                .truncate(),
                                            )
                                            .child(
                                                label(if item.done && !item.failed {
                                                    download::size_text(item.received)
                                                } else {
                                                    format!(
                                                        "{} / {}",
                                                        download::size_text(item.received),
                                                        item.total
                                                            .map(download::size_text)
                                                            .unwrap_or_else(|| "未知大小".into())
                                                    )
                                                })
                                                .flex_none(),
                                            ),
                                    )
                            }))
                            .scrollable(ScrollbarAxis::Vertical),
                    ),
            )
            .child(self.status_bar())
    }
    fn status_bar(&self) -> Div {
        div()
            .h(px(32.))
            .flex_none()
            .px_6()
            .border_t_1()
            .border_color(line())
            .flex()
            .items_center()
            .min_w_0()
            .overflow_hidden()
            .child(label(self.status.clone()).min_w_0().truncate())
    }
    pub(crate) fn library_sort_menu(&self) -> impl IntoElement {
        let selected = self.settings.library_sort;
        let descending = self.settings.library_sort_descending;
        Button::new("library-sort-menu")
            .icon(gpui_component::Icon::default().path("icons/arrow-down-a-z.svg"))
            .tooltip("排序方式")
            .popup_menu(move |mut menu, _, _| {
                for (index, (mode, name)) in settings::LibrarySort::ALL.into_iter().enumerate() {
                    menu = menu.menu_with_check(
                        name,
                        mode == selected,
                        Box::new(LibraryOrdering { index }),
                    );
                }
                menu.separator()
                    .menu_with_check("升序", !descending, Box::new(LibraryOrdering { index: 7 }))
                    .menu_with_check("降序", descending, Box::new(LibraryOrdering { index: 8 }))
            })
    }
    pub(crate) fn open_library_editor(
        &mut self,
        find: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.matching_busy {
            return;
        }
        let track = self
            .library_tracks
            .iter()
            .find(|t| self.selected_paths.contains(&t.path))
            .cloned();
        let Some(track) = track else {
            self.status = "先选择歌曲，再选择操作".into();
            cx.notify();
            return;
        };
        if find && self.selected_paths.len() != 1 {
            self.status = "手动匹配一次选择一首歌曲；多首请使用自动匹配".into();
            cx.notify();
            return;
        }
        self.editor_matching = find;
        self.match_picker_open = false;
        self.match_scope = MatchScope::Configured;
        self.show_candidates = false;
        self.library_fields = [false; 22];
        self.select_library_track(track, window, cx);
        self.editor_open = true;
        self.match_query
            .update(cx, |s, cx| s.set_value("", window, cx));
        if find && self.selected_paths.len() != 1 {
            self.status = "批量匹配请使用自动匹配；候选逐字段选择针对当前歌曲".into();
        }
        cx.notify();
    }
}

impl MusicDesk {}

pub struct Scrollers {
    pub search: UniformListScrollHandle,
    pub library: UniformListScrollHandle,
    pub workbench: UniformListScrollHandle,
    pub workbench_flows: UniformListScrollHandle,
    pub lyrics: ListState,
    pub structure: UniformListScrollHandle,
    pub structure_bar: gpui_component::scroll::ScrollbarState,
    pub structure_motion: crate::smooth_scroll::Smooth,
    pub structure_form: crate::smooth_scroll::Form,
    pub lyric_layout: std::cell::RefCell<Option<(usize, lyrics::Mode, i32, bool)>>,
    pub search_motion: crate::smooth_scroll::Smooth,
    pub library_motion: crate::smooth_scroll::Smooth,
    pub workbench_motion: crate::smooth_scroll::Smooth,
    pub workbench_flows_motion: crate::smooth_scroll::Smooth,
    pub lyric_motion: crate::smooth_scroll::Smooth,
    pub lyric_details: crate::smooth_scroll::Form,
    pub tag_form: crate::smooth_scroll::Form,
    pub settings_form: crate::smooth_scroll::Form,
    pub settings_page: std::cell::Cell<Option<crate::preferences::SettingsPage>>,
    pub candidates: UniformListScrollHandle,
    pub candidates_bar: gpui_component::scroll::ScrollbarState,
    search_bar: gpui_component::scroll::ScrollbarState,
    pub(crate) library_bar: gpui_component::scroll::ScrollbarState,
    pub(crate) workbench_bar: gpui_component::scroll::ScrollbarState,
    pub(crate) workbench_flows_bar: gpui_component::scroll::ScrollbarState,
    pub(crate) lyrics_bar: gpui_component::scroll::ScrollbarState,
}

impl Default for Scrollers {
    fn default() -> Self {
        Self {
            search: Default::default(),
            library: Default::default(),
            workbench: Default::default(),
            workbench_flows: Default::default(),
            lyrics: ListState::new(0, ListAlignment::Top, px(240.)),
            structure: Default::default(),
            structure_bar: Default::default(),
            structure_motion: Default::default(),
            structure_form: Default::default(),
            lyric_layout: Default::default(),
            search_motion: Default::default(),
            library_motion: Default::default(),
            workbench_motion: Default::default(),
            workbench_flows_motion: Default::default(),
            lyric_motion: Default::default(),
            lyric_details: Default::default(),
            tag_form: Default::default(),
            settings_form: Default::default(),
            settings_page: Default::default(),
            candidates: Default::default(),
            candidates_bar: Default::default(),
            search_bar: Default::default(),
            library_bar: Default::default(),
            workbench_bar: Default::default(),
            workbench_flows_bar: Default::default(),
            lyrics_bar: Default::default(),
        }
    }
}
