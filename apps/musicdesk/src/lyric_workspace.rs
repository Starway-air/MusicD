//! Lyric workbench: structured rows/words, raw source, transport and file exchange.
use crate::workspace::{heading, label, line};
use crate::*;
use gpui::{prelude::*, *};
use gpui_component::input::TextInput;
impl MusicDesk {
    pub(crate) fn sync_lyric_document(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // TTML is the working format so changing a sentence cannot discard word/secondary tracks.
        let text = if self.lyric_document.lines.is_empty() {
            String::new()
        } else {
            self.lyric_document.render(lyrics::Output::Ttml)
        };
        // The document was just edited in place; reparsing would throw away the
        // stable line ids the edit is anchored to, so only the source text changes.
        self.replace_lyric_source_keeping_document(text, window, cx);
        self.status = match self.lyric_document.validate() {
            Ok(()) => "歌词草稿已更新".into(),
            Err(e) => format!("请修正时间轴：{e}"),
        };
        cx.notify();
    }
    /// Commit only a changed visible row; saving never silently ignores pending input.
    pub(crate) fn flush_lyric_inputs(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.lyric_mode == lyrics::Mode::Structure {
            return self.flush_lyric_structure(window, cx);
        }
        if !matches!(
            self.lyric_mode,
            lyrics::Mode::Lines | lyrics::Mode::Words | lyrics::Mode::Timing
        ) {
            return true;
        }
        let Some(original) = self.lyric_document.lines.get(self.lyric_line).cloned() else {
            return true;
        };
        let value = |input: &Entity<InputState>| input.read(cx).value().to_string();
        let start = value(&self.lyric_time);
        let end = value(&self.lyric_end);
        let text = value(&self.lyric_text);
        let translation = value(&self.lyric_translation);
        let romanization = value(&self.lyric_romanization);
        let voice = value(&self.lyric_voice);
        let line_dirty = start
            != original
                .time_ms
                .map(lyrics::format_time)
                .unwrap_or_default()
            || end != original.end_ms.map(lyrics::format_time).unwrap_or_default()
            || text != original.text
            || translation != original.translation
            || romanization != original.romanization
            || voice != original.voice;
        let word_values = original.words.get(self.lyric_word).map(|w| {
            (
                w,
                value(&self.lyric_word_start),
                value(&self.lyric_word_end),
                value(&self.lyric_word_text),
            )
        });
        let word_dirty = word_values.as_ref().is_some_and(|(w, a, b, t)| {
            *a != lyrics::format_time(w.start) || *b != lyrics::format_time(w.end) || *t != w.text
        });
        if !line_dirty && !word_dirty {
            return true;
        }
        let optional = |v: &str| {
            if v.trim().is_empty() {
                Ok(None)
            } else {
                lyrics::parse_time(v).map(Some).ok_or(())
            }
        };
        let (Ok(from), Ok(to)) = (optional(&start), optional(&end)) else {
            self.status = "句首、句末时间无效".into();
            cx.notify();
            return false;
        };
        if matches!((from,to), (Some(a),Some(b)) if b < a) {
            self.status = "句末不能早于句首".into();
            cx.notify();
            return false;
        }
        if text != original.text && !original.words.is_empty() {
            self.status = "此句含逐词时间，请在下方修改词文本；重写整句需先转换为 LRC".into();
            cx.notify();
            return false;
        }
        let mut edited = original.clone();
        if line_dirty {
            let delta = from.unwrap_or(0) as i64 - original.time_ms.unwrap_or(0) as i64;
            for w in &mut edited.words {
                w.start = w.start.saturating_add_signed(delta);
                w.end = w.end.saturating_add_signed(delta);
            }
            edited.time_ms = from;
            edited.end_ms = to;
            edited.text = text;
            edited.translation = translation;
            edited.romanization = romanization;
            edited.voice = voice;
        }
        if word_dirty && let Some((_, a, b, t)) = word_values {
            let (Some(a), Some(b)) = (lyrics::parse_time(&a), lyrics::parse_time(&b)) else {
                self.status = "词首、词末时间无效".into();
                cx.notify();
                return false;
            };
            if b < a {
                self.status = "词末不能早于词首".into();
                cx.notify();
                return false;
            }
            if let Some(w) = edited.words.get_mut(self.lyric_word) {
                w.start = a;
                w.end = b;
                w.text = t;
            }
            edited.text = edited.words.iter().map(|w| w.text.as_str()).collect();
            edited.time_ms = edited.words.first().map(|w| w.start);
            edited.end_ms = edited.words.iter().map(|w| w.end).max();
        }
        self.lyric_document.lines[self.lyric_line] = edited;
        self.sync_lyric_document(window, cx);
        self.lyric_select_line(self.lyric_line, window, cx);
        self.lyric_word_select(self.lyric_word, window, cx);
        true
    }
    pub(crate) fn lyric_word_select(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let index = self.lyric_document.clamp_word(self.lyric_line, index);
        self.lyric_word = index;
        self.lyric_word_line = self.lyric_document.line_id(self.lyric_line);
        if let Some(w) = self
            .lyric_document
            .lines
            .get(self.lyric_line)
            .and_then(|l| l.words.get(index))
        {
            for (input, text) in [
                (&self.lyric_word_start, lyrics::format_time(w.start)),
                (&self.lyric_word_end, lyrics::format_time(w.end)),
                (&self.lyric_word_text, w.text.clone()),
            ] {
                input.update(cx, |s, cx| s.set_value(text, window, cx));
            }
        }
        cx.notify();
    }
    fn convert_lyric_chinese(
        &mut self,
        traditional: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.lyric_converting || !self.flush_lyric_inputs(window, cx) {
            return;
        }
        self.lyric_converting = true;
        let before = self.lyrics_input.read(cx).value().to_string();
        let previous = before.clone();
        let selected = self.selected_library_path.clone();
        let task = self
            .runtime
            .spawn_blocking(move || lyrics::convert_chinese(&before, traditional));
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.lyric_converting = false;
                if this.selected_library_path != selected
                    || this.lyrics_input.read(cx).value().as_ref() != previous
                {
                    return;
                }
                match result {
                    Ok(Ok(text)) => {
                        this.replace_lyric_source(text.clone(), window, cx);
                        this.lyric_document = lyrics::Document::parse(&text);
                        this.lyric_select_line(this.lyric_line, window, cx);
                        this.lyric_word_select(this.lyric_word, window, cx);
                        if this.lyric_mode == lyrics::Mode::Structure {
                            this.lyric_structure_select(this.lyric_structure_node, window, cx);
                        }
                        this.status = "简繁转换已写入草稿；可撤销".into();
                    }
                    _ => this.status = "简繁转换失败".into(),
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn lyric_shift(&mut self, delta: i64, window: &mut Window, cx: &mut Context<Self>) {
        let indices: Vec<_> = if self.lyric_selection.is_empty() {
            vec![self.lyric_line]
        } else {
            self.lyric_selection.iter().copied().collect()
        };
        self.lyric_document.shift(&indices, delta);
        self.sync_lyric_document(window, cx);
        self.lyric_select_line(self.lyric_line, window, cx);
    }
    pub(crate) fn lyric_key(
        &mut self,
        e: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.lyric_editor_open || self.page != Page::Library {
            return;
        }
        if self.overlay_open(crate::overlays::Overlay::Calibration)
            && matches!(e.keystroke.key.as_str(), "space" | "g")
        {
            if !e.is_held {
                self.lyric_calibration.press();
            }
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if self.overlay_open(crate::overlays::Overlay::Calibration) {
            if e.keystroke.key == "escape" {
                self.close_lyric_calibration(cx);
            }
            cx.stop_propagation();
            return;
        }
        if self.lyric_mode == lyrics::Mode::Timing && e.keystroke.key == "f8" {
            if !e.is_held {
                self.stamp_current_lyric(window, cx);
            }
            cx.stop_propagation();
            return;
        }
        let command = e.keystroke.modifiers.control || e.keystroke.modifiers.platform;
        if command && e.keystroke.key == "s" {
            self.request_lyric_output(2, window, cx);
            cx.stop_propagation();
            return;
        }
        let inputs = [
            self.lyrics_input.clone(),
            self.lyric_text.clone(),
            self.lyric_time.clone(),
            self.lyric_end.clone(),
            self.lyric_translation.clone(),
            self.lyric_romanization.clone(),
            self.lyric_voice.clone(),
            self.lyric_word_start.clone(),
            self.lyric_word_end.clone(),
            self.lyric_word_text.clone(),
            self.lyric_offset.clone(),
        ];
        if inputs
            .iter()
            .chain(self.lyric_structure_inputs.iter())
            .any(|i| i.read(cx).focus_handle(cx).is_focused(window))
        {
            return;
        }
        if matches!(
            self.lyric_mode,
            lyrics::Mode::Structure | lyrics::Mode::Calibration
        ) {
            return;
        }
        if self.lyric_mode == lyrics::Mode::Timing
            && self.lyric_word_capture
            && !command
            && !e.keystroke.modifiers.alt
        {
            let mark = match e.keystroke.key.as_str() {
                "f" => Some(lyrics::TimingMark::Start),
                "g" => Some(lyrics::TimingMark::Connect),
                "h" => Some(lyrics::TimingMark::End),
                _ => None,
            };
            if let Some(mark) = mark {
                if !e.is_held {
                    self.lyric_timing_mark(mark, window, cx);
                }
                cx.stop_propagation();
                return;
            }
        }
        match e.keystroke.key.as_str() {
            "a" if command => {
                self.lyric_selection = (0..self.lyric_document.lines.len()).collect();
                cx.stop_propagation();
            }
            "s" if command => {
                self.request_lyric_output(2, window, cx);
                cx.stop_propagation();
            }
            "z" if command => {
                self.undo_lyric_edit(e.keystroke.modifiers.shift, window, cx);
                cx.stop_propagation();
            }
            "delete" | "backspace" => {
                if self.lyric_mode == lyrics::Mode::Preview {
                    return;
                }
                if self.lyric_mode == lyrics::Mode::Timing {
                    if let Some(l) = self.lyric_document.lines.get_mut(self.lyric_line) {
                        l.time_ms = None;
                        l.end_ms = None;
                        for word in &mut l.words {
                            word.start = 0;
                            word.end = 0;
                        }
                    }
                    self.sync_lyric_document(window, cx);
                    self.lyric_select_line(self.lyric_line, window, cx);
                    self.lyric_word_select(self.lyric_word, window, cx);
                } else {
                    self.lyric_delete(window, cx);
                }
                cx.stop_propagation();
            }
            "space" => {
                self.lyric_play(cx);
                cx.stop_propagation();
            }
            "up" => {
                self.lyric_select_line(self.lyric_line.saturating_sub(1), window, cx);
                cx.stop_propagation();
            }
            "down" => {
                self.lyric_select_line(
                    (self.lyric_line + 1).min(self.lyric_document.lines.len().saturating_sub(1)),
                    window,
                    cx,
                );
                cx.stop_propagation();
            }
            _ => {}
        }
        cx.notify();
    }
    fn lyric_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.lyric_selection.is_empty() {
            self.lyric_selection.insert(self.lyric_line);
        }
        let selected = std::mem::take(&mut self.lyric_selection);
        self.lyric_document.lines = std::mem::take(&mut self.lyric_document.lines)
            .into_iter()
            .enumerate()
            .filter_map(|(i, l)| (!selected.contains(&i)).then_some(l))
            .collect();
        self.lyric_line = self
            .lyric_line
            .min(self.lyric_document.lines.len().saturating_sub(1));
        self.sync_lyric_document(window, cx);
        self.lyric_select_line(self.lyric_line, window, cx);
    }
    fn lyric_play(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = self.lyric_playback()
            && !p.sink.empty()
        {
            let was_paused = p.sink.is_paused();
            self.audition.set_speed(self.lyric_speed);
            self.audition.toggle_pause();
            if was_paused {
                self.start_audition_ticker(cx);
            }
            cx.notify();
            return;
        }
        if let Some(path) = self.selected_library_path.clone() {
            self.set_local_audition_queue(&path);
            self.reset_audition_request();
            let track = self.local_audition_track(path.clone());
            self.audition.set_speed(self.lyric_speed);
            match self.audition.play_local(track, path) {
                Ok(()) => {
                    self.set_audition_lyrics(self.lyric_document.clone(), 0);
                    self.lyric_last_followed_line = None;
                    if self.settings.lyric_follow_playback {
                        self.scrollers.lyric_motion.request_snap(0);
                    }
                    self.start_audition_ticker(cx);
                }
                Err(e) => self.status = format!("播放失败：{e}"),
            }
        }
        cx.notify();
    }
    fn lyric_timing_mark(
        &mut self,
        mark: lyrics::TimingMark,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.flush_lyric_inputs(window, cx) {
            return;
        }
        let Some(playback) = self
            .lyric_playback()
            .filter(|p| !p.sink.is_paused() && !p.sink.empty())
        else {
            self.status = "请先播放音频，再按 F / G / H 打轴".into();
            cx.notify();
            return;
        };
        let time = (playback.sink.get_pos().as_millis() as u64)
            .saturating_add_signed(-((self.lyric_latency as f32 * self.lyric_speed) as i64));
        self.lyric_document.prepare_words(self.lyric_line);
        let result = lyrics::mark_word(
            &mut self.lyric_document.lines,
            (self.lyric_line, self.lyric_word),
            self.lyric_timing_started,
            mark,
            time,
        );
        match result {
            Ok((next, started)) => {
                self.lyric_timing_started = next.filter(|_| started);
                self.sync_lyric_document(window, cx);
                if let Some((line, word)) = next {
                    self.lyric_line = line;
                    self.lyric_word = word;
                }
                self.lyric_select_line(self.lyric_line, window, cx);
                self.lyric_word_select(self.lyric_word, window, cx);
                self.status = if next.is_none() {
                    "已完成最后一个词，请预览检查".into()
                } else {
                    format!("已记录 {}", lyrics::format_time(time))
                };
            }
            Err(e) => self.status = e.to_string(),
        }
        cx.notify();
    }
    fn shift_lyric_input(&mut self, direction: i64, window: &mut Window, cx: &mut Context<Self>) {
        match self
            .lyric_offset
            .read(cx)
            .value()
            .parse::<i64>()
            .ok()
            .and_then(i64::checked_abs)
        {
            Some(ms) => self.lyric_shift(ms * direction, window, cx),
            None => {
                self.status = "请输入有效毫秒数".into();
                cx.notify();
            }
        }
    }
    fn lyric_jump(&mut self, time: u64, cx: &mut Context<Self>) {
        if self.lyric_playback().is_none() {
            self.lyric_play(cx);
        }
        if self.lyric_playback().is_some() {
            match self.audition.seek_ms(time) {
                Ok(()) => {
                    if let Some(p) = self.lyric_playback() {
                        p.sink.play();
                    }
                    self.update_audition_lyric_line(time);
                    self.start_audition_ticker(cx);
                }
                Err(e) => self.status = format!("跳转失败：{e}"),
            }
        }
        self.lyric_last_followed_line = None;
        if self.settings.lyric_follow_playback {
            self.lyric_timeline.follow(time, self.lyric_audio_duration);
            let line = lyrics::playing_line(&self.lyric_document.lines, time);
            self.scrollers.lyric_motion.request_snap(line.unwrap_or(0));
            self.lyric_last_followed_line = line;
        }
        cx.notify();
    }
    fn lyric_seek(&mut self, delta: i64, cx: &mut Context<Self>) {
        if let Some(pos) = self
            .lyric_playback()
            .map(|p| p.sink.get_pos().as_millis() as u64)
        {
            let target = pos.saturating_add_signed(delta);
            match self.audition.seek_ms(target) {
                Ok(()) => {
                    self.update_audition_lyric_line(target);
                    self.lyric_last_followed_line = None;
                    if self.settings.lyric_follow_playback {
                        self.lyric_timeline
                            .follow(target, self.lyric_audio_duration);
                        let line = lyrics::playing_line(&self.lyric_document.lines, target);
                        self.scrollers.lyric_motion.request_snap(line.unwrap_or(0));
                        self.lyric_last_followed_line = line;
                    }
                }
                Err(e) => self.status = format!("跳转失败：{e}"),
            }
        }
        cx.notify();
    }
    fn request_lyric_output(&mut self, intent: u8, window: &mut Window, cx: &mut Context<Self>) {
        if !self.flush_lyric_inputs(window, cx) {
            return;
        }
        self.lyric_document = lyrics::Document::parse(&self.lyrics_input.read(cx).value());
        if let Err(e) = lyrics::validate_source(&self.lyrics_input.read(cx).value()) {
            self.status = e.to_string();
            cx.notify();
            return;
        }
        if self.lyric_output != lyrics::Output::Ttml
            && self
                .lyric_document
                .lines
                .iter()
                .any(|l| l.time_ms.is_none())
        {
            self.status = "部分歌词没有时间轴，请先打轴或选择 TTML".into();
            cx.notify();
            return;
        }
        if self.lyric_document.losses(self.lyric_output).is_empty() {
            self.perform_lyric_output(intent, window, cx);
        } else {
            self.lyric_output_intent = Some(intent);
            cx.notify();
        }
    }
    fn perform_lyric_output(&mut self, intent: u8, window: &mut Window, cx: &mut Context<Self>) {
        self.lyric_output_intent = None;
        if intent == 1 {
            self.lyric_exchange(false, window, cx);
            return;
        }
        let source = if self.lyric_document.lines.is_empty() {
            String::new()
        } else {
            self.lyric_document.render(self.lyric_output)
        };
        self.replace_lyric_source(source.clone(), window, cx);
        self.lyric_document = lyrics::Document::parse(&source);
        self.lyric_line = self
            .lyric_line
            .min(self.lyric_document.lines.len().saturating_sub(1));
        self.lyric_word = 0;
        self.lyric_select_line(self.lyric_line, window, cx);
        self.lyric_word_select(0, window, cx);
        if self.lyric_mode == lyrics::Mode::Structure {
            self.lyric_structure_select(0, window, cx);
        }
        if intent == 2 {
            self.save_lyric_document(window, cx);
        }
        cx.notify();
    }
    fn lyric_exchange(&mut self, import: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.folder_dialog_open {
            return;
        }
        self.folder_dialog_open = true;
        let dialog = folder_dialog::build(window).add_filter(
            "歌词文件",
            &[
                "ttml", "lrc", "elrc", "spl", "yrc", "krc", "qrc", "srt", "ass", "txt",
            ],
        );
        let selected = self.selected_library_path.clone();
        let text = self.lyrics_input.read(cx).value().to_string();
        let format = self.lyric_output;
        let extension = match format {
            lyrics::Output::Ttml => "ttml",
            lyrics::Output::Spl => "spl",
            lyrics::Output::Enhanced => "elrc",
            lyrics::Output::Lrc => "lrc",
        };
        let default_name = selected
            .as_deref()
            .and_then(|path| path.file_stem())
            .map(|stem| format!("{}.{}", stem.to_string_lossy(), extension))
            .unwrap_or_else(|| format!("lyrics.{extension}"));
        let runtime = self.runtime.clone();
        cx.spawn_in(window, async move |this, cx| {
            let picked = if import {
                dialog.pick_file().await
            } else {
                dialog.set_file_name(default_name).save_file().await
            };
            let result = if let Some(file) = picked {
                Some(
                    runtime
                        .spawn_blocking(move || -> anyhow::Result<Option<String>> {
                            if import {
                                if std::fs::metadata(file.path())?.len() > 2 * 1024 * 1024 {
                                    anyhow::bail!("歌词文件不能超过 2 MiB");
                                }
                                let bytes = std::fs::read(file.path())?;
                                let content = if bytes.starts_with(b"krc1") {
                                    let b = crate::tag_sources::krc_bundle(&bytes)?;
                                    crate::tag_sources::compose(
                                        &b,
                                        &settings::AppSettings::default(),
                                    )
                                } else if bytes.starts_with(&[0xff, 0xfe])
                                    || bytes.starts_with(&[0xfe, 0xff])
                                {
                                    let le = bytes[0] == 0xff;
                                    String::from_utf16(
                                        &bytes[2..]
                                            .as_chunks::<2>()
                                            .0
                                            .iter()
                                            .map(|b| {
                                                if le {
                                                    u16::from_le_bytes([b[0], b[1]])
                                                } else {
                                                    u16::from_be_bytes([b[0], b[1]])
                                                }
                                            })
                                            .collect::<Vec<_>>(),
                                    )?
                                } else {
                                    String::from_utf8(bytes)?
                                        .trim_start_matches('\u{feff}')
                                        .into()
                                };
                                let content = if file
                                    .path()
                                    .extension()
                                    .is_some_and(|e| e.eq_ignore_ascii_case("qrc"))
                                    && content.trim().bytes().all(|b| b.is_ascii_hexdigit())
                                {
                                    crate::qrc::decrypt_hex(&content)?
                                } else {
                                    content
                                };
                                let content = if content.contains("<Qrc")
                                    || content.contains("<LyricInfo")
                                {
                                    crate::qrc::normalize(&content)?
                                } else if content.contains("-->")
                                    || content.lines().any(|l| l.starts_with("Dialogue:"))
                                {
                                    lyrics::Document::parse(&content).render(lyrics::Output::Ttml)
                                } else {
                                    content
                                };
                                if content.trim_start().starts_with('<') {
                                    lyrics::parse_ttml(&content)?;
                                }
                                Ok(Some(content))
                            } else {
                                let doc = lyrics::Document::parse(&text);
                                doc.validate()?;
                                std::fs::write(file.path(), doc.render(format))?;
                                Ok(None)
                            }
                        })
                        .await,
                )
            } else {
                None
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.folder_dialog_open = false;
                if this.selected_library_path != selected {
                    return;
                }
                match result {
                    Some(Ok(Ok(Some(text)))) => {
                        this.lyric_document = lyrics::Document::parse(&text);
                        this.replace_lyric_source(text, window, cx);
                        this.lyric_word = 0;
                        this.lyric_select_line(0, window, cx);
                        this.lyric_word_select(0, window, cx);
                        if this.lyric_mode == lyrics::Mode::Structure {
                            this.lyric_structure_select(0, window, cx);
                        }
                        this.status = "歌词已导入草稿".into();
                    }
                    Some(Ok(Ok(None))) => this.status = "歌词已导出".into(),
                    Some(Ok(Err(e))) => this.status = format!("歌词文件操作失败：{e}"),
                    Some(Err(_)) => this.status = "歌词文件任务退出".into(),
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(crate) fn render_lyric_editor(&self, cx: &mut Context<Self>) -> Div {
        let mode = self.lyric_mode;
        let length = self.lyric_document.lines.len();
        let editing = matches!(
            mode,
            lyrics::Mode::Lines | lyrics::Mode::Words | lyrics::Mode::Timing
        );
        let wide_editor = editing && self.workspace_width >= 800.;
        let ruby_previews =
            ttml_editor::ruby_previews(&self.lyric_document.render(lyrics::Output::Ttml));
        let word_column_width =
            (self.workspace_width - if wide_editor { 350. } else { 0. } - 210.).max(92.);
        let entity = cx.entity();
        let layout_key = (
            length,
            mode,
            self.workspace_width as i32,
            self.lyric_word_capture,
        );
        if self.scrollers.lyric_layout.borrow().as_ref() != Some(&layout_key) {
            let top = self.scrollers.lyrics.logical_scroll_top();
            let safe_top = ListOffset {
                item_ix: top.item_ix.min(length),
                offset_in_item: top.offset_in_item.max(px(0.)),
            };
            self.scrollers.lyric_motion.stop();
            self.scrollers.lyrics.reset(length + 1);
            self.scrollers.lyrics.scroll_to(safe_top);
            *self.scrollers.lyric_layout.borrow_mut() = Some(layout_key);
        }
        let tail_height = self.scrollers.lyrics.viewport_bounds().size.height / 2.;
        let list = list(self.scrollers.lyrics.clone(), move |i, _, cx| {
            entity.update(cx, |this, cx| {
                let d = &this.lyric_document;
                let Some(l) = d.lines.get(i).cloned() else {
                    return div().w_full().h(tail_height).into_any_element();
                };
                let playing_line = this.lyric_playback().and_then(|p| {
                    lyrics::playing_line(&d.lines, p.sink.get_pos().as_millis() as u64)
                });
                let active = this.lyric_selection.contains(&i) || i == this.lyric_line;
                let playing = playing_line == Some(i);
                let ruby_runs = ruby_previews
                    .get(i)
                    .filter(|runs| runs.iter().any(|r| !r.reading.is_empty()));
                div()
                    .id(("lyric-row", i))
                    .relative()
                    .children(if i == 0 {
                        ui::layout_probe("lyric-first-row")
                    } else {
                        None
                    })
                    .children(if i == 1 {
                        ui::layout_probe("lyric-second-row")
                    } else {
                        None
                    })
                    .children(if i == 88 {
                        ui::layout_probe("lyric-follow-row")
                    } else {
                        None
                    })
                    .w_full()
                    .min_w_0()
                    .min_h(px(42.))
                    .py_2()
                    .px_3()
                    .flex()
                    .items_start()
                    .gap_3()
                    .border_b_1()
                    .border_color(line())
                    .when(active, |d| d.bg(theme_rgba(0x0000000c, 0xffffff10)))
                    .when(playing, |d| d.bg(theme_rgba(0x3b82f61a, 0x65aaff24)))
                    .child(label(format!("{:02}", i + 1)).w(px(26.)).flex_none())
                    .child(
                        label(
                            l.time_ms
                                .map(lyrics::format_time)
                                .unwrap_or_else(|| "未打轴".into()),
                        )
                        .w(px(82.))
                        .flex_none(),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .relative()
                            .children(if i == 0 {
                                ui::layout_probe("lyric-first-text")
                            } else {
                                None
                            })
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .id(("lyric-word-row", i))
                                    .flex()
                                    .min_w_0()
                                    .w_full()
                                    .flex_wrap()
                                    .gap_y_1()
                                    .items_end()
                                    .when(l.words.is_empty() && ruby_runs.is_none(), |d| {
                                        d.child(l.text.clone())
                                    })
                                    .when_some(
                                        ruby_runs.filter(|_| l.words.is_empty()),
                                        |d, runs| {
                                            d.children(runs.iter().map(|r| {
                                                div()
                                                    .flex_none()
                                                    .max_w_full()
                                                    .flex()
                                                    .flex_col()
                                                    .items_center()
                                                    .when(!r.after && !r.reading.is_empty(), |d| {
                                                        d.child(
                                                            label(r.reading.clone())
                                                                .text_size(px(10.)),
                                                        )
                                                    })
                                                    .child(r.text.clone())
                                                    .when(r.after && !r.reading.is_empty(), |d| {
                                                        d.child(
                                                            label(r.reading.clone())
                                                                .text_size(px(10.)),
                                                        )
                                                    })
                                            }))
                                        },
                                    )
                                    .children(l.words.iter().enumerate().map(|(wi, w)| {
                                        let seek = w.start;
                                        let position = this
                                            .lyric_playback()
                                            .map(|p| p.sink.get_pos().as_millis() as u64);
                                        div()
                                            .id(("lyric-row-word", wi))
                                            .relative()
                                            .children(if i == 0 && wi == 0 {
                                                ui::layout_probe("lyric-first-word")
                                            } else if i == 0 && wi == l.words.len() - 1 {
                                                ui::layout_probe("lyric-last-word")
                                            } else {
                                                None
                                            })
                                            .flex_none()
                                            .max_w_full()
                                            .min_w_0()
                                            .cursor_pointer()
                                            .tooltip({
                                                let text = w.text.clone();
                                                move |_, cx| {
                                                    cx.new(|_| {
                                                        gpui_component::tooltip::Tooltip::new(
                                                            text.clone(),
                                                        )
                                                    })
                                                    .into()
                                                }
                                            })
                                            .when(this.lyric_mode == lyrics::Mode::Timing, |d| {
                                                d.w(px((w
                                                    .text
                                                    .chars()
                                                    .map(|c| if c.is_ascii() { 9. } else { 16. })
                                                    .sum::<f32>()
                                                    + 20.)
                                                    .clamp(92., 240.)
                                                    .min(word_column_width)))
                                                    .flex_none()
                                                    .h(px(76.))
                                                    .px_2()
                                                    .py_1()
                                                    .mr_1()
                                                    .flex()
                                                    .flex_col()
                                                    .items_center()
                                                    .rounded(px(6.))
                                                    .border_1()
                                                    .border_color(
                                                        if active && wi == this.lyric_word {
                                                            theme_color(0x3b82f6, 0x88baff)
                                                        } else {
                                                            line()
                                                        },
                                                    )
                                                    .child(
                                                        label(lyrics::format_time(w.start))
                                                            .whitespace_nowrap()
                                                            .font_weight(FontWeight::NORMAL)
                                                            .text_size(px(10.))
                                                            .text_color(theme_color(
                                                                0x176847, 0x88d9b8,
                                                            )),
                                                    )
                                            })
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(
                                                    move |this, e: &MouseDownEvent, window, cx| {
                                                        if e.click_count == 2 {
                                                            this.lyric_jump(seek, cx);
                                                        }
                                                        if this.flush_lyric_inputs(window, cx) {
                                                            this.lyric_select_line(i, window, cx);
                                                            this.lyric_word_select(wi, window, cx);
                                                        }
                                                        this.focus_handle.focus(window);
                                                        cx.stop_propagation();
                                                    },
                                                ),
                                            )
                                            .when(
                                                position.is_some_and(|p| p >= w.start && p < w.end),
                                                |d| {
                                                    d.bg(theme_rgba(0x3774aa20, 0x99c9ee28))
                                                        .rounded(px(3.))
                                                        .text_color(theme_color(0x2368aa, 0xa9dcff))
                                                },
                                            )
                                            .child(
                                                div()
                                                    .w_full()
                                                    .whitespace_nowrap()
                                                    .truncate()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child(w.text.clone()),
                                            )
                                            .when(this.lyric_mode == lyrics::Mode::Timing, |d| {
                                                d.child(
                                                    label(lyrics::format_time(w.end))
                                                        .whitespace_nowrap()
                                                        .font_weight(FontWeight::NORMAL)
                                                        .text_size(px(10.))
                                                        .text_color(theme_color(
                                                            0x992e49, 0xf0a2b3,
                                                        )),
                                                )
                                            })
                                    })),
                            )
                            .when(!l.words.is_empty(), |d| {
                                d.children(ruby_runs.map(|runs| {
                                    label(
                                        runs.iter()
                                            .filter(|r| !r.reading.is_empty())
                                            .map(|r| format!("{} · {}", r.text, r.reading))
                                            .collect::<Vec<_>>()
                                            .join("  "),
                                    )
                                    .text_size(px(10.))
                                    .truncate()
                                }))
                            })
                            .when(!l.translation.trim().is_empty(), |d| {
                                d.child(label(l.translation.clone()))
                            })
                            .when(!l.romanization.trim().is_empty(), |d| {
                                d.child(label(l.romanization.clone()))
                            }),
                    )
                    .child(
                        label(if l.words.is_empty() {
                            l.voice
                        } else {
                            format!("{} 词", l.words.len())
                        })
                        .w(px(40.))
                        .flex_none()
                        .truncate(),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            if !this.flush_lyric_inputs(window, cx) {
                                return;
                            }
                            if event.modifiers.shift {
                                let a = this.lyric_line.min(i);
                                let b = this.lyric_line.max(i);
                                if !(event.modifiers.control || event.modifiers.platform) {
                                    this.lyric_selection.clear();
                                }
                                this.lyric_selection.extend(a..=b);
                            } else if event.modifiers.control || event.modifiers.platform {
                                if !this.lyric_selection.insert(i) {
                                    this.lyric_selection.remove(&i);
                                }
                            } else {
                                this.lyric_selection.clear();
                                this.lyric_selection.insert(i);
                            }
                            if event.click_count == 2
                                && let Some(t) =
                                    this.lyric_document.lines.get(i).and_then(|l| l.time_ms)
                            {
                                this.lyric_jump(t, cx);
                            }
                            this.focus_handle.focus(window);
                            this.lyric_word = 0;
                            this.lyric_select_line(i, window, cx);
                            this.lyric_word_select(0, window, cx);
                        }),
                    )
                    .into_any_element()
            })
        })
        .size_full();

        div()
            .relative()
            .children(ui::layout_probe("lyric-workspace"))
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .child(ui::page_header_parts(
                vec![
                    ui::icon_button("lyric-back", "arrow-left", "返回标签编辑")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.leave_lyric_workspace(cx);
                            this.lyric_editor_open = false;
                        }))
                        .into_any_element(),
                ],
                "歌词工作台",
                self.selected_library_path
                    .as_ref()
                    .and_then(|path| path.file_name())
                    .map(|name| name.to_string_lossy().to_string()),
                vec![
                    ui::icon_button("lyric-import", "file-input", "导入歌词")
                        .on_click(
                            cx.listener(|this, _, window, cx| {
                                this.lyric_exchange(true, window, cx)
                            }),
                        )
                        .into_any_element(),
                    ui::icon_button("lyric-export", "file-output", "导出歌词（按下方格式）")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.request_lyric_output(1, window, cx)
                        }))
                        .into_any_element(),
                    ui::icon_button("lyric-undo", "undo-2", "撤销 · Ctrl+Z")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.undo_lyric_edit(false, window, cx)
                        }))
                        .into_any_element(),
                    ui::icon_button("lyric-redo", "redo-2", "重做 · Ctrl+Shift+Z")
                        .on_click(
                            cx.listener(|this, _, window, cx| {
                                this.undo_lyric_edit(true, window, cx)
                            }),
                        )
                        .into_any_element(),
                ],
            ))
            .child(
                div()
                    .px(px(ui::metrics::GUTTER))
                    .pb(px(12.))
                    .flex_none()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        ui::control_track().children(
                            [
                                (lyrics::Mode::Preview, "预览"),
                                (lyrics::Mode::Lines, "逐句"),
                                (lyrics::Mode::Raw, "原文"),
                                (lyrics::Mode::Timing, "打轴"),
                            ]
                            .into_iter()
                            .enumerate()
                            .map(|(i, (tab, title))| {
                                ui::track_segment(
                                    ("lyric-mode", i),
                                    title,
                                    mode == tab
                                        || (tab == lyrics::Mode::Lines
                                            && mode == lyrics::Mode::Words),
                                )
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        if !this.flush_lyric_inputs(window, cx) {
                                            return;
                                        }
                                        let source = this.lyrics_input.read(cx).value().to_string();
                                        let trimmed = source.trim_start();
                                        if trimmed.starts_with('<')
                                            && roxmltree::Document::parse(trimmed).is_err()
                                        {
                                            this.status =
                                                "TTML XML 语法有误，请先在原文中修复标签".into();
                                            cx.notify();
                                            return;
                                        }
                                        if let Err(e) = lyrics::validate_source(&source) {
                                            this.status =
                                                format!("时间校验提示（保存前需修正）：{e}");
                                        }
                                        this.lyric_document = lyrics::Document::parse(&source);
                                        this.sync_audition_lyric_document();
                                        this.lyric_calibration.stop();
                                        this.lyric_mode = tab;
                                        if tab == lyrics::Mode::Calibration {
                                            this.audition.pause();
                                        }
                                        if tab == lyrics::Mode::Structure {
                                            this.lyric_structure_select(0, window, cx);
                                        }
                                        let playing_line = this
                                            .lyric_playback()
                                            .map(|p| p.sink.get_pos().as_millis() as u64)
                                            .and_then(|pos| {
                                                lyrics::playing_line(
                                                    &this.lyric_document.lines,
                                                    pos,
                                                )
                                            });
                                        let follow_playing =
                                            matches!(
                                                tab,
                                                lyrics::Mode::Preview
                                                    | lyrics::Mode::Lines
                                                    | lyrics::Mode::Words
                                                    | lyrics::Mode::Timing
                                            ) && this.settings.lyric_follow_playback
                                                && playing_line.is_some();
                                        let target_select = this
                                            .lyric_line
                                            .min(this.lyric_document.lines.len().saturating_sub(1));
                                        if follow_playing {
                                            this.lyric_select_line_without_scroll(
                                                target_select,
                                                window,
                                                cx,
                                            );
                                            this.lyric_last_followed_line = playing_line;
                                            if let Some(line) = playing_line {
                                                this.scrollers.lyric_motion.request_snap(line);
                                            }
                                        } else {
                                            this.lyric_select_line(target_select, window, cx);
                                        }
                                        this.lyric_word_select(this.lyric_word, window, cx);
                                        cx.notify();
                                    },
                                ))
                            }),
                        ),
                    )
                    .child(div().flex_1())
                    .child(
                        ui::icon_button("lyric-structure-tool", "list", "TTML 分组与注音工具")
                            .on_click(cx.listener(|this, _, window, cx| {
                                if this.flush_lyric_inputs(window, cx) {
                                    this.lyric_mode = lyrics::Mode::Structure;
                                    this.lyric_structure_select(0, window, cx);
                                }
                            })),
                    )
                    .child(
                        ui::control_track()
                            .child(ui::track_segment("lyric-simplified", "简", false).on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.convert_lyric_chinese(false, window, cx)
                                }),
                            ))
                            .child(
                                ui::track_segment("lyric-traditional", "繁", false).on_click(
                                    cx.listener(|this, _, window, cx| {
                                        this.convert_lyric_chinese(true, window, cx)
                                    }),
                                ),
                            ),
                    ),
            )
            .when(
                !matches!(
                    mode,
                    lyrics::Mode::Raw | lyrics::Mode::Structure | lyrics::Mode::Calibration
                ),
                |d| d.child(self.lyric_transport(cx)),
            )
            .when(mode == lyrics::Mode::Timing, |d| {
                d.when_some(self.lyric_analysis.clone(), |d, image| {
                    d.child(self.render_lyric_timeline(image, cx))
                })
            })
            .child(
                div()
                    .relative()
                    .children(ui::layout_probe("lyric-scroll"))
                    .mx_4()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .border_1()
                    .border_color(line())
                    .rounded(px(10.))
                    .flex()
                    .when(!wide_editor, |d| d.flex_col())
                    .when(mode == lyrics::Mode::Raw, |d| {
                        d.child(ui::fade_panel(
                            "lyric-mode-raw",
                            self.anim.lyric_mode_seq,
                            div()
                                .size_full()
                                .child(TextInput::new(&self.lyrics_input).size_full()),
                        ))
                    })
                    .when(mode == lyrics::Mode::Structure, |d| {
                        d.child(ui::fade_box(
                            "lyric-mode-structure",
                            self.anim.lyric_mode_seq,
                            self.render_lyric_structure(cx),
                        ))
                    })
                    .when(mode == lyrics::Mode::Calibration, |d| {
                        d.child(ui::fade_panel(
                            "lyric-mode-calibration",
                            self.anim.lyric_mode_seq,
                            self.render_lyric_calibration(cx),
                        ))
                    })
                    .when(
                        !matches!(
                            mode,
                            lyrics::Mode::Raw | lyrics::Mode::Structure | lyrics::Mode::Calibration
                        ),
                        |d| {
                            d.child(ui::fade_panel(
                                "lyric-mode-list",
                                self.anim.lyric_mode_seq,
                                div()
                                    .relative()
                                    .flex_1()
                                    .min_w_0()
                                    .min_h_0()
                                    .overflow_hidden()
                                    .children(ui::layout_probe("lyric-list-pane"))
                                    .child(list)
                                    .child(self.scrollers.lyric_motion.region(
                                        crate::smooth_scroll::Target::List(
                                            self.scrollers.lyrics.clone(),
                                        ),
                                    ))
                                    .child(crate::smooth_scroll::vertical_bar(
                                        &self.scrollers.lyrics_bar,
                                        &self.scrollers.lyrics,
                                    )),
                            ))
                        },
                    )
                    .when(editing, |d| {
                        d.child(
                            div()
                                .flex_none()
                                .min_w_0()
                                .min_h_0()
                                .when(wide_editor, |d| {
                                    d.w(px(350.)).h_full().border_l_1().border_color(line())
                                })
                                .when(!wide_editor, |d| {
                                    d.w_full()
                                        .h(px(if self.workspace_height < 650. {
                                            if mode == lyrics::Mode::Timing
                                                && self.lyric_analysis.is_some()
                                            {
                                                80.
                                            } else {
                                                126.
                                            }
                                        } else {
                                            200.
                                        }))
                                        .border_t_1()
                                        .border_color(line())
                                })
                                .child(self.render_lyric_details(cx)),
                        )
                    }),
            )
            .when(mode == lyrics::Mode::Structure, |d| {
                d.child(self.render_lyric_structure_controls(cx))
            })
            .child(
                div()
                    .relative()
                    .children(ui::layout_probe("lyric-footer"))
                    .px_4()
                    .py_2()
                    .flex_none()
                    .border_t_1()
                    .border_color(line())
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        ui::control_track().children(
                            [
                                (lyrics::Output::Ttml, "TTML"),
                                (lyrics::Output::Enhanced, "增强 LRC"),
                                (lyrics::Output::Lrc, "LRC"),
                                (lyrics::Output::Spl, "SPL"),
                            ]
                            .into_iter()
                            .enumerate()
                            .map(|(i, (format, title))| {
                                ui::track_segment(
                                    ("lyric-format", i),
                                    title,
                                    self.lyric_output == format,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.lyric_output = format;
                                        this.status = if format == lyrics::Output::Ttml {
                                            "TTML 保留逐词、翻译和声部"
                                        } else if format == lyrics::Output::Lrc {
                                            "注意：LRC 将丢弃逐词与声部；点击转换后才写入"
                                        } else {
                                            "注意：此格式不保留 TTML 声部和扩展标记"
                                        }
                                        .into();
                                        cx.notify();
                                    },
                                ))
                            }),
                        ),
                    )
                    .child(div().flex_1())
                    .child(
                        ui::icon_button(
                            "lyric-format-apply",
                            "replace",
                            "按所选格式转换草稿（LRC 会丢失逐词；非 TTML 丢失声部）",
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.request_lyric_output(0, window, cx);
                        })),
                    )
                    .child(
                        ui::icon_button("lyric-save", "save", "写入歌词 · Ctrl+S").on_click(
                            cx.listener(|this, _, window, cx| {
                                this.request_lyric_output(2, window, cx)
                            }),
                        ),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .px_4()
                    .py_1()
                    .child(label(self.status.clone()).truncate()),
            )
            .when_some(self.lyric_output_intent, |d, intent| {
                let buttons = div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        ui::icon_button("cancel-lyric-loss", "x", "返回编辑").on_click(
                            cx.listener(|this, _, _, cx| {
                                this.lyric_output_intent = None;
                                cx.notify();
                            }),
                        ),
                    )
                    .child(
                        ui::icon_button("confirm-lyric-loss", "check", "确认转换并继续").on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.perform_lyric_output(intent, window, cx);
                            }),
                        ),
                    );
                let dialog = div()
                    .w_full()
                    .max_w(px(400.))
                    .rounded(px(12.))
                    .bg(theme_color(0xffffff, 0x222326))
                    .border_1()
                    .border_color(line())
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(heading("确认转换歌词格式"))
                    .children(
                        self.lyric_document
                            .losses(self.lyric_output)
                            .into_iter()
                            .map(label),
                    )
                    .child(label("保留全部信息可返回选择 TTML。继续会按所选格式处理。"))
                    .child(buttons);
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .bg(rgba(0x00000066))
                        .occlude()
                        .p_4()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(dialog),
                )
            })
    }

    fn render_lyric_details(&self, cx: &mut Context<Self>) -> Div {
        let length = self.lyric_document.lines.len();
        let word_list = div().flex().flex_wrap().gap_2().children(
            self.lyric_document
                .lines
                .get(self.lyric_line)
                .into_iter()
                .flat_map(|l| l.words.iter())
                .enumerate()
                .map(|(i, w)| {
                    let seek = w.start;
                    let playing = self.lyric_playback().is_some_and(|p| {
                        let t = p.sink.get_pos().as_millis() as u64;
                        t >= w.start && t < w.end
                    });
                    div()
                        .id(("lyric-word", i))
                        .min_w(px(94.))
                        .max_w(px(160.))
                        .px_2()
                        .py_1()
                        .rounded(px(6.))
                        .border_1()
                        .border_color(if i == self.lyric_word {
                            theme_color(0x3b82f6, 0x88baff)
                        } else {
                            line()
                        })
                        .when(playing, |d| d.bg(theme_rgba(0x3b82f620, 0x65aaff30)))
                        .flex()
                        .flex_col()
                        .items_center()
                        .cursor_pointer()
                        .child(
                            label(lyrics::format_time(w.start))
                                .text_color(theme_color(0x176847, 0x88d9b8)),
                        )
                        .child(div().max_w_full().truncate().child(w.text.clone()))
                        .child(
                            label(lyrics::format_time(w.end))
                                .text_color(theme_color(0x992e49, 0xf0a2b3)),
                        )
                        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                            if this.flush_lyric_inputs(window, cx) {
                                this.lyric_word_select(i, window, cx);
                            }
                            if event.click_count() == 2 {
                                this.lyric_jump(seek, cx);
                            }
                            this.focus_handle.focus(window);
                        }))
                }),
        );

        let field = |title: &'static str, input: &Entity<InputState>| {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(label(title))
                .child(TextInput::new(input))
        };
        div()
            .size_full()
            .min_h_0()
            .overflow_hidden()
            .relative()
            .children(ui::layout_probe("lyric-controls"))
            .child(
                div()
                    .id("lyric-controls-scroll")
                    .w_full()
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(label(format!(
                        "第 {} / {} 句",
                        this_line(self.lyric_line, length),
                        length
                    )))
                    .map(|d| {
                        d.child(
                            div()
                                .flex()
                                .gap_2()
                                .child(field("句首", &self.lyric_time))
                                .child(field("句末", &self.lyric_end)),
                        )
                        .child(field("正文 · 含词轴时请在下方改字", &self.lyric_text))
                        .child(field("译文", &self.lyric_translation))
                        .child(field("音译", &self.lyric_romanization))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .child(
                                    ui::control_track().children(
                                        [("v1", "主唱（左）"), ("v2", "对唱（右）")]
                                            .into_iter()
                                            .enumerate()
                                            .map(|(i, (voice, title))| {
                                                ui::track_segment(
                                                    ("lyric-voice", i),
                                                    title,
                                                    self.lyric_voice.read(cx).value().as_str()
                                                        == voice
                                                        || (i == 0
                                                            && self
                                                                .lyric_voice
                                                                .read(cx)
                                                                .value()
                                                                .is_empty()),
                                                )
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        if this.flush_lyric_inputs(window, cx) {
                                                            this.lyric_voice.update(
                                                                cx,
                                                                |input, cx| {
                                                                    input.set_value(
                                                                        voice, window, cx,
                                                                    )
                                                                },
                                                            );
                                                            this.flush_lyric_inputs(window, cx);
                                                        }
                                                    },
                                                ))
                                            }),
                                    ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(label("背景人声"))
                                        .child(
                                            ui::switch(
                                                "lyric-background",
                                                self.lyric_document
                                                    .lines
                                                    .get(self.lyric_line)
                                                    .is_some_and(|l| l.background),
                                            )
                                            .on_click(
                                                cx.listener(|this, _, window, cx| {
                                                    if this.flush_lyric_inputs(window, cx) {
                                                        if let Some(line) = this
                                                            .lyric_document
                                                            .lines
                                                            .get_mut(this.lyric_line)
                                                        {
                                                            line.background = !line.background;
                                                        }
                                                        this.sync_lyric_document(window, cx);
                                                    }
                                                }),
                                            ),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_1()
                                .child(
                                    ui::icon_button("line-commit", "check", "应用本句修改")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.flush_lyric_inputs(window, cx);
                                        })),
                                )
                                .child(
                                    ui::icon_button(
                                        "line-add-before",
                                        "list-start",
                                        "在当前句前新增",
                                    )
                                    .on_click(cx.listener(
                                        |this, _, window, cx| {
                                            if !this.flush_lyric_inputs(window, cx) {
                                                return;
                                            }
                                            let i = this
                                                .lyric_line
                                                .min(this.lyric_document.lines.len());
                                            this.lyric_document
                                                .lines
                                                .insert(i, lyrics::Line::default());
                                            this.sync_lyric_document(window, cx);
                                            this.lyric_select_line(i, window, cx);
                                        },
                                    )),
                                )
                                .child(
                                    ui::icon_button("line-add", "list-end", "在当前句后新增")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            if !this.flush_lyric_inputs(window, cx) {
                                                return;
                                            }
                                            let i = (this.lyric_line + 1)
                                                .min(this.lyric_document.lines.len());
                                            this.lyric_document
                                                .lines
                                                .insert(i, lyrics::Line::default());
                                            this.sync_lyric_document(window, cx);
                                            this.lyric_select_line(i, window, cx);
                                        })),
                                )
                                .child(
                                    ui::icon_button("line-delete", "trash-2", "删除选中句")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.lyric_delete(window, cx)
                                        })),
                                )
                                .child(
                                    ui::icon_button("line-up", "arrow-up", "上移当前句").on_click(
                                        cx.listener(|this, _, window, cx| {
                                            this.move_lyric_line(-1, window, cx)
                                        }),
                                    ),
                                )
                                .child(
                                    ui::icon_button("line-down", "arrow-down", "下移当前句")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.move_lyric_line(1, window, cx)
                                        })),
                                ),
                        )
                    })
                    .map(|d| {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(label("逐词时间与文本").flex_1())
                                .child(
                                    ui::icon_button(
                                        "prepare-words",
                                        "whole-word",
                                        "按字 / 英文词拆分",
                                    )
                                    .on_click(cx.listener(
                                        |this, _, window, cx| {
                                            if this.flush_lyric_inputs(window, cx) {
                                                this.lyric_document.prepare_words(this.lyric_line);
                                                this.sync_lyric_document(window, cx);
                                                this.lyric_word_select(0, window, cx);
                                            }
                                        },
                                    )),
                                ),
                        )
                        .child(word_list)
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .child(field("词首", &self.lyric_word_start))
                                .child(field("词末", &self.lyric_word_end)),
                        )
                        .child(field("词文本", &self.lyric_word_text))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_1()
                                .child(
                                    ui::icon_button("word-commit", "check", "应用当前词").on_click(
                                        cx.listener(|this, _, window, cx| {
                                            if this.flush_lyric_inputs(window, cx) {
                                                this.lyric_select_line(this.lyric_line, window, cx);
                                            }
                                        }),
                                    ),
                                )
                                .child(
                                    ui::icon_button("word-split", "whole-word", "拆分当前词")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.edit_lyric_words(0, window, cx)
                                        })),
                                )
                                .child(
                                    ui::icon_button("word-merge", "replace", "合并当前词与下一词")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.edit_lyric_words(1, window, cx)
                                        })),
                                )
                                .child(
                                    ui::icon_button(
                                        "word-syllables",
                                        "list",
                                        "按英语音节细分，保留原词时间范围",
                                    )
                                    .on_click(cx.listener(
                                        |this, _, window, cx| this.edit_lyric_words(2, window, cx),
                                    )),
                                ),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .flex_wrap()
                            .child(label("平移"))
                            .child(
                                ui::icon_button("shift-left", "rewind", "按输入毫秒数提前选中歌词")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.shift_lyric_input(-1, window, cx)
                                    })),
                            )
                            .child(
                                div()
                                    .w(px(88.))
                                    .flex_none()
                                    .child(TextInput::new(&self.lyric_offset)),
                            )
                            .child(label("ms"))
                            .child(
                                ui::icon_button(
                                    "shift-right",
                                    "fast-forward",
                                    "按输入毫秒数延后选中歌词",
                                )
                                .on_click(cx.listener(
                                    |this, _, window, cx| this.shift_lyric_input(1, window, cx),
                                )),
                            ),
                    )
                    .map(|d| {
                        self.scrollers
                            .lyric_details
                            .render("lyric-details-scroll", d)
                    }),
            )
    }
    fn move_lyric_line(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.flush_lyric_inputs(window, cx) {
            return;
        }
        let i = self.lyric_line;
        let j = i.saturating_add_signed(delta);
        if j != i && j < self.lyric_document.lines.len() {
            self.lyric_document.lines.swap(i, j);
            self.sync_lyric_document(window, cx);
            self.lyric_select_line(j, window, cx);
        }
    }
    fn edit_lyric_words(&mut self, action: u8, window: &mut Window, cx: &mut Context<Self>) {
        if !self.flush_lyric_inputs(window, cx) {
            return;
        }
        let changed = match action {
            0 => self
                .lyric_document
                .split_word(self.lyric_line, self.lyric_word),
            1 => self
                .lyric_document
                .merge_word(self.lyric_line, self.lyric_word),
            _ => {
                self.lyric_document.prepare_syllables(self.lyric_line);
                true
            }
        };
        if changed {
            self.sync_lyric_document(window, cx);
            self.lyric_word_select(self.lyric_word, window, cx);
        } else {
            self.status = "当前词无法进行该操作".into();
            cx.notify();
        }
    }
    fn analyze_lyrics_audio(&mut self, cx: &mut Context<Self>) {
        if self.lyric_analysis_busy {
            return;
        }
        let Some(path) = self.selected_library_path.clone() else {
            return;
        };
        self.lyric_analysis_busy = true;
        let selected = path.clone();
        self.lyric_analysis_cancel = Arc::new(AtomicBool::new(false));
        let cancel = self.lyric_analysis_cancel.clone();
        let token = cancel.clone();
        let task = self
            .runtime
            .spawn_blocking(move || audio_analysis::analyze(&path, &cancel));
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if !Arc::ptr_eq(&this.lyric_analysis_cancel, &token) {
                    return;
                }
                this.lyric_analysis_busy = false;
                if token.load(Ordering::Relaxed)
                    || this.selected_library_path.as_ref() != Some(&selected)
                {
                    return;
                }
                match result {
                    Ok(Ok(a)) => {
                        this.lyric_audio_duration = a.duration_ms;
                        this.lyric_analysis = Some(Arc::new(gpui::Image::from_bytes(
                            gpui::ImageFormat::Png,
                            a.png,
                        )));
                        this.status = "上方波形、下方频谱；点击定位播放".into();
                    }
                    Ok(Err(e)) => this.status = format!("音频分析失败：{e}"),
                    Err(_) => this.status = "音频分析任务退出".into(),
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn lyric_transport(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let pos = self
            .lyric_playback()
            .map(|p| p.sink.get_pos().as_millis() as u64)
            .unwrap_or(0);
        let paused = self
            .lyric_playback()
            .is_none_or(|p| p.sink.is_paused() || p.sink.empty());
        let playback = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap_1()
            .child(
                ui::icon_button(
                    "lyric-play",
                    if paused { "play" } else { "pause" },
                    "播放 / 暂停 · 空格",
                )
                .on_click(cx.listener(|this, _, _, cx| this.lyric_play(cx))),
            )
            .child(
                ui::icon_button("lyric-seek-back", "skip-back", "后退 5 秒")
                    .on_click(cx.listener(|this, _, _, cx| this.lyric_seek(-5000, cx))),
            )
            .child(
                ui::icon_button("lyric-seek-forward", "skip-forward", "前进 5 秒")
                    .on_click(cx.listener(|this, _, _, cx| this.lyric_seek(5000, cx))),
            )
            .child(
                label(format!(
                    "{} / {}",
                    lyrics::format_time(pos),
                    lyrics::format_time(
                        self.lyric_playback()
                            .map(|p| p.duration_ms)
                            .filter(|d| *d > 0)
                            .unwrap_or_else(|| if self.lyric_audio_duration > 0 {
                                self.lyric_audio_duration
                            } else {
                                self.selected_library_path
                                    .as_ref()
                                    .and_then(|path| self.library_track(path))
                                    .map(|track| track.duration_seconds * 1000)
                                    .unwrap_or(0)
                            })
                    )
                ))
                .whitespace_nowrap()
                .flex_none(),
            )
            .child(
                ui::icon_button(
                    "lyric-speed",
                    "gauge",
                    "循环播放速度：0.5 / 0.75 / 1 / 1.25 / 1.5",
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.lyric_speed = if this.lyric_speed < 0.7 {
                        0.75
                    } else if this.lyric_speed < 0.9 {
                        1.
                    } else if this.lyric_speed < 1.1 {
                        1.25
                    } else if this.lyric_speed < 1.4 {
                        1.5
                    } else {
                        0.5
                    };
                    if this.lyric_playback().is_some() {
                        this.audition.set_speed(this.lyric_speed);
                    }
                    cx.notify();
                })),
            )
            .child(
                label(format!("{}×", self.lyric_speed))
                    .w(px(32.))
                    .flex_none(),
            )
            .child(div().flex_1())
            .child(
                ui::icon_button("analyze-audio", "audio-lines", "生成波形与频谱（按需分析）")
                    .when(self.lyric_analysis_busy, |d| {
                        d.opacity(0.35).cursor_default()
                    })
                    .when(!self.lyric_analysis_busy, |d| {
                        d.on_click(cx.listener(|this, _, _, cx| this.analyze_lyrics_audio(cx)))
                    }),
            )
            .child(
                ui::icon_button("open-calibration", "timer", "鼓点校准输入延迟").on_click(
                    cx.listener(|this, _, window, cx| {
                        if !this.flush_lyric_inputs(window, cx) {
                            return;
                        }
                        this.audition.pause();
                        this.open_overlay(crate::overlays::Overlay::Calibration, cx);
                        this.focus_handle.focus(window);
                        cx.notify();
                    }),
                ),
            )
            .child(
                ui::check_toggle(
                    "follow-playback",
                    "跟随播放",
                    self.settings.lyric_follow_playback,
                )
                .min_h(px(28.))
                .h(px(28.))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.settings.lyric_follow_playback = !this.settings.lyric_follow_playback;
                    this.lyric_last_followed_line = None;
                    if this.settings.lyric_follow_playback
                        && let Some(pos) = this
                            .lyric_playback()
                            .map(|p| p.sink.get_pos().as_millis() as u64)
                    {
                        let line = lyrics::playing_line(&this.lyric_document.lines, pos);
                        this.scrollers.lyric_motion.request_snap(line.unwrap_or(0));
                        this.lyric_last_followed_line = line;
                    }
                    this.persist_preferences(cx);
                })),
            );
        let can_stamp = self
            .lyric_playback()
            .is_some_and(|p| !p.sink.is_paused() && !p.sink.empty());
        div()
            .id("lyric-transport")
            .px_4()
            .pb_2()
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .child(playback)
            .when(self.lyric_mode == lyrics::Mode::Timing, |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .flex_wrap()
                        .gap_1()
                        .child(
                            ui::control_track()
                                .child(
                                    ui::track_segment(
                                        "capture-lines",
                                        "句轴",
                                        !self.lyric_word_capture,
                                    )
                                    .on_click(cx.listener(
                                        |this, _, window, cx| {
                                            if this.flush_lyric_inputs(window, cx) {
                                                this.finish_lyric_capture(window, cx);
                                                this.lyric_word_capture = false;
                                                this.lyric_select_line(this.lyric_line, window, cx);
                                            }
                                        },
                                    )),
                                )
                                .child(
                                    ui::track_segment(
                                        "capture-words",
                                        "词轴",
                                        self.lyric_word_capture,
                                    )
                                    .on_click(cx.listener(
                                        |this, _, window, cx| {
                                            if this.flush_lyric_inputs(window, cx) {
                                                this.finish_lyric_capture(window, cx);
                                                this.lyric_document.prepare_words(this.lyric_line);
                                                this.sync_lyric_document(window, cx);
                                                this.lyric_word_capture = true;
                                                this.lyric_word_select(0, window, cx);
                                            }
                                        },
                                    )),
                                ),
                        )
                        .child(div().w(px(6.)).flex_none())
                        .when(self.lyric_word_capture, |d| {
                            d.children(
                                [
                                    ("timing-start", "F 词首", lyrics::TimingMark::Start),
                                    ("timing-connect", "G 连续", lyrics::TimingMark::Connect),
                                    ("timing-end", "H 词尾", lyrics::TimingMark::End),
                                ]
                                .into_iter()
                                .map(|(id, text, mark)| {
                                    ui::button(id, text)
                                        .h(px(28.))
                                        .px(px(10.))
                                        .text_size(px(12.))
                                        .when(!can_stamp, |d| d.opacity(0.35).cursor_default())
                                        .when(can_stamp, |d| {
                                            d.on_click(cx.listener(move |this, _, window, cx| {
                                                this.lyric_timing_mark(mark, window, cx)
                                            }))
                                        })
                                }),
                            )
                        })
                        .when(!self.lyric_word_capture, |d| {
                            d.child(
                                ui::icon_button(
                                    "lyric-stamp",
                                    "mic-vocal",
                                    "按住 F8 记录句首和句末；单击记录句首",
                                )
                                .when(!can_stamp, |d| d.opacity(0.35).cursor_default())
                                .when(can_stamp, |d| {
                                    d.on_click(cx.listener(|this, _, window, cx| {
                                        this.stamp_current_lyric(window, cx)
                                    }))
                                }),
                            )
                            .child(label("F8 按住录制首尾"))
                        })
                        .child(div().flex_1())
                        .child(label(format!("补偿 {} ms", self.lyric_latency))),
                )
            })
    }
}
fn this_line(index: usize, length: usize) -> usize {
    if length == 0 { 0 } else { index + 1 }
}
