//! Frame-driven scrolling shared by virtual lists and forms. No idle timer.
use gpui::{prelude::*, *};
use gpui_component::scroll::ScrollableElement;
use gpui_component::scroll::{ScrollHandleOffsetable, Scrollbar};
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
            Self::Uniform(h) => f32::from(h.0.borrow().base_handle.max_offset().y),
            Self::List(h) => f32::from(h.max_offset_for_scrollbar().y),
            Self::Form(h) => f32::from(h.max_offset().y),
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
    pending: Option<(usize, bool)>,
    refine: Option<usize>,
}
#[derive(Clone, Default)]
pub struct Smooth(Rc<RefCell<Motion>>);
impl Smooth {
    pub fn request_reveal(&self, index: usize) {
        let mut s = self.0.borrow_mut();
        s.pending = Some((index, false));
        s.refine = None;
    }
    /// Immediately anchors/centers `index` without multi-screen smooth scrolling,
    /// avoiding janky height re-estimation oscillation on replay or tab switches.
    pub fn request_snap(&self, index: usize) {
        let mut s = self.0.borrow_mut();
        s.running = false;
        s.pending = Some((index, true));
        s.refine = None;
    }
    /// Keep the clicked folder visible even if many preceding file rows disappear.
    pub fn hold_group(&self, handle: &UniformListScrollHandle, row: usize, height: f32) {
        self.stop();
        let mut offset = ScrollHandleOffsetable::offset(handle);
        offset.y = offset.y.max(px(-(row as f32) * height));
        ScrollHandleOffsetable::set_offset(handle, offset);
    }

    pub fn stop(&self) {
        let mut s = self.0.borrow_mut();
        s.running = false;
        s.refine = None;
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
            s.pending = None;
            s.refine = None;
        }
        s.target = y.clamp(-target.limit(), 0.);
        if (s.target - current).abs() < 0.5 {
            s.running = false;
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
            if !s.running || (current - s.expected).abs() > 2. {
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
                    let (pending, refine) = {
                        let mut s = smooth.0.borrow_mut();
                        let pending = s.pending.take();
                        let refine = if pending.is_some() {
                            None
                        } else {
                            s.refine.take()
                        };
                        (pending, refine)
                    };
                    if let Some((index, snap)) = pending {
                        smooth.reveal_mode(list, index, snap, window, cx);
                    } else if let Some(index) = refine {
                        smooth.refine_center(list, index, window);
                    }
                }
                let target = target.clone();
                let smooth = smooth.clone();
                let hitbox = hitbox.clone();
                let line_height = window.line_height();
                window.on_mouse_event(move |e: &ScrollEvent, phase, window, cx| {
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
    #[cfg(debug_assertions)]
    pub fn reveal(&self, list: &ListState, index: usize, window: &mut Window, cx: &mut App) {
        self.reveal_mode(list, index, false, window, cx);
    }
    fn reveal_mode(
        &self,
        list: &ListState,
        index: usize,
        snap: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let user_recent = self
            .0
            .borrow()
            .user_at
            .is_some_and(|t| t.elapsed() < Duration::from_secs(2));
        if !snap && user_recent {
            return;
        }
        let viewport = list.viewport_bounds();
        let viewport_h = f32::from(viewport.size.height).max(0.);
        if let Some(bounds) = list.bounds_for_item(index) {
            let current = f32::from(list.scroll_px_offset_for_scrollbar().y);
            let limit = f32::from(list.max_offset_for_scrollbar().y).max(0.);
            let delta = f32::from(bounds.center().y - viewport.center().y);
            let desired = (current - delta).clamp(-limit, 0.);
            if (desired - current).abs() < 1.0 {
                self.0.borrow_mut().running = false;
                return;
            }
            if snap || (viewport_h > 0. && (desired - current).abs() > viewport_h * 1.4) {
                self.0.borrow_mut().running = false;
                list.set_offset_from_scrollbar(point(px(0.), px(desired)));
                window.refresh();
            } else {
                self.to(Target::List(list.clone()), desired, false, window, cx);
            }
        } else {
            // Never pass a negative `offset_in_item` to GPUI's `ListState::scroll_to`:
            // List only renders items starting from `item_ix` downward, so a negative
            // offset leaves empty blank space above `item_ix`. Instead anchor a few rows
            // above `index` with `offset_in_item = 0` so preceding rows render immediately,
            // then refine exact vertical centering on the next frame once measured.
            let anchor = safe_anchor_offset(index, viewport_h);
            {
                let mut s = self.0.borrow_mut();
                s.running = false;
                s.refine = if anchor.item_ix > 0 || index > 0 {
                    Some(index)
                } else {
                    None
                };
            }
            list.scroll_to(anchor);
            window.refresh();
        }
    }
    fn refine_center(&self, list: &ListState, index: usize, window: &mut Window) {
        let viewport = list.viewport_bounds();
        let Some(bounds) = list.bounds_for_item(index) else {
            return;
        };
        let current = f32::from(list.scroll_px_offset_for_scrollbar().y);
        let limit = f32::from(list.max_offset_for_scrollbar().y).max(0.);
        let delta = f32::from(bounds.center().y - viewport.center().y);
        let desired = (current - delta).clamp(-limit, 0.);
        if (desired - current).abs() >= 1.5 {
            self.0.borrow_mut().running = false;
            list.set_offset_from_scrollbar(point(px(0.), px(desired)));
            window.refresh();
        }
    }
}
/// Computes a non-negative `ListOffset` that places `index` near the middle of a
/// viewport of height `viewport_h` while ensuring rows above `index` are rendered.
pub(crate) fn safe_anchor_offset(index: usize, viewport_h: f32) -> ListOffset {
    const ESTIMATED_ROW_HEIGHT: f32 = 48.0;
    let lead_rows = if viewport_h > 0. {
        ((viewport_h * 0.5) / ESTIMATED_ROW_HEIGHT).floor() as usize
    } else {
        3
    };
    ListOffset {
        item_ix: index.saturating_sub(lead_rows),
        offset_in_item: px(0.),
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
    _: &(),
    handle: &(impl ScrollHandleOffsetable + gpui_component::scroll::ScrollbarHandle + Clone + 'static),
) -> Div {
    div()
        .absolute()
        .top_0()
        .right_0()
        .bottom_0()
        .w(px(12.))
        .child(Scrollbar::vertical(handle))
}
#[derive(Default)]
pub struct Form {
    pub handle: ScrollHandle,
    bar: (),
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
                    .track_scroll(&self.handle)
                    .overflow_y_scrollbar()
                    .child(content),
            )
            .child(self.smooth.region(Target::Form(self.handle.clone())))
            .child(vertical_bar(&self.bar, &self.handle))
    }
}
#[cfg(test)]
mod tests {
    use super::{safe_anchor_offset, step};
    use gpui::px;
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
    #[test]
    fn safe_anchor_offset_is_never_negative_and_leads_target_row() {
        let top = safe_anchor_offset(0, 500.);
        assert_eq!(top.item_ix, 0);
        assert_eq!(top.offset_in_item, px(0.));
        let mid = safe_anchor_offset(25, 480.);
        assert_eq!(mid.item_ix, 20);
        assert_eq!(mid.offset_in_item, px(0.));
        let near_top = safe_anchor_offset(2, 480.);
        assert_eq!(near_top.item_ix, 0);
        assert_eq!(near_top.offset_in_item, px(0.));
    }
}
