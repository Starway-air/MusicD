//! Zoomable waveform/spectrum timeline. Drag edits are committed once on release.
use crate::workspace::{label, line};
use crate::*;
use gpui::{prelude::*, *};
use std::{cell::Cell, rc::Rc};
#[derive(Clone, Copy)]
enum Edge {
    Move,
    Start,
    End,
}
#[derive(Clone, Copy)]
struct Drag {
    line: usize,
    word: usize,
    edge: Edge,
    x: f32,
    start: u64,
    end: u64,
    next_start: u64,
    next_end: u64,
}
pub(crate) struct Timeline {
    pub start: u64,
    pub span: u64,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    drag: Option<Drag>,
}
impl Default for Timeline {
    fn default() -> Self {
        Self {
            start: 0,
            span: 0,
            bounds: Rc::new(Cell::new(Bounds::default())),
            drag: None,
        }
    }
}
impl Timeline {
    pub(crate) fn follow(&mut self, position: u64, duration: u64) {
        if self.drag.is_some() {
            return;
        }
        if self.span == 0 {
            self.span = duration.min(12_000);
        }
        let (_, span) = self.view(duration);
        self.start = position
            .saturating_sub(span / 2)
            .min(duration.saturating_sub(span));
    }
    fn view(&self, duration: u64) -> (u64, u64) {
        let span = if self.span == 0 {
            duration
        } else {
            self.span.min(duration)
        }
        .max(1);
        (self.start.min(duration.saturating_sub(span)), span)
    }
}
pub(crate) fn drag_interval(
    start: u64,
    end: u64,
    delta: i64,
    edge: u8,
    duration: u64,
) -> (u64, u64) {
    match edge {
        1 => (start.saturating_add_signed(delta).min(end), end),
        2 => (
            start,
            end.saturating_add_signed(delta)
                .clamp(start, duration.max(start)),
        ),
        _ => {
            let length = end.saturating_sub(start);
            let a = start
                .saturating_add_signed(delta)
                .min(duration.saturating_sub(length));
            (a, a.saturating_add(length))
        }
    }
}
impl MusicDesk {
    pub(crate) fn lyric_timeline_move(&mut self, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        if let Some(drag) = &mut self.lyric_timeline.drag {
            let width = f32::from(self.lyric_timeline.bounds.get().size.width).max(1.);
            let span = if self.lyric_timeline.span == 0 {
                self.lyric_audio_duration
            } else {
                self.lyric_timeline.span
            };
            let delta = ((f32::from(e.position.x) - drag.x) / width * span as f32) as i64;
            let (a, b) = drag_interval(
                drag.start,
                drag.end,
                delta,
                match drag.edge {
                    Edge::Move => 0,
                    Edge::Start => 1,
                    Edge::End => 2,
                },
                self.lyric_audio_duration,
            );
            drag.next_start = a;
            drag.next_end = b;
            cx.notify();
        }
    }
    pub(crate) fn lyric_timeline_release(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.lyric_timeline.drag.take() else {
            return;
        };
        if let Some(l) = self.lyric_document.lines.get_mut(drag.line)
            && let Some(w) = l.words.get_mut(drag.word)
        {
            w.start = drag.next_start;
            w.end = drag.next_end;
            l.time_ms = l.words.first().map(|w| w.start);
            l.end_ms = l.words.last().map(|w| w.end);
            self.sync_lyric_document(window, cx);
            self.lyric_select_line(drag.line, window, cx);
            self.lyric_word_select(drag.word, window, cx);
        }
        cx.notify();
    }
    /// Non-mutating check used by the Escape overlay ordering.
    pub(crate) fn timeline_drag_active(&self) -> bool {
        self.lyric_timeline.drag.is_some()
    }

