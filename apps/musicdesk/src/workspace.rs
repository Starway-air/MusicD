//! Consistent quiet.md-style workspaces built from the shared primitives and GPUI lists.
use crate::*;
use gpui::{prelude::*, *};
use gpui_component::scroll::ScrollableElement;
use gpui_component::{popup_menu::PopupMenuExt, tooltip::Tooltip};

// Match track_segment inside the 1 px border and 2 px padding.
pub(crate) const LIBRARY_TOOL_SIZE: f32 = ui::metrics::CONTROL_H - 6.;

#[derive(Clone, PartialEq, serde::Deserialize, Action)]
#[action(no_json)]
pub(crate) struct LibraryOrdering {
    pub index: usize,
}
#[derive(Clone, PartialEq, serde::Deserialize, Action)]
#[action(no_json)]
pub(crate) struct LibraryHealthAction {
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
pub(crate) fn chip(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    selected: bool,
) -> Stateful<Div> {
    ui::choice_chip(id, text, selected)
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
        let mut indices = search_order::ordered_indices(
            &self.results,
            &self.settings.download_sources,
            &self.search_source_filter,
            self.settings.search_sort,
            &self.search_query,
        );
        let mut unplayable_in_view = 0;
        if !self.unplayable_songs.is_empty() {
            indices.retain(|&idx| {
                let unavailable = self.unplayable_songs.contains(&self.results[idx].key());
                unplayable_in_view += usize::from(unavailable);
                !self.hide_unplayable_search || !unavailable
            });
        }
        let count = indices.len();
        let unhealthy_plugins: Vec<_> = plugins::unhealthy_plugins(3)
            .into_iter()
            .filter(|h| !self.dismissed_plugin_warnings.contains(&h.health_key))
            .collect();
        let panel_open = self
            .selected_search
            .and_then(|index| self.results.get(index))
            .is_some_and(|song| self.song_source_enabled(song));
        let row_width = (self.workspace_width
            - if panel_open {
                search_panel_width(self.compact_layout)
            } else {
                0.
            })
        .max(160.);
        let narrow_row = row_width < 360.;
        let view = cx.entity().downgrade();
        let list = uniform_list("search-results", count, move |range, _, cx| {
            view.update(cx, |this, cx| {
                range
                    .map(|row| {
                        let index = indices[row];
                        let song = &this.results[index];
                        let song_for_play = song.clone();
                        let source: SharedString = song.source_label().into();
                        let playing_this = this.is_auditioning_key(&song.key());
                        div()
                            .id(("song", index))
                            .h(px(68.))
                            .w_full()
                            .pl(px(if narrow_row { 12. } else { 20. }))
                            .pr(px(if narrow_row {
                                ui::metrics::SCROLLBAR_GUTTER
                            } else {
                                26.
                            }))
                            .flex()
                            .items_center()
                            .gap(px(if narrow_row { 8. } else { 12. }))
                            .border_b_1()
                            .border_color(line())
                            .cursor_pointer()
                            .when(this.selected_search == Some(index), |d| {
                                d.bg(ui::tokens::accent_soft())
                            })
                            .hover(|s| s.bg(surface()))
                            .child(
                                div()
                                    .id(("song-audition", index))
                                    .size(px(ui::metrics::CONTROL_H))
                                    .flex_none()
                                    .rounded(px(ui::metrics::RADIUS_CONTROL))
                                    .bg(if playing_this {
                                        ui::tokens::accent_soft()
                                    } else {
                                        surface()
                                    })
                                    .border_1()
                                    .border_color(if playing_this {
                                        ui::tokens::accent_line()
                                    } else {
                                        transparent_black().into()
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(ui::tokens::accent_soft()))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.audition_search_song(song_for_play.clone(), cx);
                                    }))
                                    .child(ui::icon(
                                        if playing_this { "pause" } else { "play" },
                                        16.,
                                        if playing_this {
                                            ui::tokens::accent()
                                        } else {
                                            muted()
                                        },
                                    )),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .relative()
                                    .when(row == 0, |d| {
                                        d.children(ui::layout_probe("search-song-info"))
                                    })
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(ui::overflow_text(
                                        ("search-song-title", index),
                                        song.title.clone(),
                                        13.,
                                        FontWeight::MEDIUM,
                                        ui::tokens::text(),
                                        None,
                                        true,
                                    ))
                                    .child(ui::overflow_text(
                                        ("search-song-meta", index),
                                        if song.album.trim().is_empty() {
                                            song.artist.clone()
                                        } else {
                                            format!("{} · {}", song.artist, song.album)
                                        },
                                        12.,
                                        FontWeight::NORMAL,
                                        muted(),
                                        None,
                                        true,
                                    )),
                            )
                            .child(
                                div()
                                    .max_w(px((row_width * 0.30).min(148.)))
                                    .min_w_0()
                                    .flex_none()
                                    .flex()
                                    .flex_col()
                                    .items_end()
                                    .gap_1()
                                    .child(
                                        label(source.clone())
                                            .id(("search-song-source", index))
                                            .max_w_full()
                                            .truncate()
                                            .tooltip(ui::components::tooltip_badge(source)),
                                    )
                                    .child(label(song.duration_text())),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let Some(song) = this.results.get(index).cloned() else {
                                    return;
                                };
                                this.selected_search = Some(index);
                                let quality = this
                                    .quality_by_song
                                    .get(&song.key())
                                    .cloned()
                                    .unwrap_or_else(|| default_quality(&song));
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
            list.track_scroll(&self.scrollers.search).into_any_element(),
        );
        div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .child(ui::page_header(
                "音乐搜索",
                Some("筛选音源并确认音质后加入下载队列".into()),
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
                            .w_full()
                            .min_w_0()
                            .relative()
                            .children(ui::layout_probe("search-toolbar"))
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex_1()
                                    .flex_basis(px(156.))
                                    .max_w(px(520.))
                                    .min_w_0()
                                    .relative()
                                    .children(ui::layout_probe("search-input"))
                                    .child(
                                        ui::form_input(&self.search_input)
                                            .prefix(ui::icon("search", 16., muted())),
                                    ),
                            )
                            .child(
                                ui::icon_button_primary(
                                    "search-submit",
                                    "search",
                                    if self.search_busy {
                                        "搜索中…"
                                    } else {
                                        "搜索"
                                    },
                                    !self.search_busy,
                                )
                                .size(px(ui::metrics::CONTROL_H))
                                .when(!self.search_busy, |d| {
                                    d.on_click(cx.listener(|this, _, _, cx| this.search(cx)))
                                }),
                            )
                            .child(self.search_source_filter_button(cx))
                            .when(unplayable_in_view > 0 || !self.unplayable_songs.is_empty(), |d| {
                                d.child(
                                    ui::icon_button_active(
                                        "search-toggle-unplayable",
                                        if self.hide_unplayable_search {
                                            "eye-off"
                                        } else {
                                            "eye"
                                        },
                                        if self.hide_unplayable_search {
                                            format!(
                                                "已隐藏 {unplayable_in_view} 首不可用歌曲（点击显示全部）"
                                            )
                                        } else {
                                            format!(
                                                "正在显示 {unplayable_in_view} 首不可用歌曲（点击隐藏）"
                                            )
                                        },
                                        self.hide_unplayable_search,
                                    )
                                    .size(px(ui::metrics::CONTROL_H))
                                    .relative()
                                    .children(ui::layout_probe("search-unavailable-toggle"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.hide_unplayable_search = !this.hide_unplayable_search;
                                        cx.notify();
                                    })),
                                )
                            }),
                    )
                    .when(!unhealthy_plugins.is_empty(), |d| {
                        let warnings = unhealthy_plugins.into_iter().enumerate().map(|(wi, health)| {
                            let pid = health.plugin_id.clone();
                            let sub_code = health.sub_source_code.clone();
                            let hkey = health.health_key.clone();
                            let pname = health.plugin_name.clone();
                            let dismiss_id = health.health_key.clone();
                            let disable_label = if health.sub_source_code.is_some() {
                                "禁用此子音源"
                            } else {
                                "立即禁用"
                            };
                            div()
                                .id(ElementId::Name(format!("search-unhealthy-plugin-{wi}").into()))
                                .w_full()
                                .min_w_0()
                                .flex_none()
                                .px(px(12.))
                                .py(px(8.))
                                .rounded(px(ui::metrics::RADIUS_CONTROL))
                                .border_1()
                                .border_color(ui::tokens::danger())
                                .bg(ui::tokens::danger_soft())
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(200.))
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.))
                                        .child(
                                            div()
                                                .text_size(px(12.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(ui::tokens::danger())
                                                .child(format!(
                                                    "音源「{}」已连续失效 {} 次，建议禁用以节省搜索和下载时间",
                                                    health.plugin_name, health.consecutive_failures
                                                )),
                                        )
                                        .when(!health.last_error.is_empty(), |d| {
                                            d.child(
                                                div()
                                                    .text_size(px(11.))
                                                    .text_color(muted())
                                                    .truncate()
                                                    .child(format!("最近错误：{}", health.last_error)),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.))
                                        .child(
                                            ui::icon_button_danger(
                                                ElementId::Name(format!("search-disable-plugin-{wi}").into()),
                                                "ban",
                                                disable_label,
                                            )
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.disable_unhealthy_plugin(
                                                    pid.clone(),
                                                    sub_code.clone(),
                                                    hkey.clone(),
                                                    pname.clone(),
                                                    cx,
                                                );
                                            })),
                                        )
                                        .child(
                                            ui::icon_button(
                                                ElementId::Name(format!("search-dismiss-plugin-{wi}").into()),
                                                "x",
                                                "暂不提醒",
                                            )
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.dismissed_plugin_warnings.insert(dismiss_id.clone());
                                                cx.notify();
                                            })),
                                        ),
                                )
                        });
                        // Keep the detail footer reachable even when several sources fail at once.
                        d.child(
                            div()
                                .id("search-source-warnings")
                                .w_full()
                                .min_w_0()
                                .max_h(px((self.workspace_height * 0.16).clamp(80., 160.)))
                                .flex_none()
                                .flex()
                                .flex_col()
                                .gap(px(8.))
                                .overflow_y_scroll()
                                .children(warnings),
                        )
                    }),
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
                                        "正在搜索…"
                                    } else {
                                        "输入歌名或歌手搜索"
                                    },
                                    "可在工具栏筛选已导入音源",
                                ))
                            }),
                    )
                    .when_some(
                        self.selected_search
                            .and_then(|idx| self.results.get(idx).map(|s| (idx, s.clone())))
                            .filter(|(_, s)| self.song_source_enabled(s)),
                        |d, (idx, song)| {
                            d.child(ui::slide_panel(
                                "search-detail-slide",
                                true,
                                idx,
                                self.search_detail(song, cx),
                            ))
                        },
                    ),
            )
            .child(self.status_bar())
    }
    fn search_detail(&self, song: Song, cx: &mut Context<Self>) -> Div {
        let quality = self
            .quality_by_song
            .get(&song.key())
            .cloned()
            .unwrap_or_else(|| default_quality(&song));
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
        let supported_qualities = crate::plugins::bridge::supported_qualities(&song);
        let selected_detail = supported_qualities
            .iter()
            .find(|option| option.id.as_ref() == quality)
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
            .child({
                let src = song.source_label();
                let album_summary = if song.album.trim().is_empty() {
                    src.clone()
                } else {
                    format!("{} · {src}", song.album)
                };
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        ui::overflow_text(
                            "search-detail-title",
                            song.title.clone(),
                            15.,
                            FontWeight::SEMIBOLD,
                            ui::tokens::text(),
                            None,
                            false, // The summary below owns this title's tooltip, even on overflow.
                        )
                        .tooltip({
                            let title = song.title.clone();
                            let artist = song.artist.clone();
                            let album = song.album.clone();
                            move |_, cx| {
                                let summary = if album.trim().is_empty() {
                                    format!("{title}\n歌手：{artist}\n来源：{src}")
                                } else {
                                    format!("{title}\n歌手：{artist}\n专辑：{album}\n来源：{src}")
                                };
                                cx.new(|_| Tooltip::new(summary)).into()
                            }
                        }),
                    )
                    .child(ui::overflow_text(
                        "search-detail-artist",
                        song.artist.clone(),
                        12.,
                        FontWeight::NORMAL,
                        muted(),
                        None,
                        true,
                    ))
                    .child(ui::overflow_text(
                        "search-detail-album",
                        album_summary,
                        12.,
                        FontWeight::NORMAL,
                        muted(),
                        None,
                        true,
                    ))
            })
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
                    supported_qualities
                        .iter()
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
                            let id = option.id.as_ref().to_owned();
                            chip(
                                ElementId::Name(format!("quality-{}", option.id).into()),
                                format!("{}{suffix}", option.label),
                                quality == option.id.as_ref(),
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
                !supported_qualities.is_empty()
                    && supported_qualities.iter().all(|q| {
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
                supported_qualities.iter().any(|q| {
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
                    .child(
                        content
                            .pr(px(ui::metrics::SCROLLBAR_GUTTER))
                            .overflow_y_scrollbar(),
                    ),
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
                    .child({
                        let song_audition = song.clone();
                        let playing_now = self.is_auditioning_key(&song.key());
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                ui::icon_button_active(
                                    "audition-selected-song",
                                    if playing_now { "pause" } else { "play" },
                                    if playing_now {
                                        "暂停试听"
                                    } else {
                                        "试听该歌曲"
                                    },
                                    playing_now,
                                )
                                .size(px(ui::metrics::PRIMARY_H))
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.audition_search_song(song_audition.clone(), cx);
                                    },
                                )),
                            )
                            .child(
                                ui::primary_button_state(
                                    "download-selected",
                                    "download",
                                    if ready {
                                        "加入下载队列"
                                    } else {
                                        "等待音质确认"
                                    },
                                    ready,
                                )
                                .flex_1()
                                .relative()
                                .children(ui::layout_probe("download-button"))
                                .when(ready, |d| {
                                    d.on_click(cx.listener(move |this, _, _, cx| {
                                        this.download_song(song.clone(), quality.clone(), cx)
                                    }))
                                }),
                            )
                    }),
            )
    }
    pub(crate) fn render_queue(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let finished_count = self
            .downloads
            .iter()
            .filter(|i| i.done && !i.failed)
            .count();
        let clearable_count = self.downloads.iter().filter(|i| i.done).count();
        let mut header_actions: Vec<AnyElement> = vec![
            label(format!(
                "{} 个任务 · {} 个完成",
                self.downloads.len(),
                finished_count
            ))
            .into_any_element(),
        ];
        if clearable_count > 0 {
            header_actions.push(
                ui::icon_button("queue-clear-done", "trash-2", "清空已完成 / 失败任务")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.downloads.retain(|item| !item.done);
                        let msg = format!("已清空 {clearable_count} 条已结束的下载记录");
                        this.status = msg.clone();
                        this.show_toast(&msg, false, cx);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        div()
            .relative()
            .children(ui::layout_probe("queue"))
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .child(ui::page_header(
                "下载队列",
                Some("下载进度、大小与保存位置".into()),
                header_actions,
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
                            .w_full()
                            .min_w_0()
                            .pl(px(ui::metrics::GUTTER))
                            .pr(px(ui::metrics::GUTTER + ui::metrics::SCROLLBAR_GUTTER))
                            .when(self.downloads.is_empty(), |d| {
                                d.child(empty("download", "队列为空", "从搜索页选择歌曲加入下载"))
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
                                            .gap(px(8.))
                                            .child(
                                                div()
                                                    .size(px(ui::metrics::CONTROL_H))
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
                                                    .child(ui::overflow_text(
                                                        ("queue-song-title", index),
                                                        format!(
                                                            "{} · {}",
                                                            item.song.title, item.song.artist
                                                        ),
                                                        13.,
                                                        FontWeight::MEDIUM,
                                                        ui::tokens::text(),
                                                        None,
                                                        true,
                                                    ))
                                                    .child(ui::overflow_text(
                                                        ("queue-song-status", index),
                                                        format!(
                                                            "{} · {} · {}",
                                                            item.song.source_label(),
                                                            item.quality,
                                                            item.status
                                                        ),
                                                        12.,
                                                        FontWeight::NORMAL,
                                                        muted(),
                                                        None,
                                                        true,
                                                    )),
                                            )
                                            .when(!item.done, |d| {
                                                d.child(
                                                    ui::icon_button(
                                                        ("cancel-download", index),
                                                        "x",
                                                        "取消下载",
                                                    )
                                                    .size(px(ui::metrics::CONTROL_H))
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
                                                    .size(px(ui::metrics::CONTROL_H))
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
                                                    .size(px(ui::metrics::CONTROL_H))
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
                                                    .size(px(ui::metrics::CONTROL_H))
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
                            .overflow_y_scrollbar(),
                    ),
            )
            .child(self.status_bar())
    }
    fn status_bar(&self) -> Div {
        ui::status_bar(self.status.clone(), Vec::new())
    }
    pub(crate) fn library_health_menu(&self) -> impl IntoElement {
        use crate::library_health::HealthFilter;
        use gpui_component::Selectable;
        let selected = self.library_health_filter;
        let redundant_count: usize = self
            .library_duplicate_groups
            .iter()
            .map(|g| g.redundant.len())
            .sum();
        let tooltip = match selected {
            HealthFilter::All => "体检筛选",
            HealthFilter::MissingCover => "体检筛选：缺封面",
            HealthFilter::MissingLyrics => "体检筛选：缺歌词",
            HealthFilter::MissingArtistOrAlbum => "体检筛选：缺歌手/专辑",
            HealthFilter::Duplicates => "体检筛选：重复曲目",
        };
        ui::SelectButton::icon_only("library-health-menu", "sliders-horizontal", tooltip)
            .size(px(LIBRARY_TOOL_SIZE))
            .selected(selected != HealthFilter::All)
            .popup_menu(move |mut menu, _, _| {
                for (index, filter) in [
                    HealthFilter::All,
                    HealthFilter::MissingCover,
                    HealthFilter::MissingLyrics,
                    HealthFilter::MissingArtistOrAlbum,
                    HealthFilter::Duplicates,
                ]
                .into_iter()
                .enumerate()
                {
                    menu = menu.menu_with_check(
                        filter.label(),
                        filter == selected,
                        Box::new(LibraryHealthAction { index }),
                    );
                }
                if selected == HealthFilter::Duplicates && redundant_count > 0 {
                    menu = menu.separator().menu(
                        format!("选中 {redundant_count} 首低质重复曲目"),
                        Box::new(LibraryHealthAction { index: 5 }),
                    );
                }
                menu
            })
    }

    pub(crate) fn library_sort_menu(&self) -> impl IntoElement {
        let selected = self.settings.library_sort;
        let descending = self.settings.library_sort_descending;
        ui::SelectButton::icon_only("library-sort-menu", "arrow-down-a-z", "排序方式")
            .size(px(LIBRARY_TOOL_SIZE))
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
        let all_checked =
            !options.is_empty() && filter.all_visible(options.iter().map(|(key, _)| key.as_str()));
        struct PluginFilterGroup {
            id: String,
            title: String,
            items: Vec<(String, String)>,
        }
        let mut grouped: Vec<PluginFilterGroup> = Vec::new();
        let mut standalone: Vec<(String, String)> = Vec::new();
        let summaries = crate::plugins::summaries();
        for (key, full_name) in &options {
            if let Some((pid, code)) = crate::plugins::split_sub_source_key(key) {
                let plugin = summaries.plugins.iter().find(|p| p.id == pid);
                let plugin_title = plugin
                    .map(|p| p.display_name().to_owned())
                    .unwrap_or_else(|| pid.to_owned());
                let short_label = plugin
                    .and_then(|p| p.source_entry(code).map(|(_, obj)| obj))
                    .map(|obj| crate::plugins::sub_source_label(code, Some(obj)))
                    .unwrap_or_else(|| crate::plugins::sub_source_label(code, None));
                if let Some(group) = grouped.iter_mut().find(|g| g.id == pid) {
                    group.items.push((key.clone(), short_label));
                } else {
                    grouped.push(PluginFilterGroup {
                        id: pid.to_owned(),
                        title: plugin_title,
                        items: vec![(key.clone(), short_label)],
                    });
                }
            } else {
                standalone.push((key.clone(), full_name.clone()));
            }
        }
        let mut sections: Vec<ui::SourceFilterSection> = Vec::new();
        for (gi, group) in grouped.into_iter().enumerate() {
            let group_title = group.title;
            let items = group.items;
            let group_keys: Vec<String> = items.iter().map(|(k, _)| k.clone()).collect();
            let group_visible = group_keys.iter().filter(|k| filter.visible(k)).count();
            let group_all = group_visible == group_keys.len();
            let toggle_keys = group_keys.clone();
            let header_action = (group_keys.len() > 1).then(|| {
                ui::icon_button_active(
                    ("search-filter-group-toggle", gi),
                    "list-checks",
                    if group_all {
                        "取消勾选本组"
                    } else {
                        "全选本组"
                    },
                    group_all,
                )
                .size(px(24.))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this
                        .search_source_filter
                        .all_visible(toggle_keys.iter().map(String::as_str))
                    {
                        for k in &toggle_keys {
                            if this.search_source_filter.visible(k) {
                                this.search_source_filter.toggle(k);
                            }
                        }
                    } else {
                        for k in &toggle_keys {
                            if !this.search_source_filter.visible(k) {
                                this.search_source_filter.toggle(k);
                            }
                        }
                    }
                    cx.notify();
                }))
                .into_any_element()
            });
            let rows = items
                .into_iter()
                .enumerate()
                .map(|(ii, (key, name))| {
                    let toggle_key = key.clone();
                    ui::filter_chip(
                        ("search-filter-source", gi * 64 + ii),
                        name,
                        filter.visible(&key),
                    )
                    .on_click(cx.listener(move |_, _, window, cx| {
                        window.dispatch_action(
                            Box::new(crate::source_filter::ToggleSourceFilter {
                                scope: 0,
                                key: toggle_key.clone(),
                            }),
                            cx,
                        );
                    }))
                    .into_any_element()
                })
                .collect();
            sections.push(ui::SourceFilterSection {
                title: group_title,
                subtitle: Some(format!("{group_visible}/{}", group_keys.len())),
                header_action,
                rows,
            });
        }
        if !standalone.is_empty() {
            let count = standalone.len();
            let visible_count = standalone.iter().filter(|(k, _)| filter.visible(k)).count();
            let rows = standalone
                .into_iter()
                .enumerate()
                .map(|(si, (key, name))| {
                    let toggle_key = key.clone();
                    ui::filter_chip(("search-filter-standalone", si), name, filter.visible(&key))
                        .on_click(cx.listener(move |_, _, window, cx| {
                            window.dispatch_action(
                                Box::new(crate::source_filter::ToggleSourceFilter {
                                    scope: 0,
                                    key: toggle_key.clone(),
                                }),
                                cx,
                            );
                        }))
                        .into_any_element()
                })
                .collect();
            sections.push(ui::SourceFilterSection {
                title: "其他音源".into(),
                subtitle: Some(format!("{visible_count}/{count}")),
                header_action: None,
                rows,
            });
        }
        let select_all_btn = ui::icon_button_active(
            "search-filter-all",
            "list-checks",
            if all_checked {
                "全部取消勾选"
            } else {
                "全部勾选"
            },
            all_checked,
        )
        .size(px(24.))
        .on_click(cx.listener(|_, _, window, cx| {
            window.dispatch_action(
                Box::new(crate::source_filter::ToggleSourceFilter {
                    scope: 0,
                    key: String::new(),
                }),
                cx,
            );
        }))
        .into_any_element();
        div()
            .relative()
            .flex_none()
            .children(ui::layout_probe("search-source-filter"))
            .child(
                ui::source_filter_trigger("search-source-filter-button", label, open)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.search_source_menu_open = !open;
                            cx.notify();
                        }),
                    ),
            )
            .when(open, |d| {
                let panel = div()
                    .id("search-source-filter-floating")
                    .w(px(340.))
                    .occlude()
                    .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                        this.search_source_menu_open = false;
                        cx.notify();
                    }))
                    .child(ui::grouped_source_filter_panel(
                        "search-filter-scroll",
                        format!("{visible}/{}", options.len()),
                        all_checked,
                        select_all_btn,
                        sections,
                    ));
                d.child(ui::filter_popover(
                    Anchor::TopLeft,
                    ui::fade_panel("search-source-filter-panel", self.anim.popover_seq, panel),
                ))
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
                if this.page != Page::Library
                    || !this.selected_paths.contains(&path)
                    || (find && this.selected_paths.len() != 1)
                {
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
    pub workbench_steps: ScrollHandle,
    pub workbench_graph: ScrollHandle,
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
            workbench_steps: Default::default(),
            workbench_graph: Default::default(),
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
            search_bar: Default::default(),
            library_bar: Default::default(),
            workbench_bar: Default::default(),
            workbench_flows_bar: Default::default(),
            lyrics_bar: Default::default(),
        }
    }
}
