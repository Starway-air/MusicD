//! Frame-driven scrolling shared by virtual lists and forms. No idle timer.
use gpui::{prelude::*, *};
use gpui_component::scroll::{ScrollHandleOffsetable, Scrollbar, ScrollbarState};
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

#[derive(Clone)]
pub enum Target {
    Uniform(UniformListScrollHandle),
    List(ListState),
    Form(ScrollHandle),
}
impl Target {
    fn offset(&self) -> f32 {
        match self {
            Self::Uniform(h) => f32::from(ScrollHandleOffsetable::offset(h).y),
            Self::List(h) => f32::from(h.scroll_px_offset_for_scrollbar().y),
            Self::Form(h) => f32::from(h.offset().y),
        }
    }
    fn limit(&self) -> f32 {
        match self {
            Self::Uniform(h) => f32::from(h.0.borrow().base_handle.max_offset().height),
            Self::List(h) => f32::from(h.max_offset_for_scrollbar().height),
            Self::Form(h) => f32::from(h.max_offset().height),
        }
        .max(0.)
    }
    fn set(&self, y: f32) {
        let p = point(px(0.), px(y));
        match self {
            Self::Uniform(h) => ScrollHandleOffsetable::set_offset(h, p),
            Self::List(h) => h.set_offset_from_scrollbar(p),
            Self::Form(h) => h.set_offset(p),
        }
    }
}
#[derive(Default)]
struct Motion {
    target: f32,
    expected: f32,
    running: bool,
    last: Option<Instant>,
    user_at: Option<Instant>,
    pending: Option<usize>,
}
#[derive(Clone, Default)]
pub struct Smooth(Rc<RefCell<Motion>>);
impl Smooth {
    pub fn request_reveal(&self, index: usize) {
        self.0.borrow_mut().pending = Some(index);
    }
    pub fn to(&self, target: Target, y: f32, user: bool, window: &mut Window, cx: &mut App) {
        let current = target.offset();
        let mut s = self.0.borrow_mut();
        if !user
            && s.user_at
                .is_some_and(|t| t.elapsed() < Duration::from_secs(2))
        {
            return;
        }
        if user {
            s.user_at = Some(Instant::now());
        }
        s.target = y.clamp(-target.limit(), 0.);
        if (s.target - current).abs() < 0.5 {
            return;
        }
        if s.running {
            // Continue the pending frame from a scrollbar or keyboard position.
            if (current - s.expected).abs() > 2. {
                s.expected = current;
                s.last = Some(Instant::now());
            }
            return;
        }
        s.running = true;
        s.expected = current;
        s.last = Some(Instant::now());
        drop(s);
        self.frame(target, window, cx);
    }
    fn wheel(&self, target: Target, delta: f32, window: &mut Window, cx: &mut App) -> bool {
        let current = target.offset();
        let s = self.0.borrow();
        let base = if s.running && (current - s.expected).abs() < 2. {
            s.target
        } else {
            current
        };
        let goal = (base + delta).clamp(-target.limit(), 0.);
        drop(s);
        if (goal - current).abs() < 0.5 {
            return false;
        }
        self.to(target, goal, true, window, cx);
        true
    }
    fn frame(&self, target: Target, window: &mut Window, cx: &mut App) {
        let smooth = self.clone();
        // refresh is valid in input handlers too; request_animation_frame requires paint.
        window.refresh();
        window.on_next_frame(move |window, cx| {
            let current = target.offset();
            let mut s = smooth.0.borrow_mut();
            // A scrollbar drag or keyboard jump takes control immediately.
            if (current - s.expected).abs() > 2. {
                s.running = false;
                return;
            }
            let dt = s
                .last
                .replace(Instant::now())
                .map_or(0.016, |t| t.elapsed().as_secs_f32())
                .min(0.05);
            s.target = s.target.clamp(-target.limit(), 0.);
            let next = step(current, s.target, dt);
            s.expected = next;
            let again = (s.target - next).abs() > 0.1;
            s.running = again;
            drop(s);
            target.set(next);
            window.refresh();
            if again {
                smooth.frame(target, window, cx);
            }
        });
        let _ = cx;
    }
    /// Capture before single-line inputs consume wheel events. Occluded dialogs are respected.
    pub fn region(&self, target: Target) -> impl IntoElement {
        let smooth = self.clone();
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox, window, cx| {
                if let Target::List(list) = &target {
                    let pending = smooth.0.borrow_mut().pending.take();
                    if let Some(index) = pending {
                        smooth.reveal(list, index, window, cx);
                    }
                }
                let target = target.clone();
                let smooth = smooth.clone();
                let hitbox = hitbox.clone();
                let line_height = window.line_height();
                window.on_mouse_event(move |e: &ScrollWheelEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture && hitbox.should_handle_scroll(window) {
                        let delta = f32::from(e.delta.pixel_delta(line_height).y);
                        if delta.abs() > 0.01 && smooth.wheel(target.clone(), delta, window, cx) {
                            cx.stop_propagation();
                        }
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    }
    pub fn reveal(&self, list: &ListState, index: usize, window: &mut Window, cx: &mut App) {
        let viewport = list.viewport_bounds();
        if let Some(bounds) = list.bounds_for_item(index) {
            let current = f32::from(list.scroll_px_offset_for_scrollbar().y);
            let delta = f32::from(bounds.center().y - viewport.center().y);
            self.to(
                Target::List(list.clone()),
                current - delta,
                false,
                window,
                cx,
            );
        } else if !self
            .0
            .borrow()
            .user_at
            .is_some_and(|t| t.elapsed() < Duration::from_secs(2))
        {
            // A distant seek can target an unmeasured row: anchor logically, then layout
            // measures only its visible neighbourhood. Sequential playback stays animated.
            list.scroll_to(ListOffset {
                item_ix: index,
                offset_in_item: -viewport.size.height / 2. + px(21.),
            });
            window.refresh();
        }
    }
}
fn step(current: f32, target: f32, dt: f32) -> f32 {
    if (target - current).abs() < 0.5 {
        target
    } else {
        current + (target - current) * (1. - (-dt / 0.045).exp())
    }
}
/// Anchor the component's absolute scrollbar to the viewport, not after its content.
pub fn vertical_bar(
    state: &ScrollbarState,
    handle: &(impl ScrollHandleOffsetable + Clone + 'static),
) -> Div {
    div()
        .absolute()
        .top_0()
        .right_0()
        .bottom_0()
        .w(px(12.))
        .child(Scrollbar::vertical(state, handle))
}
#[derive(Default)]
pub struct Form {
    pub handle: ScrollHandle,
    bar: ScrollbarState,
    smooth: Smooth,
}
impl Form {
    pub fn reset_scroll(&self) {
        *self.smooth.0.borrow_mut() = Motion::default();
        self.handle.set_offset(point(px(0.), px(0.)));
    }
    pub fn render(&self, id: &'static str, content: impl IntoElement) -> Div {
        div()
            .relative()
            .size_full()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .child(
                div()
                    .id(id)
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.handle)
                    .child(content),
            )
            .child(self.smooth.region(Target::Form(self.handle.clone())))
            .child(vertical_bar(&self.bar, &self.handle))
    }
}
#[cfg(test)]
mod tests {
    use super::step;
    #[test]
    fn motion_is_monotonic_in_both_directions_and_settles() {
        for (mut x, goal) in [(0., -500.), (-500., 0.)] {
            for _ in 0..60 {
                let next = step(x, goal, 0.016);
                assert!((goal - next).abs() <= (goal - x).abs());
                assert!((-500. ..=0.).contains(&next));
                x = next;
            }
            assert_eq!(x, goal);
        }
    }
}
