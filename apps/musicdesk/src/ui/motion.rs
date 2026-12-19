// Wave 4 pages will consume the additional public controls.
#![allow(dead_code)]
use super::template_tokens::*;
use gpui::{prelude::*, *};
use std::{
    sync::OnceLock,
    time::{Duration, Instant},
};
fn transition_id(id: impl Into<ElementId>, seq: usize) -> ElementId {
    ElementId::NamedChild(std::sync::Arc::new(id.into()), seq.to_string().into())
}

pub fn page_transition(
    id: impl Into<ElementId>,
    anim_seq: usize,
    child: impl IntoElement,
) -> AnyElement {
    let page = div()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .size_full()
        .flex()
        .flex_col()
        .child(child);
    if !animations_enabled() {
        return page.into_any_element();
    }
    page.relative()
        .with_animation(
            transition_id(id, anim_seq),
            Animation::new(Duration::from_millis(scale_duration(260))),
            |page, t| {
                page.opacity(ease_out_cubic(t))
                    .top(px(7. * (1. - spring_snappy(t))))
            },
        )
        .into_any_element()
}

pub fn fade_panel<E: IntoElement + Styled + 'static>(
    id: impl Into<ElementId>,
    anim_seq: usize,
    panel: E,
) -> AnyElement {
    if !animations_enabled() {
        return panel.into_any_element();
    }
    panel
        .with_animation(
            transition_id(id, anim_seq),
            Animation::new(Duration::from_millis(scale_duration(130))).with_easing(ease_out_cubic),
            |panel, t| panel.opacity(t),
        )
        .into_any_element()
}

pub fn dialog_entrance<E: IntoElement + Styled + 'static>(
    id: impl Into<ElementId>,
    panel: E,
) -> AnyElement {
    modal_entrance(id, 0, panel)
}

pub(super) fn dot_marker(size: f32, color: Hsla) -> Div {
    div()
        .size(px(size))
        .flex_shrink_0()
        .rounded_full()
        .bg(color)
}

pub fn pulse_dot(id: impl Into<ElementId>, size: f32, color: Hsla) -> AnyElement {
    let dot = dot_marker(size, color);
    if !animations_enabled() {
        return dot.into_any_element();
    }
    div()
        .relative()
        .size(px(size))
        .flex_shrink_0()
        .child(dot)
        .with_animation(
            id,
            Animation::new(Duration::from_millis(scale_duration(1600))).repeat(),
            move |mut el, t| {
                for phase in [t, (t + 0.5).fract()] {
                    let r = size * phase;
                    el = el.child(
                        div()
                            .absolute()
                            .left(px(-r))
                            .top(px(-r))
                            .size(px(size + 2. * r))
                            .rounded_full()
                            .border_1()
                            .border_color(color.opacity(0.56 * (1. - phase))),
                    );
                }
                el
            },
        )
        .into_any_element()
}

pub fn loading_dots(size: f32) -> impl IntoElement {
    // 同一时钟驱动三个点，列表中多个加载指示器不共享元素 ID。
    static START: OnceLock<Instant> = OnceLock::new();
    let color = accent();
    gpui::canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let animate = animations_enabled();
            let phase = if animate {
                window.request_animation_frame();
                let period = scale_duration(1050) as u128;
                (START.get_or_init(Instant::now).elapsed().as_millis() % period) as f32
                    / period as f32
            } else {
                0.
            };
            let pulse = pulsating_between(0.25, 1.);
            for i in 0..3 {
                let alpha = if animate {
                    pulse((phase + 1. - i as f32 / 3.).fract())
                } else {
                    1.
                };
                let origin = bounds.origin + point(px(i as f32 * size * 1.75), px(0.));
                let rect = Bounds::new(origin, gpui::size(px(size), px(size)));
                window.paint_quad(fill(rect, color.opacity(alpha)).corner_radii(px(size / 2.)));
            }
        },
    )
    .w(px(size * 4.5))
    .h(px(size))
    .flex_shrink_0()
}

