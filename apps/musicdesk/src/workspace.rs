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
    ui::tokens::text_secondary()
}
pub(crate) fn line() -> Rgba {
    ui::tokens::border_soft()
}
pub(crate) fn surface() -> Rgba {
    ui::tokens::subtle()
}
pub(crate) fn label(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.))
        .line_height(px(18.))
        .text_color(muted())
        .child(text.into())
}
pub(crate) fn heading(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(20.))
        .line_height(px(27.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.into())
}
pub(crate) fn action(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Stateful<Div> {
    ui::button(id, text)
}
pub(crate) fn chip(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    selected: bool,
) -> Stateful<Div> {
    action(id, text)
        .when(selected, |d| {
            d.bg(ui::tokens::accent_soft())
                .text_color(ui::tokens::accent())
                .border_color(ui::tokens::accent_line())
        })
        .when(!selected, |d| d.text_color(muted()))
}
pub(crate) fn empty(glyph: &'static str, title: &'static str, desc: &'static str) -> Div {
    ui::empty_state(glyph, title, desc)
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
        .border_color(ui::tokens::border_soft())
        .bg(ui::tokens::subtle())
        .px(px(20.))
        .py(px(16.))
        .gap(px(12.))
        .overflow_hidden()
}
/// Width of the download detail sheet; the result list reserves the same amount
/// so rows never lay out wider than their viewport.
pub(crate) fn search_panel_width(compact: bool) -> f32 {
    if compact { 280. } else { 320. }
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
            &self.settings.download_sources,
            &self.search_source_filter,
            self.settings.search_sort,
            &self.search_query,
        );
        let count = indices.len();
        let panel_open = self
            .selected_search
            .and_then(|index| self.results.get(index))
            .is_some_and(|song| self.source_enabled(song.platform));
        let row_width = (self.workspace_width
            - if panel_open {
                search_panel_width(self.compact_layout)
            } else {
                0.
            })
        .max(160.);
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
                            .w(px(row_width))
                            .px(px(20.))
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .border_b_1()
                            .border_color(line())
                            .cursor_pointer()
                            .when(this.selected_search == Some(index), |d| {
                                d.bg(ui::tokens::accent_soft())
                            })
                            .hover(|s| s.bg(surface()))
                            .child(
                                div()
                                    .size(px(34.))
                                    .flex_none()
                                    .rounded(px(ui::metrics::RADIUS_CONTROL))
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
                                    .gap(px(2.))
                                    .child(
                                        div()
                                            .text_size(px(13.))
                                            .line_height(px(18.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .line_clamp(2)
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
        let list = ui::list_viewport(
            &self.scrollers.search_motion,
            &self.scrollers.search_bar,
            &self.scrollers.search,
            None,
            None,
            list.track_scroll(self.scrollers.search.clone())
                .into_any_element(),
        );
        div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .child(ui::page_header(
                "寻找下一首好音乐",
                Some("选择来源并确认音质，再放入下载队列".into()),
                vec![label(format!("{count} 首歌曲")).into_any_element()],
            ))
            .child(
                div()
                    .px(px(ui::metrics::GUTTER))
                    .pb(px(14.))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div().flex_1().max_w(px(520.)).min_w_0().child(
                                    TextInput::new(&self.search_input)
                                        .h(px(34.))
                                        .prefix(ui::icon("search", 16., muted())),
                                ),
                            )
                            .child(
                                ui::button(
                                    "search-submit",
                                    if self.search_busy {
                                        "搜索中…"
                                    } else {
                                        "搜索"
                                    },
                                )
                                .h(px(34.))
                                .min_w(px(72.))
                                .when(!self.search_busy, |d| {
                                    d.on_click(cx.listener(|this, _, _, cx| this.search(cx)))
                                }),
                            ),
                    )
                    .child(self.search_source_filter_button(cx)),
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
        let panel_width = search_panel_width(self.compact_layout);
        // Leave a right gutter wide enough for the overlaid scrollbar, so a
        // full-width line never clips on the panel edge.
        let detail_width = panel_width - 56.;
        let selected_detail = song
            .qualities()
            .iter()
            .find(|option| option.id == quality)
            .map(|option| option.label.to_string())
            .unwrap_or_default();
        let content = div()
            .id("download-detail-content")
            .w_full()
            .max_w(px(detail_width))
            .min_w_0()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .text_size(px(15.))
                    .line_height(px(22.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .line_clamp(3)
                    .child(song.title.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(label(song.artist.clone()))
                    .child(label(format!("{} · {}", song.album, song.source_label()))),
            )
            .child(
                div()
                    .mt(px(6.))
                    .text_size(px(11.))
                    .line_height(px(16.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(ui::tokens::text_tertiary())
                    .child("音质 · 自动检查实际可用档位"),
            )
            .child(
                div().flex().flex_wrap().gap(px(8.)).children(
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
                                format!("{}{suffix}", option.label),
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
            .child(label(if selected_detail.is_empty() {
                size
            } else {
                format!("{selected_detail} · {size}")
            }))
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
            .w(px(panel_width))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(18.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ui::tokens::text_tertiary())
                            .child("下载详情"),
                    )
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
    pub(crate) fn render_queue(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .relative()
            .children(ui::layout_probe("queue"))
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .child(ui::page_header(
                "好音乐，即将就绪",
                Some("下载进度、文件大小与保存位置".into()),
                vec![
                    label(format!(
                        "{} 个任务 · {} 个完成",
                        self.downloads.len(),
                        self.downloads
                            .iter()
                            .filter(|i| i.done && !i.failed)
                            .count()
                    ))
                    .into_any_element(),
                ],
            ))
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
                            .px(px(ui::metrics::GUTTER))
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
                                    .py(px(14.))
                                    .border_b_1()
                                    .border_color(line())
                                    .flex()
                                    .flex_col()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(12.))
                                            .child(
                                                div()
                                                    .size(px(32.))
                                                    .flex_none()
                                                    .rounded(px(ui::metrics::RADIUS_CONTROL))
                                                    .bg(surface())
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .child(ui::icon(
                                                        "music-2",
                                                        17.,
                                                        ui::tokens::text_secondary(),
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(2.))
                                                    .child(
                                                        div()
                                                            .text_size(px(13.))
                                                            .line_height(px(20.))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .truncate()
                                                            .child(format!(
                                                                "{} · {}",
                                                                item.song.title, item.song.artist
                                                            )),
                                                    )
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
                                                            ui::tokens::danger()
                                                        } else {
                                                            ui::tokens::accent()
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
        ui::status_bar(self.status.clone(), Vec::new())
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
    /// Inline checklist that only hides sources in the result list; whether a
    /// source is queried at all stays in settings. Stays open while ticking.
    fn search_source_filter_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let options = crate::source_filter::download_options(&self.settings);
        let filter = self.search_source_filter.clone();
        let visible = options
            .iter()
            .filter(|(key, _)| filter.visible(key))
            .count();
        let label = format!("来源 {visible}/{}", options.len());
        let open = self.search_source_menu_open;
        let mut rows: Vec<AnyElement> = Vec::new();
        rows.push(
            ui::checkbox("search-filter-all", "全部来源", !filter.any_hidden())
                .w(px(150.))
                .on_click(cx.listener(|_, _, window, cx| {
                    window.dispatch_action(
                        Box::new(crate::source_filter::ToggleSourceFilter {
                            scope: 0,
                            key: String::new(),
                        }),
                        cx,
                    );
                }))
                .into_any_element(),
        );
        for (index, (key, name)) in options.iter().enumerate() {
            let key = key.clone();
            rows.push(
                ui::checkbox(
                    ("search-filter-source", index),
                    name.clone(),
                    filter.visible(&key),
                )
                .w(px(150.))
                .on_click(cx.listener(move |_, _, window, cx| {
                    window.dispatch_action(
                        Box::new(crate::source_filter::ToggleSourceFilter {
                            scope: 0,
                            key: key.clone(),
                        }),
                        cx,
                    );
                }))
                .into_any_element(),
            );
        }
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(6.))
            .children(ui::layout_probe("search-source-filter"))
            .child(
                ui::source_filter_trigger("search-source-filter-button", label, open).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.search_source_menu_open = !this.search_source_menu_open;
                        cx.notify();
                    }),
                ),
            )
            .when(open, |d| {
                d.child(div().w(px(330.)).child(ui::source_filter_panel(rows)))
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
        let Some(path) = self.selected_paths.iter().next().cloned() else {
            self.status = "先选择歌曲，再选择操作".into();
            cx.notify();
            return;
        };
        if find && self.selected_paths.len() != 1 {
            self.status = "手动匹配一次选择一首歌曲；多首请使用自动匹配".into();
            cx.notify();
            return;
        }
        if let Some(track) = self.library_track(&path).cloned() {
            self.begin_library_editor(track, find, window, cx);
            return;
        }
        // A page that was evicted from the bounded cache: read its summary off
        // the UI thread, then open the editor if the selection did not change.
        self.status = "正在读取歌曲信息…".into();
        let task = self
            .runtime
            .spawn_blocking(move || library::read_track_summary(&path));
        let selected = self.selected_paths.iter().next().cloned();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(track)) = task.await else {
                let _ = this.update(cx, |this, cx| {
                    this.show_toast("无法读取歌曲信息", true, cx);
                });
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                let path = track.path.clone();
                this.insert_library_cache(track.clone());
                if selected.as_ref() != Some(&path) {
                    return;
                }
                this.begin_library_editor(track, find, window, cx);
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn begin_library_editor(
        &mut self,
        track: library::LibraryTrack,
        find: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editor_matching = find;
        self.close_overlay(crate::overlays::Overlay::MatchPicker, cx);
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
