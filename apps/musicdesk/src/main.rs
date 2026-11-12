#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod domain;
mod download;
mod layout;
mod library;
mod preferences;
mod provider;
mod settings;
mod ui;

use domain::Song;
use gpui::{
    App, Application, Bounds, Context, Entity, IntoElement, Subscription, Window, WindowAppearance,
    WindowBackgroundAppearance, WindowBounds, WindowOptions, div, prelude::*, px, rgb, rgba, size,
};
use gpui_component::{
    StyledExt,
    input::{InputState, TextInput},
    scroll::ScrollbarAxis,
};
use provider::ChkszProvider;
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::runtime::Runtime;

static DARK_MODE: AtomicBool = AtomicBool::new(false);

fn theme_color(light: u32, dark: u32) -> gpui::Rgba {
    rgb(if DARK_MODE.load(Ordering::Relaxed) {
        dark
    } else {
        light
    })
}

fn theme_rgba(light: u32, dark: u32) -> gpui::Rgba {
    rgba(if DARK_MODE.load(Ordering::Relaxed) {
        dark
    } else {
        light
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Search,
    Queue,
    Library,
    Settings,
}

struct MusicDesk {
    focus_handle: gpui::FocusHandle,
    search_input: Entity<InputState>,
    key_input: Entity<InputState>,
    title_input: Entity<InputState>,
    artist_input: Entity<InputState>,
    album_input: Entity<InputState>,
    lyrics_input: Entity<InputState>,
    runtime: Arc<Runtime>,
    api_key: Option<String>,
    page: Page,
    results: Vec<Song>,
    enabled_sources: [bool; 3],
    quality_by_song: HashMap<String, String>,
    library_tracks: Vec<library::LibraryTrack>,
    selected_library_path: Option<std::path::PathBuf>,
    library_fields: [bool; 4],
    downloads: Vec<String>,
    status: String,
    settings: settings::AppSettings,
    dark_mode: bool,
    settings_page: preferences::SettingsPage,
    page_before_settings: Page,
    show_licenses: bool,
    _appearance_subscription: Subscription,
}

impl MusicDesk {
    fn search(&mut self, cx: &mut Context<Self>) {
        let keyword = self.search_input.read(cx).value().to_string();
        let Some(key) = self.api_key.clone() else {
            self.status = "请先在设置中填写 ChKSz API Key".into();
            cx.notify();
            return;
        };
        if keyword.trim().is_empty() {
            self.status = "请输入歌名或歌手".into();
            cx.notify();
            return;
        }
        self.status = "正在搜索网易云、QQ 音乐和酷狗…".into();
        self.results.clear();
        let provider = ChkszProvider::new(key);
        let task = self.runtime.spawn(async move {
            match provider {
                Ok(provider) => provider.search_all(&keyword).await,
                Err(error) => Err(error),
            }
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(Ok((songs, failures))) => {
                        this.results = songs;
                        this.status = if failures.is_empty() {
                            format!("找到 {} 首歌曲", this.results.len())
                        } else {
                            format!(
                                "找到 {} 首歌曲；{} 个来源不可用",
                                this.results.len(),
                                failures.len()
                            )
                        };
                    }
                    Ok(Err(error)) => this.status = error.to_string(),
                    Err(_) => this.status = "搜索任务异常退出".into(),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn download_song(&mut self, song: Song, quality_id: String, cx: &mut Context<Self>) {
        let Some(key) = self.api_key.clone() else {
            self.status = "请先在设置中填写 ChKSz API Key".into();
            cx.notify();
            return;
        };
        let label = format!("{} - {}", song.title, song.artist);
        self.downloads.push(format!("{label} · 解析中"));
        let item_index = self.downloads.len() - 1;
        let directory = self.settings.download_directory.clone();
        let auto_tag = self.settings.auto_tag_downloads;
        let embed_lyrics = self.settings.embed_lyrics;
        let save_lrc = self.settings.save_sidecar_lrc;
        let runtime = self.runtime.clone();
        let task = runtime.spawn(async move {
            let provider = ChkszProvider::new(key)?;
            let mut descriptor = provider.resolve(&song, &quality_id).await?;
            if auto_tag {
                let lyrics = provider.lyrics(&descriptor.song).await.unwrap_or_default();
                if let Some(candidate) = domain::best_lyrics(lyrics.into_iter().chain(
                    descriptor.embedded_lyrics.clone().map(|text| {
                        let word_synchronized = domain::looks_word_synchronized(&text);
                        domain::LyricCandidate {
                            text,
                            word_synchronized,
                            translated: false,
                        }
                    }),
                )) {
                    descriptor.embedded_lyrics = Some(candidate.text);
                }
            }
            let manager = download::DownloadManager::new(3)?;
            let path = manager.download(&descriptor, &directory, |_, _| {}).await?;
            if auto_tag {
                let metadata = library::TrackMetadata {
                    title: descriptor.song.title.clone(),
                    artist: descriptor.song.artist.clone(),
                    album: descriptor.song.album.clone(),
                    lyrics: descriptor.embedded_lyrics.clone().unwrap_or_default(),
                    ..Default::default()
                };
                let fields = if embed_lyrics && !metadata.lyrics.is_empty() {
                    vec![
                        library::MetadataField::Title,
                        library::MetadataField::Artist,
                        library::MetadataField::Album,
                        library::MetadataField::Lyrics,
                    ]
                } else {
                    vec![
                        library::MetadataField::Title,
                        library::MetadataField::Artist,
                        library::MetadataField::Album,
                    ]
                };
                library::write_selected_fields(&path, &metadata, &fields)?;
                if save_lrc && !metadata.lyrics.is_empty() {
                    tokio::fs::write(library::sidecar_lrc_path(&path), &metadata.lyrics).await?;
                }
            }
            Ok::<_, anyhow::Error>(path)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(item) = this.downloads.get_mut(item_index) {
                    *item = match result {
                        Ok(Ok(path)) => format!("{} · 已完成 · {}", label, path.display()),
                        Ok(Err(error)) => format!("{} · 失败 · {}", label, error),
                        Err(_) => format!("{} · 下载任务异常退出", label),
                    };
                }
                this.status = "下载队列已更新".into();
                cx.notify();
            });
        })
        .detach();
        self.page = Page::Queue;
        cx.notify();
    }

    fn import_library(&mut self, cx: &mut Context<Self>) {
        let Some(directory) = rfd::FileDialog::new().pick_folder() else {
            return;
        };
        let task = self
            .runtime
            .spawn_blocking(move || library::scan_directory(&directory));
        self.status = "正在扫描本地音乐文件…".into();
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(tracks) => {
                        this.library_tracks = tracks;
                        this.status = format!("已读取 {} 个音频文件", this.library_tracks.len());
                    }
                    Err(error) => this.status = format!("扫描文件夹失败: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn select_library_track(
        &mut self,
        track: library::LibraryTrack,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_library_path = Some(track.path.clone());
        let metadata = track.metadata;
        self.title_input.update(cx, |state, cx| {
            state.set_value(metadata.title, window, cx);
        });
        self.artist_input.update(cx, |state, cx| {
            state.set_value(metadata.artist, window, cx);
        });
        self.album_input.update(cx, |state, cx| {
            state.set_value(metadata.album, window, cx);
        });
        self.lyrics_input.update(cx, |state, cx| {
            state.set_value(metadata.lyrics, window, cx);
        });
        cx.notify();
    }

    fn apply_library_fields(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.selected_library_path.clone() else {
            self.status = "先选择一首本地歌曲".into();
            cx.notify();
            return;
        };
        let metadata = library::TrackMetadata {
            title: self.title_input.read(cx).value().to_string(),
            artist: self.artist_input.read(cx).value().to_string(),
            album: self.album_input.read(cx).value().to_string(),
            lyrics: self.lyrics_input.read(cx).value().to_string(),
            ..Default::default()
        };
        let fields = self.library_fields;
        let target_path = path.clone();
        let runtime = self.runtime.clone();
        let task = runtime.spawn_blocking(move || {
            let fields = [
                library::MetadataField::Title,
                library::MetadataField::Artist,
                library::MetadataField::Album,
                library::MetadataField::Lyrics,
            ]
            .into_iter()
            .zip(fields)
            .filter_map(|(field, selected)| selected.then_some(field))
            .collect::<Vec<_>>();
            library::write_selected_fields(&path, &metadata, &fields)?;
            library::read_track(&path)
        });
        self.status = "正在写入所选标签…".into();
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(Ok(updated)) => {
                        if let Some(track) = this
                            .library_tracks
                            .iter_mut()
                            .find(|track| track.path == target_path)
                        {
                            *track = updated;
                        }
                        this.status = "所选标签字段已写入音频文件".into();
                    }
                    Ok(Err(error)) => this.status = format!("写入标签失败: {error}"),
                    Err(error) => this.status = format!("标签任务异常退出: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

impl MusicDesk {
    fn render_search(
        &self,
        cx: &mut Context<Self>,
        muted: gpui::Rgba,
        ink: gpui::Rgba,
        accent: gpui::Rgba,
    ) -> impl IntoElement {
        let results = self
            .results
            .iter()
            .filter(|song| self.source_enabled(song.platform))
            .cloned()
            .map(|song| {
                let download_song = song.clone();
                let quality = self
                    .quality_by_song
                    .get(&song.id)
                    .cloned()
                    .unwrap_or_else(|| default_quality(&song).to_owned());
                let quality_options = song.qualities().iter().map(|option| {
                    let selected = quality == option.id;
                    let song_id = song.id.clone();
                    let quality_id = option.id.to_owned();
                    div()
                        .rounded_md()
                        .px_2()
                        .py_1()
                        .text_size(px(11.))
                        .bg(if selected {
                            theme_color(0xe3edfd, 0x283244)
                        } else {
                            theme_color(0xf7f7f7, 0x242528)
                        })
                        .text_color(if selected {
                            theme_color(0x2f74e0, 0x9cc0fa)
                        } else {
                            theme_color(0x737477, 0x9c9fa0)
                        })
                        .cursor_pointer()
                        .id(gpui::ElementId::Name(
                            format!("quality-{song_id}-{}", option.id).into(),
                        ))
                        .child(option.label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.quality_by_song
                                .insert(song_id.clone(), quality_id.clone());
                            cx.notify();
                        }))
                });
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .border_b_1()
                    .border_color(theme_color(0xeaebeb, 0x3a3b3d))
                    .py_4()
                    .child(
                        div()
                            .w(px(42.))
                            .h(px(42.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_md()
                            .bg(theme_color(0xf1f2f3, 0x2c2c2e))
                            .text_color(accent)
                            .child(ui::icon("music-2", 20., accent)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(100.))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .text_color(ink)
                                    .child(song.title.clone()),
                            )
                            .child(div().text_size(px(12.)).text_color(muted).child(format!(
                                "{} · {} · {}",
                                song.artist, song.album, song.source_name
                            ))),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(muted)
                            .child(song.duration_text()),
                    )
                    .child(div().flex().gap_1().children(quality_options))
                    .child(
                        div()
                            .rounded_md()
                            .bg(theme_color(0xe3edfd, 0x283244))
                            .px_3()
                            .py_2()
                            .text_size(px(12.))
                            .text_color(accent)
                            .cursor_pointer()
                            .id(gpui::ElementId::Name(song.id.clone().into()))
                            .child("下载")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.download_song(download_song.clone(), quality.clone(), cx)
                            })),
                    )
            });
        div()
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .p(px(30.))
            .gap(px(18.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .rounded(px(12.))
                    .border_1()
                    .border_color(theme_color(0xeaebeb, 0x3a3b3d))
                    .bg(theme_color(0xffffff, 0x2c2c2e))
                    .px_4()
                    .py_2()
                    .child(ui::icon("search", 18., muted))
                    .child(
                        div()
                            .flex_1()
                            .child(TextInput::new(&self.search_input).h(px(36.))),
                    )
                    .child(
                        div()
                            .rounded_md()
                            .bg(accent)
                            .px_4()
                            .py_2()
                            .text_color(rgb(0xffffff))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .cursor_pointer()
                            .id("search-submit")
                            .child("搜索")
                            .on_click(cx.listener(|this, _, _, cx| this.search(cx))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(filter_chip(
                        "网易云音乐",
                        self.enabled_sources[0],
                        "source-netease",
                        cx.listener(|this, _, _, cx| {
                            this.toggle_source(0, cx);
                        }),
                    ))
                    .child(filter_chip(
                        "QQ 音乐",
                        self.enabled_sources[1],
                        "source-qq",
                        cx.listener(|this, _, _, cx| {
                            this.toggle_source(1, cx);
                        }),
                    ))
                    .child(filter_chip(
                        "酷狗音乐",
                        self.enabled_sources[2],
                        "source-kugou",
                        cx.listener(|this, _, _, cx| {
                            this.toggle_source(2, cx);
                        }),
                    )),
            )
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .scrollable(ScrollbarAxis::Vertical)
                    .px_2()
                    .children(results)
                    .when(self.results.is_empty(), |this| {
                        this.flex()
                            .items_center()
                            .justify_center()
                            .text_color(muted)
                            .child(if self.status.is_empty() {
                                "搜索歌曲、歌手或专辑".to_owned()
                            } else {
                                self.status.clone()
                            })
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_t_1()
                    .border_color(theme_color(0xeaebeb, 0x3a3b3d))
                    .pt_3()
                    .text_size(px(12.))
                    .text_color(muted)
                    .child(format!("{}  ·  {} 首结果", self.status, self.results.len()))
                    .child(format!(
                        "下载目录  ·  {}",
                        self.settings.download_directory.display()
                    )),
            )
    }

    fn render_queue(&self, muted: gpui::Rgba, ink: gpui::Rgba) -> impl IntoElement {
        div()
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .p_8()
            .gap_5()
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .scrollable(ScrollbarAxis::Vertical)
                    .rounded_lg()
                    .border_1()
                    .border_color(theme_color(0xeaebeb, 0x3a3b3d))
                    .bg(theme_color(0xfbfbfb, 0x222326))
                    .px_5()
                    .children(self.downloads.iter().map(|item| {
                        div()
                            .border_b_1()
                            .border_color(theme_color(0xeaebeb, 0x3a3b3d))
                            .py_4()
                            .text_color(ink)
                            .child(item.clone())
                    }))
                    .when(self.downloads.is_empty(), |this| {
                        this.flex()
                            .items_center()
                            .justify_center()
                            .text_color(muted)
                            .child("队列为空")
                    }),
            )
    }

    fn render_library(
        &self,
        cx: &mut Context<Self>,
        muted: gpui::Rgba,
        ink: gpui::Rgba,
    ) -> impl IntoElement {
        div()
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .p_8()
            .gap_5()
            .child(
                div()
                    .rounded_md()
                    .bg(theme_color(0x3a85f7, 0x3a85f7))
                    .px_4()
                    .py_2()
                    .text_color(rgb(0xffffff))
                    .cursor_pointer()
                    .id("import-library")
                    .child("选择音乐文件夹")
                    .on_click(cx.listener(|this, _, _, cx| this.import_library(cx))),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(muted)
                    .child(self.status.clone()),
            )
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .scrollable(ScrollbarAxis::Vertical)
                    .rounded_lg()
                    .border_1()
                    .border_color(theme_color(0xeaebeb, 0x3a3b3d))
                    .bg(theme_color(0xfbfbfb, 0x222326))
                    .px_5()
                    .children(self.library_tracks.iter().cloned().map(|track| {
                        let selected_track = track.clone();
                        let id =
                            gpui::ElementId::Name(format!("track-{}", track.path.display()).into());
                        div()
                            .id(id)
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.select_library_track(selected_track.clone(), window, cx)
                            }))
                            .flex()
                            .items_center()
                            .gap_4()
                            .border_b_1()
                            .border_color(theme_color(0xeaebeb, 0x3a3b3d))
                            .py_3()
                            .child(
                                div().flex_1().text_color(ink).child(
                                    track
                                        .metadata
                                        .title
                                        .clone()
                                        .is_empty()
                                        .then(|| {
                                            track
                                                .path
                                                .file_name()
                                                .and_then(|name| name.to_str())
                                                .unwrap_or("未知文件")
                                                .to_owned()
                                        })
                                        .unwrap_or_else(|| track.metadata.title.clone()),
                                ),
                            )
                            .child(
                                div()
                                    .w(px(180.))
                                    .text_size(px(12.))
                                    .text_color(muted)
                                    .child(track.metadata.artist.clone()),
                            )
                            .child(div().text_size(px(12.)).text_color(muted).child(
                                if track.writable {
                                    "标签可编辑"
                                } else {
                                    "无法读取标签"
                                },
                            ))
                    }))
                    .when(self.library_tracks.is_empty(), |this| {
                        this.flex()
                            .items_center()
                            .justify_center()
                            .text_color(muted)
                            .child("选择文件夹以导入本地歌曲")
                    }),
            )
            .child(
                div()
                    .text_size(px(16.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("标签编辑"),
            )
            .child(field_row("标题", &self.title_input, self.library_fields[0]))
            .child(field_row(
                "歌手",
                &self.artist_input,
                self.library_fields[1],
            ))
            .child(field_row("专辑", &self.album_input, self.library_fields[2]))
            .child(field_row(
                "歌词",
                &self.lyrics_input,
                self.library_fields[3],
            ))
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(field_toggle(
                        "写入标题",
                        self.library_fields[0],
                        "field-title",
                        cx.listener(|this, _, _, cx| {
                            this.library_fields[0] = !this.library_fields[0];
                            cx.notify();
                        }),
                    ))
                    .child(field_toggle(
                        "写入歌手",
                        self.library_fields[1],
                        "field-artist",
                        cx.listener(|this, _, _, cx| {
                            this.library_fields[1] = !this.library_fields[1];
                            cx.notify();
                        }),
                    ))
                    .child(field_toggle(
                        "写入专辑",
                        self.library_fields[2],
                        "field-album",
                        cx.listener(|this, _, _, cx| {
                            this.library_fields[2] = !this.library_fields[2];
                            cx.notify();
                        }),
                    ))
                    .child(field_toggle(
                        "写入歌词",
                        self.library_fields[3],
                        "field-lyrics",
                        cx.listener(|this, _, _, cx| {
                            this.library_fields[3] = !this.library_fields[3];
                            cx.notify();
                        }),
                    )),
            )
            .child(
                div()
                    .rounded_md()
                    .bg(theme_color(0x3a85f7, 0x3a85f7))
                    .px_4()
                    .py_2()
                    .text_color(rgb(0xffffff))
                    .cursor_pointer()
                    .id("apply-library-tags")
                    .child("应用所选字段")
                    .on_click(cx.listener(|this, _, _, cx| this.apply_library_fields(cx))),
            )
    }

    fn source_enabled(&self, platform: &str) -> bool {
        match platform {
            "netease" => self.enabled_sources[0],
            "qq" => self.enabled_sources[1],
            "kugou" => self.enabled_sources[2],
            _ => true,
        }
    }
}

fn default_quality(song: &Song) -> &'static str {
    if song.platform == "netease" {
        "lossless"
    } else {
        "flac"
    }
}

fn field_row(label: &'static str, input: &Entity<InputState>, selected: bool) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_3()
        .child(
            div()
                .w(px(56.))
                .text_size(px(12.))
                .text_color(if selected {
                    theme_color(0x3a85f7, 0x80aef9)
                } else {
                    theme_color(0x737477, 0x9c9fa0)
                })
                .child(label),
        )
        .child(
            div()
                .flex_1()
                .rounded_md()
                .border_1()
                .border_color(theme_color(0xeaebeb, 0x3a3b3d))
                .bg(theme_color(0xffffff, 0x2c2c2e))
                .px_3()
                .py_2()
                .child(TextInput::new(input).h(px(34.))),
        )
}

fn field_toggle(
    label: &'static str,
    selected: bool,
    id: &'static str,
    click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .rounded_md()
        .border_1()
        .border_color(if selected {
            theme_color(0x9cc0fa, 0x53678d)
        } else {
            theme_color(0xeaebeb, 0x3a3b3d)
        })
        .bg(if selected {
            theme_color(0xe3edfd, 0x283244)
        } else {
            theme_color(0xfbfbfb, 0x222326)
        })
        .px_3()
        .py_2()
        .text_size(px(12.))
        .text_color(if selected {
            theme_color(0x2f74e0, 0x9cc0fa)
        } else {
            theme_color(0x737477, 0x9c9fa0)
        })
        .cursor_pointer()
        .id(id)
        .child(label)
        .on_click(click)
}

fn filter_chip(
    label: &'static str,
    active: bool,
    id: &'static str,
    click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let (background, foreground) = if active {
        (
            theme_color(0xe3edfd, 0x283244),
            theme_color(0x2f74e0, 0x9cc0fa),
        )
    } else {
        (
            theme_color(0xf1f2f3, 0x2c2c2e),
            theme_color(0x5d6064, 0xb8babc),
        )
    };
    div()
        .rounded_full()
        .bg(background)
        .px_3()
        .py_2()
        .text_size(px(12.))
        .text_color(foreground)
        .child(label)
        .cursor_pointer()
        .id(id)
        .on_click(click)
}

fn main() {
    Application::new()
        .with_assets(ui::Assets)
        .run(|cx: &mut App| {
            gpui_component::init(cx);
            gpui_component::Theme::global_mut(cx).colors.background = gpui::transparent_black();
            cx.bind_keys([
                gpui::KeyBinding::new("ctrl-\\", layout::ToggleSidebar, Some("MusicDesk")),
                gpui::KeyBinding::new("escape", layout::CloseSettings, Some("MusicDesk")),
            ]);
            let runtime = Arc::new(
                tokio::runtime::Builder::new_multi_thread()
                    .enable_all()
                    .build()
                    .expect("Tokio runtime should start"),
            );
            let bounds = Bounds::centered(None, size(px(1180.), px(760.)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_background: WindowBackgroundAppearance::Blurred,
                    window_min_size: Some(size(px(820.), px(560.))),
                    titlebar: Some(gpui::TitlebarOptions {
                        title: Some("MusicDesk".into()),
                        appears_transparent: true,
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                |window, cx| {
                    let search_input = cx
                        .new(|cx| InputState::new(window, cx).placeholder("搜索歌曲、歌手或专辑"));
                    let key_input = cx.new(|cx| {
                        InputState::new(window, cx)
                            .placeholder("chksz_…")
                            .masked(true)
                    });
                    let title_input = cx.new(|cx| InputState::new(window, cx).placeholder("标题"));
                    let artist_input = cx.new(|cx| InputState::new(window, cx).placeholder("歌手"));
                    let album_input = cx.new(|cx| InputState::new(window, cx).placeholder("专辑"));
                    let lyrics_input =
                        cx.new(|cx| InputState::new(window, cx).multi_line().placeholder("歌词"));
                    let view = cx.new(|cx| {
                        let settings = settings::load_settings();
                        let dark_mode = settings.appearance.is_dark(matches!(
                            window.appearance(),
                            WindowAppearance::Dark | WindowAppearance::VibrantDark
                        ));
                        let appearance_subscription = cx.observe_window_appearance(
                            window,
                            |this: &mut MusicDesk, window, cx| {
                                this.sync_appearance(window, cx);
                            },
                        );
                        MusicDesk {
                            focus_handle: cx.focus_handle(),
                            search_input,
                            key_input,
                            title_input,
                            artist_input,
                            album_input,
                            lyrics_input,
                            runtime,
                            api_key: settings::load_api_key(),
                            page: Page::Search,
                            results: Vec::new(),
                            enabled_sources: settings.enabled_sources,
                            quality_by_song: HashMap::new(),
                            library_tracks: Vec::new(),
                            selected_library_path: None,
                            library_fields: [true, true, true, false],
                            downloads: Vec::new(),
                            status: String::new(),
                            settings,
                            dark_mode,
                            settings_page: preferences::SettingsPage::General,
                            page_before_settings: Page::Search,
                            show_licenses: false,
                            _appearance_subscription: appearance_subscription,
                        }
                    });
                    view.update(cx, |this, cx| {
                        this.sync_appearance(window, cx);
                        this.focus_handle.focus(window);
                    });
                    cx.new(|cx| gpui_component::Root::new(view.into(), window, cx))
                },
            )
            .expect("MusicDesk window should open");
        });
}