/// Unit mass step response from rest. Time is in seconds.
pub fn spring_eval(t: f32, stiffness: f32, damping: f32) -> f32 {
    if t <= 0. || stiffness <= 0. {
        return 0.;
    }
    let a = damping.max(0.) as f64 * 0.5;
    let k = stiffness as f64;
    let t = t as f64;
    let d = a * a - k;
    let residual = if d.abs() < 1e-9 * k {
        (1. + a * t) * (-a * t).exp()
    } else if d < 0. {
        let w = (-d).sqrt();
        (-a * t).exp() * ((w * t).cos() + a / w * (w * t).sin())
    } else {
        let fast = a + d.sqrt();
        let slow = k / fast;
        (fast * (-slow * t).exp() - slow * (-fast * t).exp()) / (fast - slow)
    };
    (1. - residual) as f32
}

// Presets take normalized GPUI progress and finish exactly at rest.
fn preset(t: f32, k: f32, c: f32) -> f32 {
    if t >= 1. { 1. } else { spring_eval(t, k, c) }
}
pub fn spring_snappy(t: f32) -> f32 {
    preset(t, 110., 18.)
}
pub fn spring_gentle(t: f32) -> f32 {
    preset(t, 81., 18.)
}
pub fn spring_bouncy(t: f32) -> f32 {
    preset(t, 144., 12.)
}
pub fn ease_out_cubic(t: f32) -> f32 {
    1. - (1. - t).powi(3)
}
pub fn ease_out_expo(t: f32) -> f32 {
    if t >= 1. {
        1.
    } else {
        1. - 2f32.powf(-10. * t)
    }
}

fn entrance<E: IntoElement + Styled + 'static>(
    id: ElementId,
    panel: E,
    ms: u64,
    dx: f32,
    dy: f32,
    delay: u64,
) -> AnyElement {
    if !animations_enabled() {
        return panel.into_any_element();
    }
    panel
        .relative()
        .with_animation(
            id,
            Animation::new(Duration::from_millis(scale_duration(ms + delay))),
            move |el, t| {
                let t = ((t * (ms + delay) as f32 - delay as f32) / ms as f32).clamp(0., 1.);
                let rest = 1. - spring_snappy(t);
                el.opacity(ease_out_cubic(t))
                    .left(px(dx * rest))
                    .top(px(dy * rest))
            },
        )
        .into_any_element()
}
pub fn modal_entrance<E: IntoElement + Styled + 'static>(
    id: impl Into<ElementId>,
    seq: usize,
    panel: E,
) -> AnyElement {
    entrance(transition_id(id, seq), panel, 280, 0., 10., 0)
}
pub fn drawer_entrance<E: IntoElement + Styled + 'static>(
    id: impl Into<ElementId>,
    seq: usize,
    panel: E,
) -> AnyElement {
    entrance(transition_id(id, seq), panel, 340, 28., 0., 0)
}
pub fn popover_entrance<E: IntoElement + Styled + 'static>(
    id: impl Into<ElementId>,
    seq: usize,
    panel: E,
) -> AnyElement {
    entrance(transition_id(id, seq), panel, 210, 0., 4., 0)
}
pub fn stagger_item(
    id: impl Into<ElementId>,
    index: usize,
    seq: usize,
    child: impl IntoElement,
) -> AnyElement {
    if index >= 10 || !animations_enabled() {
        return child.into_any_element();
    }
    entrance(
        transition_id(transition_id(id, index), seq),
        div().min_w_0().child(child),
        220,
        0.,
        6.,
        index as u64 * 24,
    )
}

