// Wave 4 pages will consume the additional public controls.
#![allow(dead_code)]
use super::{
    components::{color_picker_panel, elevated_surface, glass_surface, icon, scroll_area},
    motion::*,
    template_tokens::*,
};
use gpui::{prelude::*, *};
use std::time::{Duration, Instant};

pub const TOAST_DURATION: Duration = Duration::from_millis(3200);

pub fn toast(text: SharedString, is_error: bool, started: Instant, window: &Window) -> Option<Div> {
    toast_card(text, is_error, started, window).map(|(card, progress)| {
        card.absolute()
            .right(px(20.))
            .bottom(px(14. + 6. * progress))
    })
}

fn toast_card(
    text: SharedString,
    is_error: bool,
    started: Instant,
    window: &Window,
) -> Option<(Div, f32)> {
    let elapsed = started.elapsed();
    let total = TOAST_DURATION;
    if elapsed >= total {
        return None;
    }
    let animate = animations_enabled();
    let progress = if animate {
        window.request_animation_frame();
        ease_out_quint()((elapsed.as_secs_f32() * 1000. / scale_duration(160) as f32).min(1.))
    } else {
        1.
    };
    let bg = if is_error {
        theme_rgba(0xd93838eb, 0xb83232eb)
    } else {
        theme_rgba(0xf7f9fcf5, 0x242730f5)
    };
    let fg = if is_error {
        rgb(0xffffff).into()
    } else {
        theme_color(0x1a1c20, 0xf7f8fa)
    };
    Some((
        div()
            .relative()
            .max_w(px(455.))
            .opacity(progress)
            .overflow_hidden()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(14.))
            .py(px(9.))
            .rounded(px(10.))
            .bg(bg)
            .text_color(fg)
            .text_size(px(12.5))
            .shadow_lg()
            .child(icon(if is_error { "octagon" } else { "check" }, 16., fg))
            .child(div().min_w_0().child(text))
            .when(animate, |d| {
                d.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .h(px(2.))
                        .w(relative(1. - elapsed.as_secs_f32() / total.as_secs_f32()))
                        .bg(fg.opacity(0.65)),
                )
            }),
        progress,
    ))
}

pub struct ToastEntry {
    pub text: SharedString,
    pub is_error: bool,
    pub started: Instant,
}
/// Oldest first. Expired entries take no space.
pub fn toast_stack(entries: &[ToastEntry], window: &Window) -> Div {
    div()
        .absolute()
        .right(px(20.))
        .bottom(px(20.))
        .flex()
        .flex_col()
        .items_end()
        .gap(px(8.))
        .children(entries.iter().filter_map(|entry| {
            toast_card(entry.text.clone(), entry.is_error, entry.started, window)
                .map(|(card, progress)| card.top(px(6. * (1. - progress))))
        }))
}

fn scroll_body(body: impl IntoElement) -> Div {
    scroll_area("body-scroll", body)
}

fn scrim(id: ElementId, on_dismiss: impl Fn(&mut Window, &mut App) + 'static) -> Stateful<Div> {
    div()
        .id(id)
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .bg(rgba(0x08102048))
        .child(
            div()
                .absolute()
                .inset_0()
                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                    cx.stop_propagation();
                    on_dismiss(w, cx);
                }),
        )
}

/// Shared passive scrim for application-owned modals that provide their own dismissal policy.
pub fn modal_scrim(id: impl Into<ElementId>) -> Stateful<Div> {
    div()
        .id(id)
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .p(px(24.))
        .bg(rgba(0x08102048))
}

pub fn drawer_shell(
    id: impl Into<ElementId>,
    seq: usize,
    width: f32,
    header: impl IntoElement,
    body: impl IntoElement,
    on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let panel = glass_surface(div())
        .occlude()
        .w(px(width))
        .max_w_full()
        .h_full()
        .flex()
        .flex_col()
        .child(div().flex_shrink_0().child(header))
        .child(scroll_body(body));
    deferred(
        scrim(id.into(), on_dismiss)
            .justify_end()
            .child(drawer_entrance("drawer", seq, panel)),
    )
    .with_priority(5)
}

pub fn modal_dialog(
    id: impl Into<ElementId>,
    seq: usize,
    width: f32,
    body: impl IntoElement,
    on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let panel = glass_surface(div())
        .occlude()
        .w(px(width))
        .max_w_full()
        .max_h(relative(0.9))
        .flex()
        .flex_col()
        .rounded(px(14.))
        .overflow_hidden()
        .child(scroll_body(body).flex_initial());
    deferred(
        scrim(id.into(), on_dismiss)
            .p(px(20.))
            .items_center()
            .justify_center()
            .child(modal_entrance("modal", seq, panel)),
    )
    .with_priority(5)
}

/// The trigger should stop propagation on mouse down.
pub fn popover_panel(
    id: impl Into<ElementId>,
    seq: usize,
    position: Point<Pixels>,
    width: f32,
    max_height: f32,
    body: impl IntoElement,
    on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let id = id.into();
    let panel = elevated_surface(div())
        .id(id.clone())
        .occlude()
        .w(px(width))
        .max_h(px(max_height))
        .flex()
        .flex_col()
        .p(px(4.))
        .on_mouse_down_out(move |_, w, cx| on_dismiss(w, cx))
        .child(scroll_body(body).flex_initial());
    deferred(
        anchored()
            .position(position)
            .snap_to_window_with_margin(px(8.))
            .child(popover_entrance(id, seq, panel)),
    )
    .with_priority(6)
}

pub fn color_picker_popover(
    scope: &'static str,
    seq: usize,
    position: Point<Pixels>,
    current: [u8; 3],
    on_pick: impl Fn([u8; 3], &mut Window, &mut App) + 'static,
    on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    popover_panel(
        ElementId::NamedChild(std::sync::Arc::new(scope.into()), "picker".into()),
        seq,
        position,
        240.,
        208.,
        color_picker_panel(scope, current, on_pick),
        on_dismiss,
    )
}