    pub(crate) fn cancel_timeline_drag(&mut self) -> bool {
        self.lyric_timeline.drag.take().is_some()
    }
    fn zoom_lyric_timeline(&mut self, factor: f32, cx: &mut Context<Self>) {
        let duration = self.lyric_audio_duration.max(1);
        let (start, span) = self.lyric_timeline.view(duration);
        let center = self
            .lyric_document
            .lines
            .get(self.lyric_line)
            .and_then(|l| l.words.get(self.lyric_word))
            .map(|w| (w.start + w.end) / 2)
            .unwrap_or(start + span / 2)
            .min(duration);
        let span = (span as f32 * factor) as u64;
        let span = span.clamp(1000.min(duration), duration);
        self.lyric_timeline.span = span;
        self.lyric_timeline.start = center
            .saturating_sub(span / 2)
            .min(duration.saturating_sub(span));
        cx.notify();
    }
    pub(crate) fn render_lyric_timeline(
        &self,
        image: Arc<gpui::Image>,
        cx: &mut Context<Self>,
    ) -> Div {
        let duration = self.lyric_audio_duration.max(1);
        let (start, span) = self.lyric_timeline.view(duration);
        let width = (self.workspace_width - 32.).max(1.);
        let cells = self.lyric_timeline.bounds.clone();
        let position = self
            .lyric_playback()
            .map(|p| p.sink.get_pos().as_millis() as u64);
        let words = self
            .lyric_document
            .lines
            .get(self.lyric_line)
            .map(|l| l.words.as_slice())
            .unwrap_or_default();
        let plot = div()
            .id("lyric-audio-overview")
            .children(ui::layout_probe("lyric-timeline"))
            .relative()
            .w_full()
            .h(px(if self.workspace_height < 650. {
                36.
            } else {
                112.
            }))
            .overflow_hidden()
            .rounded(px(8.))
            .border_1()
            .border_color(line())
            .cursor_pointer()
            .child(
                img(image)
                    .absolute()
                    .top_0()
                    .h_full()
                    .w(px(width * duration as f32 / span as f32))
                    .left(px(-(start as f32 / span as f32) * width))
                    .object_fit(ObjectFit::Fill),
            )
            .child(
                canvas(move |bounds, _, _| cells.set(bounds), |_, _, _, _| {})
                    .absolute()
                    .size_full(),
            )
            .when_some(
                position.filter(|t| *t >= start && *t <= start + span),
                |d, t| {
                    d.child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .w(px(1.))
                            .left(px((t - start) as f32 / span as f32 * width))
                            .bg(ui::tokens::accent()),
                    )
                },
            )
            .children(words.iter().enumerate().filter_map(|(i, word)| {
                let (a, b) = self
                    .lyric_timeline
                    .drag
                    .filter(|d| d.line == self.lyric_line && d.word == i)
                    .map(|d| (d.next_start, d.next_end))
                    .unwrap_or((word.start, word.end));
                if b < start || a > start + span {
                    return None;
                }
                let left = (a.max(start) - start) as f32 / span as f32 * width;
                let right = (b.min(start + span) - start) as f32 / span as f32 * width;
                Some(
                    div()
                        .id(("timeline-word", i))
                        .absolute()
                        .bottom_0()
                        .left(px(left))
                        .w(px((right - left).max(8.)))
                        .h(px(22.))
                        .rounded(px(3.))
                        .bg(ui::tokens::accent_line())
                        .border_1()
                        .border_color(ui::tokens::accent())
                        .overflow_hidden()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                                if !this.flush_lyric_inputs(window, cx) {
                                    return;
                                }
                                this.lyric_word_select(i, window, cx);
                                this.lyric_timeline.drag = Some(Drag {
                                    line: this.lyric_line,
                                    word: i,
                                    edge: Edge::Move,
                                    x: f32::from(e.position.x),
                                    start: a,
                                    end: b,
                                    next_start: a,
                                    next_end: b,
                                });
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .px_2()
                                .text_size(px(10.))
                                .truncate()
                                .child(word.text.clone()),
                        )
                        .child(
                            div()
                                .id(("timeline-start", i))
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left_0()
                                .w(px(5.))
                                .cursor_pointer()
                                .bg(ui::tokens::glass_highlight())
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                                        if !this.flush_lyric_inputs(window, cx) {
                                            return;
                                        }
                                        this.lyric_word_select(i, window, cx);
                                        this.lyric_timeline.drag = Some(Drag {
                                            line: this.lyric_line,
                                            word: i,
                                            edge: Edge::Start,
                                            x: f32::from(e.position.x),
                                            start: a,
                                            end: b,
                                            next_start: a,
                                            next_end: b,
                                        });
                                        cx.stop_propagation();
                                        cx.notify();
                                    }),
                                ),
                        )
                        .child(
                            div()
                                .id(("timeline-end", i))
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .right_0()
                                .w(px(5.))
                                .cursor_pointer()
                                .bg(ui::tokens::glass_highlight())
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                                        if !this.flush_lyric_inputs(window, cx) {
                                            return;
                                        }
                                        this.lyric_word_select(i, window, cx);
                                        this.lyric_timeline.drag = Some(Drag {
                                            line: this.lyric_line,
                                            word: i,
                                            edge: Edge::End,
                                            x: f32::from(e.position.x),
                                            start: a,
                                            end: b,
                                            next_start: a,
                                            next_end: b,
                                        });
                                        cx.stop_propagation();
                                        cx.notify();
                                    }),
                                ),
                        ),
                )
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    let bounds = this.lyric_timeline.bounds.get();
                    let ratio = ((f32::from(e.position.x) - f32::from(bounds.origin.x))
                        / f32::from(bounds.size.width).max(1.))
                    .clamp(0., 1.);
                    let target = start + (ratio * span as f32) as u64;
                    if this.lyric_playback().is_some() {
                        let _ = this.audition.seek_ms(target);
                        this.update_audition_lyric_line(target);
                        this.lyric_last_followed_line = None;
                    }
                    cx.notify();
                }),
            );
        div()
            .mx_4()
            .mb_2()
            .flex_none()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .child(plot)
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        ui::icon_button("timeline-zoom-in", "plus", "放大时间轴，围绕所选词")
                            .on_click(
                                cx.listener(|this, _, _, cx| this.zoom_lyric_timeline(0.5, cx)),
                            ),
                    )
                    .child(
                        ui::icon_button("timeline-zoom-out", "minus", "缩小时间轴").on_click(
                            cx.listener(|this, _, _, cx| this.zoom_lyric_timeline(2., cx)),
                        ),
                    )
                    .child(
                        ui::icon_button("timeline-pan-left", "arrow-left", "向前移动半屏")
                            .on_click(cx.listener(|this, _, _, cx| {
                                let (_, span) = this.lyric_timeline.view(this.lyric_audio_duration);
                                this.lyric_timeline.start =
                                    this.lyric_timeline.start.saturating_sub(span / 2);
                                cx.notify();
                            })),
                    )
                    .child(
                        ui::icon_button("timeline-pan-right", "chevron-right", "向后移动半屏")
                            .on_click(cx.listener(|this, _, _, cx| {
                                let (_, span) = this.lyric_timeline.view(this.lyric_audio_duration);
                                this.lyric_timeline.start = (this.lyric_timeline.start + span / 2)
                                    .min(this.lyric_audio_duration.saturating_sub(span));
                                cx.notify();
                            })),
                    )
                    .child(
                        label(format!(
                            "{} — {}",
                            lyrics::format_time(start),
                            lyrics::format_time(start + span)
                        ))
                        .flex_1()
                        .min_w_0()
                        .text_right()
                        .truncate(),
                    ),
            )
    }
}
#[cfg(test)]
mod tests {
    use super::drag_interval;
    #[test]
    fn dragging_preserves_interval_and_clamps_edges() {
        assert_eq!(drag_interval(100, 300, -500, 0, 1000), (0, 200));
        assert_eq!(drag_interval(100, 300, 1000, 0, 1000), (800, 1000));
        assert_eq!(drag_interval(100, 300, 999, 1, 1000), (300, 300));
        assert_eq!(drag_interval(100, 300, -999, 2, 1000), (100, 100));
    }
}

#[cfg(test)]
mod follow_tests {
    use super::Timeline;
    #[test]
    fn follows_center_and_clamps_both_ends_without_losing_zoom() {
        let mut t = Timeline::default();
        t.follow(20_000, 60_000);
        assert_eq!(t.view(60_000), (14_000, 12_000));
        t.span = 4000;
        t.follow(1000, 60_000);
        assert_eq!(t.view(60_000), (0, 4000));
        t.follow(59_000, 60_000);
        assert_eq!(t.view(60_000), (56_000, 4000));
    }
}