pub fn wave_fill(fraction: f32, color: Hsla) -> impl IntoElement {
    let fraction = fraction.clamp(0., 1.);
    gpui::canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            static CLOCK: OnceLock<Instant> = OnceLock::new();
            let h = f32::from(bounds.size.height);
            let w = f32::from(bounds.size.width);
            let moving = animations_enabled() && fraction > 0. && fraction < 1.;
            let phase = if moving {
                window.request_animation_frame();
                CLOCK.get_or_init(Instant::now).elapsed().as_secs_f32() * 1000.
                    / scale_duration(1800) as f32
            } else {
                0.
            };
            let amplitude = if moving {
                (h * fraction.min(1. - fraction)).min(2.)
            } else {
                0.
            };
            for i in 0..w.ceil() as usize {
                let x = i as f32;
                let y = h * (1. - fraction)
                    + amplitude * ((x / w + phase) * std::f32::consts::TAU).sin();
                window.paint_quad(fill(
                    Bounds::new(
                        bounds.origin + point(px(x), px(y)),
                        size(px((w - x).min(1.)), px(h - y)),
                    ),
                    color,
                ));
            }
        },
    )
    .size_full()
}
pub fn shimmer_skeleton(
    id: impl Into<ElementId>,
    width: f32,
    height: f32,
    radius: f32,
) -> AnyElement {
    let base = div()
        .relative()
        .overflow_hidden()
        .w(px(width))
        .h(px(height))
        .rounded(px(radius))
        .bg(surface_subtle());
    if !animations_enabled() {
        return base.into_any_element();
    }
    base.child(
        div()
            .absolute()
            .h_full()
            .w(px(width * 0.4))
            .rounded_full()
            .bg(ink().opacity(0.05))
            .with_animation(
                id,
                Animation::new(Duration::from_millis(scale_duration(1350))).repeat(),
                move |el, t| el.left(px(width * (1.4 * t - 0.4))),
            ),
    )
    .into_any_element()
}

pub fn spring_smooth(t: f32) -> f32 {
    preset(t, 144., 24.)
}

pub fn subpage_slide_in(id: impl Into<ElementId>, seq: usize, child: impl IntoElement) -> Div {
    let frame = div()
        .w_full()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .flex()
        .flex_col()
        .overflow_hidden();
    let page = div()
        .relative()
        .flex()
        .flex_col()
        .size_full()
        .min_h_0()
        .min_w_0()
        .child(child);
    if !animations_enabled() {
        return frame.child(page);
    }
    frame.child(page.with_animation(
        transition_id(id, seq),
        Animation::new(Duration::from_millis(scale_duration(280))),
        |d, t| {
            d.left(px(20. * (1. - spring_smooth(t))))
                .opacity(ease_out_cubic(t))
        },
    ))
}

/// GPUI hover styles apply immediately. Keep elevation static when motion is disabled.
pub fn hover_lift_card() -> Div {
    super::components::glass_surface(div())
        .relative()
        .rounded(radius_card())
        .bg(card_bg())
        .border_color(line())
        .hover(|s| {
            let s = s.border_color(border_strong());
            if animations_enabled() {
                s.top(px(-1.)).bg(control_hover_bg())
            } else {
                s
            }
        })
}

pub fn shimmer_bar(id: impl Into<ElementId>, width: f32, height: f32) -> Div {
    div().flex_shrink_0().child(shimmer_skeleton(
        id,
        width.max(0.),
        height.max(0.),
        height.max(0.) * 0.5,
    ))
}

#[cfg(test)]
mod tests {
    use super::{spring_bouncy, spring_eval};
    #[test]
    fn spring_eval_regimes() {
        for damping in [10., 20., 30.] {
            assert_eq!(spring_eval(0., 100., damping), 0.);
            assert!((spring_eval(5., 100., damping) - 1.).abs() < 0.0001);
        }
        assert!((spring_eval(0.1, 100., 20.) - (1. - 2. / std::f32::consts::E)).abs() < 1e-5);
        assert!(spring_eval(0.35, 100., 10.) > 1.);
        assert!(spring_eval(0.35, 100., 30.) < spring_eval(0.35, 100., 20.));
        assert_eq!(spring_bouncy(1.), 1.);
    }
}
