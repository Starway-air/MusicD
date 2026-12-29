//! Shared starter controls and MusicDesk surfaces.
#![allow(dead_code)]
use super::{
    TitleBarExt as _, app_icon_image,
    motion::{dot_marker, pulse_dot},
    template_tokens::*,
};
use gpui::{prelude::*, *};
use gpui_component::scroll::ScrollableElement;

/// A one-line label must retain intrinsic width during flex min-content probes.
pub fn single_line_div() -> Div {
    div().max_w_full().whitespace_nowrap().truncate()
}

/// Place inside a relative trigger to capture its window bounds during prepaint.
pub fn measure_bounds(slot: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>) -> impl IntoElement {
    div()
        .absolute()
        .inset_0()
        .child(gpui::canvas(move |bounds, _, _| slot.set(bounds), |_, _, _, _| {}).size_full())
}

/// The scroll handle belongs to this page, not the shared helper call site.
/// A non-shrinking body supplies its real height even inside sticky flex layouts.
pub fn scroll_area(id: impl Into<ElementId>, content: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .w_full()
        .overflow_hidden()
        .child(
            div()
                .size_full()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().w_full().min_w_0().flex_none().child(content))
                .overflow_y_scrollbar()
                .id(id),
        )
}

pub fn h_scroll_strip(id: impl Into<ElementId>, content: impl IntoElement) -> Div {
    div().w_full().min_w_0().overflow_hidden().child(
        div()
            .w_full()
            .flex()
            .flex_nowrap()
            .flex_shrink_0()
            .pb(px(6.))
            .child(content)
            .overflow_x_scrollbar()
            .id(id),
    )
}

fn estimate_text_width(text: &str, font_px: f32) -> f32 {
    text.lines()
        .map(|line| {
            line.chars()
                .map(|c| if c.is_ascii() { 0.56 } else { 1.04 })
                .sum::<f32>()
                * font_px
        })
        .fold(0., f32::max)
}

pub fn icon(name: &str, size: f32, color: impl Into<Hsla>) -> Svg {
    svg()
        .path(format!("icons/{name}.svg"))
        .size(px(size))
        .text_color(color.into())
        .flex_shrink_0()
}

pub fn tooltip_badge(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let text = text.into();
    move |_, cx| {
        let text = text.clone();
        cx.new(|_| TooltipView(text)).into()
    }
}

struct TooltipView(SharedString);

impl Render for TooltipView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let est = estimate_text_width(&self.0, 11.5);
        elevated_surface(div())
            .w(px((est + 22.).clamp(72., 320.)))
            .whitespace_normal()
            .line_height(px(17.))
            .px(px(8.))
            .py(px(4.))
            .rounded(px(6.))
            .text_color(ink())
            .text_size(px(11.5))
            .child(self.0.clone())
    }
}

/// Sidebar navigation shares its active color with the current theme.
pub fn nav_item(
    id: impl Into<ElementId>,
    glyph: &'static str,
    label: &'static str,
    active: bool,
) -> Stateful<Div> {
    let fg = if active { accent() } else { ink() };
    div()
        .id(id)
        .h(px(38.))
        .flex_none()
        .px(px(12.))
        .rounded(radius_control())
        .flex()
        .items_center()
        .gap(px(11.))
        .text_size(px(13.))
        .text_color(fg)
        .when(active, |d| {
            d.bg(selection_fill(0.15)).font_weight(FontWeight::SEMIBOLD)
        })
        .active(pressed)
        .hover(move |s| {
            s.bg(if active {
                accent().opacity(0.20)
            } else {
                surface_hover()
            })
        })
        .cursor_pointer()
        .child(icon(glyph, 17., if active { fg } else { secondary_ink() }))
        .child(label)
}

// Keep small labels and glyphs legible over tinted glass.
fn secondary_ink() -> Hsla {
    muted().blend(ink().opacity(0.22))
}

fn pressed(s: StyleRefinement) -> StyleRefinement {
    s.bg(accent().opacity(if is_dark() { 0.26 } else { 0.18 }))
}

// Opaque tints keep the foreground contrast independent of the backdrop.
fn accent_fill(strength: f32) -> Hsla {
    accent().blend(theme_color(0x000000, 0xffffff).opacity(strength))
}

fn selection_fill(strength: f32) -> Hsla {
    surface_elevated().blend(accent().opacity(strength))
}

fn selected_control(d: Stateful<Div>) -> Stateful<Div> {
    d.border_1()
        .border_color(accent().opacity(0.46))
        .bg(selection_fill(0.12))
        .text_color(ink())
        .hover(|s| s.bg(selection_fill(0.19)))
        .active(|s| s.bg(selection_fill(0.27)).border_color(accent()))
}

pub fn icon_button(
    id: impl Into<ElementId>,
    name: &'static str,
    tip: impl Into<SharedString> + 'static,
) -> Stateful<Div> {
    icon_button_active(id, name, tip, false)
}

pub fn icon_button_active(
    id: impl Into<ElementId>,
    name: &'static str,
    tip: impl Into<SharedString> + 'static,
    active: bool,
) -> Stateful<Div> {
    icon_button_frame(div().id(id), name, active).tooltip(tooltip_badge(tip))
}

pub(crate) fn icon_button_frame(
    button: Stateful<Div>,
    name: &'static str,
    active: bool,
) -> Stateful<Div> {
    let fg = if active { accent() } else { secondary_ink() };
    style_icon_button(button, active).child(icon(name, 15., fg))
}

fn style_icon_button(button: Stateful<Div>, selected: bool) -> Stateful<Div> {
    button
        .size(px(super::metrics::CONTROL_H_SM))
        .flex_shrink_0()
        .rounded(radius_control())
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .when(selected, selected_control)
        .when(!selected, |d| {
            d.hover(|s| s.bg(control_hover_bg())).active(pressed)
        })
}

/// 侧栏收起态顶栏按钮：常态显示应用图标，悬停切换为 `panel-left-open`。
pub fn app_icon_hover_button(
    id: impl Into<ElementId>,
    hover_icon: &'static str,
    tip: impl Into<SharedString> + 'static,
) -> Stateful<Div> {
    let group_name: SharedString = format!("app-icon-hover-{hover_icon}").into();
    style_icon_button(div().id(id), false)
        .group(group_name.clone())
        .relative()
        .tooltip(tooltip_badge(tip))
        .child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .group_hover(group_name.clone(), |s| s.opacity(0.))
                .child(img(app_icon_image()).size(px(18.)).rounded(px(4.))),
        )
        .child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .opacity(0.)
                .group_hover(group_name, |s| s.opacity(1.))
                .child(icon(hover_icon, 15., ink())),
        )
}

/// The hit area and glyph stay in place when a primary action becomes disabled.
pub fn primary_action(
    id: impl Into<ElementId>,
    glyph: &'static str,
    label: impl Into<SharedString>,
    enabled: bool,
    show_label: bool,
) -> Stateful<Div> {
    let label = label.into();
    let fg = if enabled {
        accent_fg()
    } else {
        text_tertiary()
    };
    let button = div()
        .id(id)
        .no_drag()
        .flex_none()
        .rounded(radius_control())
        .flex()
        .items_center()
        .justify_center()
        .text_color(fg)
        .when(enabled, |d| {
            d.bg(accent())
                .cursor_pointer()
                .hover(|s| s.bg(accent().opacity(0.88)))
        })
        .when(!enabled, |d| d.bg(surface_subtle()).cursor_default())
        .child(icon(glyph, 16., fg));
    if show_label {
        button
            .h(px(super::metrics::PRIMARY_H))
            .px(px(14.))
            .gap(px(7.))
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .whitespace_nowrap()
            .child(label)
    } else {
        button
            .size(px(super::metrics::CONTROL_H_SM))
            .tooltip(tooltip_badge(label))
    }
}

/// Text action matching the starter's control height, radius and semantic surface tokens.
pub fn text_button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    div()
        .id(id)
        .no_drag()
        .flex_none()
        .h(px(super::metrics::CONTROL_H))
        .px(px(12.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius_control())
        .cursor_pointer()
        .bg(control_bg())
        .border_1()
        .border_color(glass_border())
        .hover(|style| style.bg(control_hover_bg()))
        .text_size(px(13.))
        .line_height(px(18.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(ink())
        .child(label.into())
}

pub fn icon_text_button(
    id: impl Into<ElementId>,
    glyph: &'static str,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    let label = label.into();
    div()
        .id(id)
        .no_drag()
        .flex_none()
        .h(px(super::metrics::CONTROL_H))
        .px(px(10.))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .rounded(radius_control())
        .cursor_pointer()
        .bg(control_bg())
        .border_1()
        .border_color(glass_border())
        .hover(|style| style.bg(control_hover_bg()))
        .text_size(px(12.))
        .line_height(px(16.))
        .text_color(ink())
        .child(icon(glyph, 14., muted()))
        .child(label)
}

pub fn control_track() -> Div {
    div()
        .flex()
        .flex_row()
        .flex_nowrap()
        .flex_shrink_0()
        .items_center()
        .gap(px(2.))
        .p(px(2.))
        .rounded(px(10.))
        .bg(control_bg())
        .border_1()
        .border_color(glass_border())
}

pub fn track_segment(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(px(super::metrics::CONTROL_H - 6.))
        // Reserve the stroke on both states so selecting a segment cannot reflow the track.
        .px(px(9.))
        .border_1()
        .border_color(rgba(0))
        .rounded(radius_control())
        .cursor_pointer()
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(secondary_ink())
        .when(active, selected_control)
        .when(!active, |d| {
            d.hover(|s| s.bg(control_hover_bg()).text_color(ink()))
                .active(|s| pressed(s).text_color(ink()))
        })
        .child(single_line_div().child(label.into()))
}

/// Small inline controls share the same surface as full-size buttons.
pub fn inline_action(id: impl Into<ElementId>, active: bool) -> Stateful<Div> {
    div()
        .id(id)
        .no_drag()
        .min_h(px(24.))
        .max_w_full()
        .px(px(8.))
        .py(px(2.))
        .rounded(radius_control())
        .flex()
        .items_center()
        .gap(px(5.))
        .cursor_pointer()
        .border_1()
        .border_color(if active {
            accent_line()
        } else {
            glass_border()
        })
        .bg(if active { accent_soft() } else { control_bg() })
        .hover(|s| s.bg(control_hover_bg()).border_color(border_strong()))
        .text_size(px(11.5))
        .line_height(px(16.))
        .text_color(if active { accent() } else { ink() })
}

/// Cover dimensions sit over arbitrary artwork, independent of the window tint.
pub fn cover_dimensions(width: u32, height: u32) -> Div {
    single_line_div()
        .absolute()
        .px(px(5.))
        .py(px(2.))
        .rounded(px(5.))
        .text_size(px(11.))
        .line_height(px(14.))
        .bg(surface_elevated().opacity(0.91))
        .text_color(ink())
        .child(format!("{width} × {height}"))
}

pub fn status_pill(text: impl Into<SharedString>, tone: Tone, dot: bool) -> Div {
    pill_frame(tone)
        .when(dot, |d| d.child(dot_marker(6., tone.fg())))
        .child(single_line_div().child(text.into()))
}

/// A passive hint for a row that already owns the click target.
pub fn action_hint(glyph: &'static str, text: impl Into<SharedString>) -> Div {
    pill_frame(Tone::Accent)
        .child(icon(glyph, 13., accent()))
        .child(single_line_div().child(text.into()))
}

fn pill_frame(tone: Tone) -> Div {
    div()
        .max_w_full()
        .flex()
        .items_center()
        .gap(px(5.))
        .rounded_full()
        .px(px(8.))
        .py(px(3.))
        .bg(tone.bg())
        .border_1()
        .border_color(tone.border())
        .text_size(px(11.5))
        .text_color(tone.fg())
}

pub fn metric_tile(
    label: impl Into<SharedString>,
    value: impl Into<SharedString>,
    detail: Option<String>,
    tone: Tone,
) -> Div {
    card_surface()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(4.))
        .p(px(14.))
        .border_color(tone.border())
        .text_size(px(12.))
        .text_color(muted())
        .child(label.into())
        .child(
            single_line_div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(22.))
                .text_color(tone.fg())
                .child(value.into()),
        )
        .when_some(detail, |d, text| d.child(text))
}

pub fn empty_state(
    icon_name: &'static str,
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    action: Option<AnyElement>,
) -> Div {
    div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .w_full()
        .p(px(24.))
        .gap(px(10.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .size(px(44.))
                .rounded_full()
                .bg(Tone::Accent.bg())
                .child(icon(icon_name, 22., accent())),
        )
        .child(
            div()
                .text_size(px(15.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(ink())
                .child(title.into()),
        )
        .child(
            div()
                .text_center()
                .max_w(px(360.))
                .text_size(px(12.5))
                .line_height(px(19.))
                .text_color(muted())
                .child(detail.into()),
        )
        .children(action)
}

pub fn error_diagnostic_card(
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    actions: Vec<AnyElement>,
) -> Div {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(8.))
        .p(px(14.))
        .rounded(px(12.))
        .bg(Tone::Danger.bg())
        .border_1()
        .border_color(Tone::Danger.border())
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(7.))
                .text_color(danger())
                .font_weight(FontWeight::MEDIUM)
                .child(icon("octagon", 16., danger()))
                .child(title.into()),
        )
        .child(
            div()
                .text_size(px(12.5))
                .line_height(px(19.))
                .text_color(ink())
                .child(detail.into()),
        )
        .when(!actions.is_empty(), |d| {
            d.child(div().flex().flex_wrap().gap(px(6.)).children(actions))
        })
}

pub fn icon_button_danger(
    id: impl Into<ElementId>,
    name: &'static str,
    tip: impl Into<SharedString> + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .size(px(super::metrics::CONTROL_H_SM))
        .flex_shrink_0()
        .rounded(radius_control())
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(|s| s.bg(danger().opacity(0.15)))
        .active(|s| s.bg(danger().opacity(0.25)))
        .tooltip(tooltip_badge(tip))
        .child(icon(name, 15., danger()))
}

pub fn danger_button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    icon_button_danger(id, "octagon", label.into()).bg(Tone::Danger.bg())
}

pub fn toggle(id: impl Into<ElementId>, checked: bool) -> Stateful<Div> {
    div()
        .id(id)
        .w(px(36.))
        .h(px(20.))
        .flex_shrink_0()
        .border_1()
        .border_color(border_strong())
        .p(px(1.))
        .rounded(px(999.))
        .bg(if checked {
            accent()
        } else {
            ink().opacity(0.25)
        })
        .hover(move |s| {
            s.bg(if checked {
                accent_fill(0.08)
            } else {
                ink().opacity(0.35)
            })
        })
        .active(move |s| {
            s.bg(if checked {
                accent_fill(0.20)
            } else {
                ink().opacity(0.46)
            })
        })
        .flex()
        .items_center()
        .when(checked, |d| d.justify_end())
        .cursor_pointer()
        .child(
            div()
                .size(px(16.))
                .rounded(px(999.))
                .border_1()
                .border_color(border_strong())
                .bg(if checked {
                    on_accent()
                } else {
                    theme_color(0xffffff, 0xd4dae5)
                })
                .shadow(vec![BoxShadow {
                    inset: false,
                    color: rgba(0x10204040).into(),
                    offset: point(px(0.), px(1.)),
                    blur_radius: px(3.),
                    spread_radius: px(0.),
                }]),
        )
}

#[track_caller]
pub fn group(title: Option<&str>, rows: Vec<AnyElement>) -> Div {
    let caller = std::panic::Location::caller();
    let scope: SharedString = format!(
        "settings-group-{}-{}-{}-{}",
        caller.file(),
        caller.line(),
        caller.column(),
        title.unwrap_or("")
    )
    .into();
    let mut card = card_surface()
        .min_w_0()
        .flex_shrink_0()
        .w_full()
        .overflow_hidden()
        .flex()
        .flex_col();

    for (idx, row_el) in rows.into_iter().enumerate() {
        // Scope dynamic rows by group and index so identical labels do not share tooltip state.
        card = card.child(
            div()
                .id((scope.clone(), idx))
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .child(row_el),
        );
    }

    div()
        .min_w_0()
        .flex_shrink_0()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.))
        .when_some(title, |d, t| {
            d.child(
                div()
                    .px(px(4.))
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(muted())
                    .child(t.to_string()),
            )
        })
        .child(card)
}

#[track_caller]
pub fn row(
    title: impl Into<SharedString>,
    detail: Option<String>,
    control: impl IntoElement,
) -> Div {
    responsive_row(true, title, detail, control)
}

pub fn setting_info(
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
) -> Stateful<Div> {
    let title = title.into();
    div()
        .id(SharedString::from(format!("setting-info-trigger-{title}")))
        .relative()
        .when(cfg!(debug_assertions), |d| {
            d.children(super::layout_probe(format!("settings-info:{title}")))
        })
        .flex_none()
        .size(px(22.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(5.))
        .cursor_default()
        .hover(|s| s.bg(control_hover_bg()))
        .child(icon("info", 13., muted()))
        .tooltip(rich_tooltip(title, detail.into(), None))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
}

/// Pass true for a content width below 640 logical pixels.
pub fn responsive_row(
    compact: bool,
    title: impl Into<SharedString>,
    detail: Option<String>,
    control: impl IntoElement,
) -> Div {
    let title = title.into();
    let detail = detail.filter(|s| !s.trim().is_empty() && s.trim() != title.as_ref());
    let row = div()
        .id((ElementId::from(title.clone()), "setting-help"))
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .px(px(14.))
        .py(px(10.))
        .flex()
        .items_center()
        .justify_between()
        .when(compact, |d| d.flex_wrap().gap(px(8.)))
        .when(!compact, |d| d.gap(px(16.)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .when(compact, |d| d.min_w(px(124.)))
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            div()
                                .relative()
                                .when(cfg!(debug_assertions), |d| {
                                    d.children(super::layout_probe(format!(
                                        "settings-title:{title}"
                                    )))
                                })
                                .text_size(px(13.))
                                .line_height(px(18.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(ink())
                                .child(title.clone()),
                        )
                        .when_some(detail, |d, body| d.child(setting_info(title.clone(), body))),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .justify_end()
                .flex_shrink_0()
                .when(compact, |d| d.ml_auto().max_w_full())
                .relative()
                .when(cfg!(debug_assertions), |d| {
                    d.children(super::layout_probe(format!("settings-control:{title}")))
                })
                .child(control),
        );
    div().w_full().min_w_0().flex_none().child(row)
}

pub struct TabItem {
    pub id: &'static str,
    pub label: SharedString,
    pub icon: Option<&'static str>,
    pub badge: Option<SharedString>,
}

/// Pass the last selected id as previous, or None on first render.
pub fn underline_tabs(
    id: impl Into<ElementId>,
    items: &[TabItem],
    active: &str,
    previous: Option<&str>,
    on_select: impl Fn(&'static str, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    tabs(id.into(), items, active, previous, false, on_select)
}
pub fn pill_tabs(
    id: impl Into<ElementId>,
    items: &[TabItem],
    active: &str,
    previous: Option<&str>,
    on_select: impl Fn(&'static str, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    tabs(id.into(), items, active, previous, true, on_select)
}
fn tabs(
    id: ElementId,
    items: &[TabItem],
    active: &str,
    previous: Option<&str>,
    pill: bool,
    on_select: impl Fn(&'static str, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let select = std::rc::Rc::new(on_select);
    let mut bar = div()
        .id(id)
        .relative()
        .flex()
        .w_full()
        .h(px(super::metrics::CONTROL_H))
        .items_center()
        .when(pill, |d| d.rounded(px(9.)).bg(control_bg()));
    if let Some(index) = items.iter().position(|item| item.id == active) {
        let from = items
            .iter()
            .position(|item| Some(item.id) == previous)
            .unwrap_or(index) as f32;
        let to = index as f32;
        let width = 1. / items.len() as f32;
        let marker = div()
            .absolute()
            .w(relative(width))
            .left(relative(to * width))
            .when(pill, |d| {
                d.top(px(2.))
                    .h(px(super::metrics::CONTROL_H - 4.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(accent().opacity(0.46))
                    .bg(selection_fill(0.12))
            })
            .when(!pill, |d| {
                d.bottom_0().h(px(2.)).rounded_full().bg(accent())
            });
        bar = if animations_enabled() && from != to {
            bar.child(marker.with_animation(
                ("tab-marker", index),
                Animation::new(std::time::Duration::from_millis(scale_duration(240))),
                move |d, t| {
                    d.left(relative(
                        (from + (to - from) * super::motion::spring_snappy(t)) * width,
                    ))
                },
            ))
        } else {
            bar.child(marker)
        };
    }
    for tab in items {
        let key = tab.id;
        let selected = key == active;
        let fg = if selected { ink() } else { secondary_ink() };
        let select = select.clone();
        bar = bar.child(
            div()
                .id(key)
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .cursor_pointer()
                .rounded(px(8.))
                .when(selected, |d| d.font_weight(FontWeight::SEMIBOLD))
                .when(!selected, |d| d.hover(|s| s.bg(control_hover_bg())))
                .active(pressed)
                .text_size(px(13.))
                .text_color(fg)
                .when_some(tab.icon, |d, name| d.child(icon(name, 14., fg)))
                .child(single_line_div().child(tab.label.clone()))
                .when_some(tab.badge.clone(), |d, text| {
                    d.child(status_pill(text, Tone::Accent, false))
                })
                .on_click(move |_, w, cx| select(key, w, cx)),
        );
    }
    bar
}

pub fn kbd(keys: &[&str]) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(3.))
        .children(keys.iter().map(|key| {
            div()
                .px(px(5.))
                .py(px(1.))
                .rounded(px(5.))
                .bg(control_hover_bg())
                .border_1()
                .border_b_2()
                .border_color(border_strong())
                .text_size(px(11.))
                .text_color(muted())
                .child(key.to_string())
        }))
}

fn wheel_step(event: &ScrollEvent, cx: &mut App) -> Option<i32> {
    let y = event.delta.pixel_delta(px(20.)).y;
    if y == px(0.) {
        return None;
    }
    cx.stop_propagation();
    Some(if y > px(0.) { 1 } else { -1 })
}

type ChangeNumber = std::rc::Rc<dyn Fn(i32, &mut Window, &mut App)>;

fn parsed_number(text: &str, value: i32, range: &std::ops::RangeInclusive<i32>) -> i32 {
    text.trim()
        .parse::<i64>()
        .map(|v| v.clamp(*range.start() as i64, *range.end() as i64) as i32)
        .unwrap_or(value)
}

struct NumberBinding {
    field: Entity<gpui_component::input::InputState>,
    value: i32,
    range: std::ops::RangeInclusive<i32>,
    change: ChangeNumber,
    _listener: Subscription,
}

impl NumberBinding {
    fn apply(binding: &Entity<Self>, delta: i32, window: &mut Window, cx: &mut App) {
        let state = binding.read(cx);
        let text = state.field.read(cx).value();
        let value = parsed_number(&text, state.value, &state.range)
            .saturating_add(delta)
            .clamp(*state.range.start(), *state.range.end());
        let changed = value != state.value;
        let field = state.field.clone();
        let change = state.change.clone();
        if text.as_ref() != value.to_string() {
            field.update(cx, |s, cx| s.set_value(value.to_string(), window, cx));
        }
        if changed {
            binding.update(cx, |s, _| s.value = value);
            change(value, window, cx);
        }
    }
}

#[derive(IntoElement)]
struct NumberField {
    buttons: bool,
    id: ElementId,
    value: i32,
    range: std::ops::RangeInclusive<i32>,
    change: ChangeNumber,
}

impl RenderOnce for NumberField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        use gpui_component::{
            Sizable,
            input::{Input, InputEvent, InputState},
        };
        let Self {
            buttons,
            id,
            value,
            range,
            change,
        } = self;
        let binding =
            window.use_keyed_state(id.clone(), cx, |window, cx: &mut Context<NumberBinding>| {
                let field =
                    cx.new(|cx| InputState::new(window, cx).default_value(value.to_string()));
                let owner = cx.entity().downgrade();
                let listener =
                    window.subscribe(&field, cx, move |_, event: &InputEvent, window, cx| {
                        if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur)
                            && let Some(binding) = owner.upgrade()
                        {
                            NumberBinding::apply(&binding, 0, window, cx);
                        }
                    });
                NumberBinding {
                    field,
                    value,
                    range: range.clone(),
                    change: change.clone(),
                    _listener: listener,
                }
            });
        let field = binding.update(cx, |b, cx| {
            if b.value != value {
                b.field
                    .update(cx, |s, cx| s.set_value(value.to_string(), window, cx));
            }
            b.value = value;
            b.range = range.clone();
            b.change = change;
            b.field.clone()
        });
        let minus = binding.clone();
        let plus = binding.clone();
        let hint = if *range.start() == -1 {
            format!("−1 表示自动，可输入 −1 到 {}", range.end())
        } else {
            format!("{} 到 {}，回车或移开焦点确认", range.start(), range.end())
        };
        let editor = div()
            .id("number-editor")
            .w(px(if *range.end() >= 10000 { 68. } else { 54. }))
            .flex_shrink_0()
            .tooltip(tooltip_badge(hint))
            .child(Input::new(&field).small().bg(control_bg()).shadow_none());
        let frame = if buttons {
            control_track()
        } else {
            div().flex().items_center()
        };
        frame
            .id(id)
            .flex_shrink_0()
            .on_scroll(move |event, w, cx| {
                if let Some(delta) = wheel_step(event, cx) {
                    NumberBinding::apply(&binding, delta, w, cx);
                }
            })
            .when(buttons, |d| {
                d.child(
                    icon_button("minus", "minus", "减少")
                        .on_click(move |_, w, cx| NumberBinding::apply(&minus, -1, w, cx)),
                )
            })
            .child(editor)
            .when(buttons, |d| {
                d.child(
                    icon_button("plus", "plus", "增加")
                        .on_click(move |_, w, cx| NumberBinding::apply(&plus, 1, w, cx)),
                )
            })
    }
}

pub fn stepper(
    id: impl Into<ElementId>,
    value: i32,
    range: std::ops::RangeInclusive<i32>,
    on_change: impl Fn(i32, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    NumberField {
        buttons: true,
        id: id.into(),
        value,
        range,
        change: std::rc::Rc::new(on_change),
    }
}

#[cfg(test)]
mod number_tests {
    #[test]
    fn typed_values_clamp_and_invalid_input_reverts() {
        let parse = |s| super::parsed_number(s, 42, &(-1..=200));
        assert_eq!(parse(" -1 "), -1);
        assert_eq!(parse("-19"), -1);
        assert_eq!(parse("9999999999"), 200);
        assert_eq!(parse(""), 42);
        assert_eq!(parse("1.2"), 42);
        assert_eq!(parse(" 0 "), 0);
    }
}

/// Keep the preview out of the source list's layout and hit testing.
pub struct DragPreview {
    icon: &'static str,
    title: SharedString,
    detail: SharedString,
}

pub fn drag_preview_card(
    icon: &'static str,
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    cx: &mut App,
) -> Entity<DragPreview> {
    cx.new(|_| DragPreview {
        icon,
        title: title.into(),
        detail: detail.into(),
    })
}

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        super::fade_panel(
            "drag-preview",
            0,
            elevated_surface(div())
                .w(px(218.))
                .p(px(10.))
                .flex()
                .items_center()
                .gap(px(9.))
                .border_1()
                .border_color(accent().opacity(0.7))
                .rounded(px(12.))
                .shadow_md()
                .child(icon(self.icon, 18., accent()))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(3.))
                        .child(
                            single_line_div()
                                .w_full()
                                .text_size(px(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(ink())
                                .child(self.title.clone()),
                        )
                        .child(
                            single_line_div()
                                .w_full()
                                .text_size(px(11.))
                                .text_color(muted())
                                .child(self.detail.clone()),
                        ),
                ),
        )
    }
}

/// Reordering removes the source first, so downward moves land after the target.
pub fn insertion_line(style: StyleRefinement, from: usize, to: usize) -> StyleRefinement {
    if from == to {
        return style.opacity(0.55);
    }
    let style = style.bg(accent().opacity(0.12)).border_color(accent());
    if from < to {
        style.border_b_2()
    } else {
        style.border_t_2()
    }
}

pub fn drag_grip(id: impl Into<ElementId>) -> Stateful<Div> {
    div()
        .id(id)
        .cursor_grab()
        .flex_shrink_0()
        .p(px(4.))
        .rounded(radius_control())
        .hover(|s| s.bg(control_hover_bg()))
        .active(pressed)
        .tooltip(tooltip_badge("拖动排序"))
        .child(icon("grip-vertical", 16., muted()))
}

/// Only the body scrolls. The header keeps its intrinsic height even on narrow windows.
pub fn sticky_page(header: impl IntoElement, body: impl IntoElement) -> Div {
    div()
        .size_full()
        .flex()
        .flex_col()
        .min_w_0()
        .min_h_0()
        .overflow_hidden()
        .child(div().w_full().flex_shrink_0().min_w_0().child(header))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .overflow_hidden()
                .child(body),
        )
}

/// In-app download progress. The label remains legible above the animated fill.
pub fn update_capsule(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    progress: Option<f32>,
    ready: bool,
) -> Stateful<Div> {
    let color = if ready { positive() } else { accent() };
    div()
        .id(id)
        .relative()
        .overflow_hidden()
        .rounded_full()
        .flex_shrink_0()
        .h(px(28.))
        .px(px(12.))
        .flex()
        .items_center()
        .justify_center()
        .bg(color.opacity(0.10))
        .border_1()
        .border_color(color.opacity(0.22))
        .when(progress.is_none() || ready, |d| {
            d.cursor_pointer().hover(move |s| s.bg(color.opacity(0.18)))
        })
        .when_some(progress, |d, f| {
            d.child(
                div()
                    .absolute()
                    .inset_0()
                    .child(super::wave_fill(f, color.opacity(0.18))),
            )
        })
        .child(
            div()
                .relative()
                .whitespace_nowrap()
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(ink())
                .child(label.into()),
        )
}

pub fn accordion_row(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    expanded: bool,
    body: impl IntoElement,
    on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_col()
        .child(
            div()
                .id("header")
                .flex()
                .items_center()
                .justify_between()
                .p(px(10.))
                .cursor_pointer()
                .rounded(px(8.))
                .hover(|d| d.bg(control_hover_bg()))
                .child(title.into())
                .child(icon(
                    if expanded {
                        "chevron-down"
                    } else {
                        "chevron-right"
                    },
                    14.,
                    muted(),
                ))
                .on_click(on_toggle),
        )
        .when(expanded, |d| {
            d.child(super::dialog_entrance("body", div().p(px(10.)).child(body)))
        })
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HeaderIndicatorKind {
    Running,
    Stopped,
    Warning,
    Idle,
}
pub fn status_indicator_button(
    id: impl Into<ElementId>,
    kind: HeaderIndicatorKind,
    label: impl Into<SharedString>,
    hover_tip: impl Into<SharedString>,
) -> Stateful<Div> {
    use HeaderIndicatorKind::*;
    let color = match kind {
        Running => positive(),
        Stopped => danger(),
        Warning => warning(),
        Idle => muted(),
    };
    let running = kind == Running;
    let id = id.into();
    let group: SharedString = format!("indicator-{id:?}").into();
    div()
        .id(id)
        .group(group.clone())
        .flex()
        .items_center()
        .gap(px(8.))
        .rounded_full()
        .px(px(11.))
        .h(px(28.))
        .cursor_pointer()
        .bg(color.opacity(0.09))
        .text_color(color)
        .text_size(px(12.))
        .hover(move |d| {
            if running {
                d.bg(Tone::Danger.bg()).text_color(danger())
            } else {
                d.bg(control_hover_bg())
            }
        })
        .tooltip(tooltip_badge(Into::<SharedString>::into(hover_tip)))
        .child(if running {
            div()
                .relative()
                .size(px(7.))
                .child(
                    div()
                        .group_hover(group.clone(), |s| s.opacity(0.))
                        .child(pulse_dot("pulse", 7., color)),
                )
                .child(
                    dot_marker(7., danger())
                        .absolute()
                        .inset_0()
                        .opacity(0.)
                        .group_hover(group, |s| s.opacity(1.)),
                )
        } else {
            dot_marker(7., color)
        })
        .child(label.into())
}

pub fn callout(
    tone: Tone,
    icon_name: &str,
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    actions: Vec<AnyElement>,
) -> Div {
    div()
        .flex()
        .gap(px(10.))
        .p(px(12.))
        .rounded(px(10.))
        .bg(tone.bg())
        .border_1()
        .border_color(tone.border())
        .child(icon(icon_name, 16., tone.fg()))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(4.))
                .text_size(px(13.))
                .text_color(tone.fg())
                .child(title.into())
                .child(
                    div()
                        .text_color(muted())
                        .text_size(px(12.))
                        .child(detail.into()),
                )
                .when(!actions.is_empty(), |d| {
                    d.child(div().flex().flex_wrap().gap(px(6.)).children(actions))
                }),
        )
}

pub struct StatusDot {
    pub color: Hsla,
    pub label: Option<&'static str>,
    pub hollow: bool,
    pub pulse: bool,
}
pub fn badge_dots(id_prefix: impl Into<ElementId>, dots: &[StatusDot]) -> Div {
    let id = id_prefix.into();
    div()
        .flex()
        .gap(px(9.))
        .items_center()
        .children(dots.iter().enumerate().map(|(i, dot)| {
            let marker = if dot.hollow {
                div()
                    .size(px(7.))
                    .rounded_full()
                    .border_1()
                    .border_color(dot.color)
                    .into_any_element()
            } else if dot.pulse {
                pulse_dot(
                    ElementId::NamedChild(std::sync::Arc::new(id.clone()), i.to_string().into()),
                    7.,
                    dot.color,
                )
            } else {
                dot_marker(7., dot.color).into_any_element()
            };
            div()
                .flex()
                .items_center()
                .gap(px(5.))
                .text_size(px(11.))
                .text_color(muted())
                .child(marker)
                .when_some(dot.label, |d, l| d.child(l))
        }))
}

pub fn slider_track(id: impl Into<ElementId>, fraction: f32, width: f32) -> Stateful<Div> {
    let width = finite_length(width);
    let x = width * unit_ratio(fraction);
    div()
        .id(id)
        .relative()
        .w(px(width))
        .h(px(24.))
        .cursor_pointer()
        .child(
            div()
                .absolute()
                .top(px(10.))
                .h(px(4.))
                .w_full()
                .rounded_full()
                .bg(border_strong())
                .child(div().h_full().w(px(x)).rounded_full().bg(accent())),
        )
        .child(
            glass_surface(div())
                .absolute()
                .left(px(x - 7.))
                .top(px(5.))
                .size(px(14.))
                .rounded_full()
                .bg(elevated_glass_bg())
                .border_2()
                .border_color(accent())
                .hover(|d| d.bg(accent())),
        )
}
pub fn slider_value_from_x(local_x: f32, width: f32, min: u8, max: u8) -> u8 {
    if width <= 0. || !width.is_finite() || local_x.is_nan() || max <= min {
        return min;
    }
    min + ((local_x / width).clamp(0., 1.) * f32::from(max - min)).round() as u8
}
/// Dots, Pill, BorderGlow. Corner order: TL, TR, BL, BR.
pub fn corner_indicator_preview(
    style_idx: usize,
    corner_idx: usize,
    show_pin: bool,
    show_effects: bool,
    show_bridge: bool,
    show_ai: bool,
) -> Div {
    corner_indicator_preview_ex(
        style_idx,
        corner_idx,
        50,
        show_pin,
        show_effects,
        show_bridge,
        show_ai,
        [
            [0xe5, 0xa4, 0x2a],
            [0xb0, 0x60, 0xde],
            [0x15, 0xbd, 0x85],
            [0x68, 0x75, 0xf5],
        ],
        None,
        IndicatorPreviewGeometry {
            offset: [6, 6],
            inset: 0,
            opacity: 1.,
        },
    )
}

pub struct IndicatorPreviewGeometry {
    pub offset: [i16; 2],
    pub inset: i16,
    pub opacity: f32,
}

/// Size follows IndicatorOptions (10..=100). Colors follow the visibility flags.
#[allow(clippy::too_many_arguments)]
pub fn corner_indicator_preview_ex(
    style_idx: usize,
    corner_idx: usize,
    size_value: u8,
    show_pin: bool,
    show_effects: bool,
    show_bridge: bool,
    show_ai: bool,
    colors: [[u8; 3]; 4],
    pin: Option<(char, [u8; 3])>,
    geometry: IndicatorPreviewGeometry,
) -> Div {
    let [dx, dy] = geometry
        .offset
        .map(|v| px(f32::from(v.clamp(-16, 32)) * 0.65));
    let inset = px(f32::from(geometry.inset.clamp(-8, 24)) * 0.65);
    let alpha = geometry.opacity.clamp(0., 1.);
    let fraction = f32::from(size_value.clamp(10, 100) - 10) / 90.;
    let diameter = 7. + 12. * fraction;
    let scale = 0.78 + 0.57 * fraction;
    let visible = [
        (show_pin, "P1"),
        (show_effects, "特效"),
        (show_bridge, "目标"),
        (show_ai, "AI"),
    ]
    .into_iter()
    .zip(colors)
    .filter(|((show, _), _)| *show)
    .map(|((_, label), rgb)| (label, Hsla::from(swatch_rgb(rgb))));
    let edge = visible.clone().next().map(|(_, color)| color);
    let glow = style_idx == 2;
    let marker = |label: &str, color: Hsla, d: f32| {
        if label == "P1"
            && let Some((ch, ink)) = pin
        {
            return dot_marker(d.max(18. * scale), color)
                .flex()
                .items_center()
                .justify_center()
                .font_weight(FontWeight::BOLD)
                .text_color(swatch_rgb(ink))
                .text_size(px(11. * scale))
                .line_height(px(14. * scale))
                .child(ch.to_string());
        }
        dot_marker(d, color)
    };
    let mut badge = div()
        .absolute()
        .opacity(alpha)
        .flex()
        .items_center()
        .gap(px(4. * scale))
        .when(corner_idx & 1 == 0, |d| d.left(dx))
        .when(corner_idx & 1 != 0, |d| d.right(dx))
        .when(corner_idx < 2, |d| d.top(dy))
        .when(corner_idx >= 2, |d| d.bottom(dy));
    if style_idx == 1 {
        badge = badge
            .rounded_full()
            .bg(elevated_glass_bg())
            .border_1()
            .border_color(glass_border())
            .px(px(7. * scale))
            .py(px(3. * scale))
            .text_size(px(11. * scale))
            .text_color(ink())
            .font_weight(FontWeight::SEMIBOLD)
            .whitespace_nowrap();
        for (i, (label, color)) in visible.enumerate() {
            if i > 0 {
                badge = badge.child("·");
            }
            badge = badge.child(marker(label, color, 7. * scale)).child(label);
        }
    } else if !glow {
        badge = badge.children(visible.map(|(label, color)| marker(label, color, diameter)));
    }
    div()
        .w_full()
        .h(px(112.))
        .p(px(12.))
        .rounded(px(12.))
        .bg(control_bg())
        .border_1()
        .border_color(glass_border())
        .child(
            div()
                .relative()
                .size_full()
                .rounded(px(8.))
                .bg(card_bg())
                .border_1()
                .border_color(glass_border())
                .when_some(edge.filter(|_| glow), |d, edge| {
                    d.child(
                        div()
                            .absolute()
                            .top(inset)
                            .bottom(inset)
                            .left(inset)
                            .right(inset)
                            .rounded(px(7.))
                            .border(px(1.5 + 6.5 * fraction))
                            .border_color(edge.opacity(alpha)),
                    )
                })
                .child(div().h(px(22.)).bg(control_bg()).rounded_t(px(8.)))
                .children([0.65, 0.4].into_iter().map(|w| {
                    div()
                        .mt(px(10.))
                        .ml(px(14.))
                        .h(px(5.))
                        .w(relative(w))
                        .rounded_full()
                        .bg(border_strong())
                }))
                .when(!glow && edge.is_some(), |d| d.child(badge)),
        )
}

pub fn on_accent() -> Hsla {
    accent_fg()
}

// GPUI paints shadows through translucent interiors. Reserve them for dense overlays.
pub fn glass_surface(d: Div) -> Div {
    d.rounded(radius_card())
        .bg(card_bg())
        .border_1()
        .border_color(glass_border())
}

pub fn elevated_surface(d: Div) -> Div {
    d.rounded(radius_card())
        .bg(elevated_glass_bg())
        .border_1()
        .border_color(border_strong())
        .shadow(vec![BoxShadow {
            inset: false,
            color: Hsla::from(rgb(0x060a14)).opacity(if is_dark() { 0.22 } else { 0.10 }),
            offset: point(px(0.), px(4.)),
            blur_radius: px(14.),
            spread_radius: px(0.),
        }])
}

pub fn card_surface() -> Div {
    glass_surface(div())
}

pub fn selectable_card(id: impl Into<ElementId>, selected: bool) -> Stateful<Div> {
    card_surface()
        .id(id)
        .cursor_pointer()
        .when(selected, |d| {
            d.border_color(accent()).bg(selection_fill(0.12))
        })
        .hover(move |s| {
            s.border_color(accent()).bg(if selected {
                selection_fill(0.19)
            } else {
                control_hover_bg()
            })
        })
}

pub fn context_menu(id: impl Into<ElementId>, width: f32) -> Stateful<Div> {
    elevated_surface(div())
        .id(id)
        .relative()
        .w(px(width))
        .py(px(6.))
        .occlude()
        .flex()
        .flex_col()
}

pub fn menu_item(
    id: impl Into<ElementId>,
    glyph: &'static str,
    title: impl Into<SharedString>,
    enabled: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(super::metrics::CONTROL_H))
        .mx(px(5.))
        .px(px(8.))
        .flex_none()
        .flex()
        .items_center()
        .gap(px(8.))
        .rounded(radius_control())
        .text_size(px(13.))
        .text_color(ink())
        .when(enabled, |d| {
            d.cursor_pointer().hover(|s| s.bg(control_hover_bg()))
        })
        .when(!enabled, |d| d.opacity(0.5).cursor_default())
        .child(icon(glyph, 16., muted()))
        .child(div().min_w_0().truncate().child(title.into()))
}

/// The swatches and sample window share the same palette as the live UI.
pub fn theme_card(
    id: impl Into<ElementId>,
    name: &'static str,
    palette: &super::themes::ThemePalette,
    selected: bool,
) -> Stateful<Div> {
    let sample = div()
        .flex_none()
        .w(px(82.))
        .h(px(56.))
        .flex()
        .rounded(px(7.))
        .border_1()
        .border_color(rgba(palette.border_strong_rgba))
        .overflow_hidden()
        .bg(rgb(palette.canvas))
        .child(
            div()
                .w(px(21.))
                .h_full()
                .bg(rgb(palette.sidebar_tint))
                .p(px(4.))
                .pt(px(10.))
                .child(div().h(px(5.)).rounded_full().bg(rgb(palette.accent))),
        )
        .child(
            div()
                .flex_1()
                .p(px(7.))
                .flex()
                .flex_col()
                .gap(px(5.))
                .child(
                    div()
                        .w(px(30.))
                        .h(px(4.))
                        .rounded_full()
                        .bg(rgb(palette.ink)),
                )
                .children([palette.accent, palette.positive].map(|color| {
                    div()
                        .h(px(12.))
                        .flex()
                        .items_center()
                        .px(px(3.))
                        .gap(px(4.))
                        .rounded(px(3.))
                        .bg(rgb(palette.surface))
                        .child(div().size(px(5.)).rounded_full().bg(rgb(color)))
                        .child(
                            div()
                                .flex_1()
                                .h(px(3.))
                                .rounded_full()
                                .bg(rgba(palette.border_strong_rgba)),
                        )
                })),
        );
    selectable_card(id, selected)
        .flex_1()
        .min_w(px(256.))
        .p(px(12.))
        .flex()
        .items_center()
        .gap(px(12.))
        .child(sample)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .whitespace_nowrap()
                        .child(name),
                )
                .child(
                    div().flex().gap(px(5.)).children(
                        [
                            palette.accent,
                            palette.positive,
                            palette.warning,
                            palette.danger,
                            palette.ai_accent,
                        ]
                        .map(|color| div().size(px(10.)).rounded_full().bg(rgb(color))),
                    ),
                ),
        )
        .when(selected, |d| d.child(icon("check", 16., accent())))
}

pub fn divider() -> Div {
    div().flex_shrink_0().w_full().h(px(1.)).bg(line())
}
pub fn keycap_badge(text: impl Into<SharedString>) -> Div {
    div()
        .flex_shrink_0()
        .rounded(px(5.))
        .px(px(6.))
        .py(px(1.))
        .bg(control_bg())
        .border_1()
        .border_b_2()
        .border_color(border_strong())
        .text_size(px(11.))
        .text_color(ink())
        .child(text.into())
}
pub fn badge_count(n: usize) -> Div {
    div()
        .flex_shrink_0()
        .min_w(px(17.))
        .h(px(17.))
        .px(px(4.))
        .rounded_full()
        .flex()
        .justify_center()
        .items_center()
        .bg(accent())
        .text_color(on_accent())
        .text_size(px(10.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(if n > 99 {
            "99+".to_string()
        } else {
            n.to_string()
        })
}

#[derive(Clone)]
struct RichTip {
    title: SharedString,
    detail: SharedString,
    shortcut: Option<&'static str>,
}
impl Render for RichTip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let keys = self
            .shortcut
            .map_or(0., |k| estimate_text_width(k, 11.) + 26.);
        let fitted = 28.
            + (estimate_text_width(&self.title, 13.) + keys)
                .max(estimate_text_width(&self.detail, 12.));
        elevated_surface(div())
            .w(px(fitted.clamp(196., 348.)))
            .whitespace_normal()
            .p(px(11.))
            .flex()
            .flex_col()
            .gap(px(5.))
            .child(
                div()
                    .w_full()
                    .whitespace_normal()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .text_size(px(13.))
                    .text_color(ink())
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .whitespace_normal()
                            .line_height(px(18.))
                            .child(self.title.clone()),
                    )
                    .when_some(self.shortcut, |d, k| {
                        d.child(keycap_badge(k).max_w(px(140.)).whitespace_normal())
                    }),
            )
            .child(
                div()
                    .w_full()
                    .whitespace_normal()
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(muted())
                    .child(self.detail.clone()),
            )
    }
}
pub fn rich_tooltip(
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    shortcut: Option<&'static str>,
) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let tip = RichTip {
        title: title.into(),
        detail: detail.into(),
        shortcut,
    };
    move |_, cx| cx.new(|_| tip.clone()).into()
}
pub fn icon_button_rich(
    id: impl Into<ElementId>,
    icon_name: &'static str,
    title: impl Into<SharedString> + 'static,
    detail: impl Into<SharedString> + 'static,
    shortcut: Option<&'static str>,
    active: bool,
) -> Stateful<Div> {
    icon_button_frame(div().id(id), icon_name, active)
        .tooltip(rich_tooltip(title, detail, shortcut))
}

/// Attach the opening handler with on_mouse_down to match popover_panel dismissal.
fn trigger(base: Div, id: impl Into<ElementId>, open: bool) -> Stateful<Div> {
    glass_surface(base)
        .id(id)
        .flex_shrink_0()
        .bg(control_bg())
        .h(px(super::metrics::CONTROL_H))
        .px(px(10.))
        .flex()
        .items_center()
        .gap(px(8.))
        .text_size(px(12.))
        .text_color(ink())
        .cursor_pointer()
        .when(open, |d| d.border_color(accent()).bg(selection_fill(0.12)))
        .when(!open, |d| {
            d.hover(|s| s.border_color(accent()).bg(control_hover_bg()))
        })
        .active(|s| s.border_color(accent()).bg(selection_fill(0.24)))
}
pub fn select_trigger(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    open: bool,
) -> Stateful<Div> {
    select_trigger_with_icon(div(), id, label, None, open)
}

pub fn select_trigger_with_icon(
    base: Div,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    leading_icon: Option<&'static str>,
    open: bool,
) -> Stateful<Div> {
    let label: SharedString = label.into();
    trigger(base, id, open)
        .max_w(px(280.))
        .justify_between()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(6.))
                .children(leading_icon.map(|glyph| icon(glyph, 14., muted())))
                .child(single_line_div().child(label)),
        )
        .child(icon(
            if open { "chevron-up" } else { "chevron-down" },
            14.,
            if open { accent() } else { muted() },
        ))
}

fn finite_length(n: f32) -> f32 {
    if n.is_finite() { n.max(0.) } else { 0. }
}
fn unit_ratio(n: f32) -> f32 {
    if n.is_nan() { 0. } else { n.clamp(0., 1.) }
}

/// Controlled slider. Bind pointer handlers on the returned element. The first
/// width pixels are the track, so slider_value_from_x excludes the value pill.
pub fn slider_control(
    id: impl Into<ElementId>,
    ratio: f32,
    width: f32,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_row()
        .flex_shrink_0()
        .items_center()
        .gap(px(14.))
        .child(slider_track("track", ratio, width).flex_shrink_0())
        .child(status_pill(label, Tone::Accent, false).flex_shrink_0())
}

struct SliderDrag(ElementId);

/// Controlled variant with pointer capture. Store the new ratio in the owner
/// and notify its view. The label stays outside the pointer target.
pub fn slider_control_with_change(
    id: impl Into<ElementId>,
    ratio: f32,
    width: f32,
    label: impl Into<SharedString>,
    on_change: impl Fn(f32, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let id = id.into();
    let width = finite_length(width);
    let slider = slider_control(id.clone(), ratio, width, label);
    bind_slider(slider, id, width, ratio, 0.05, on_change)
}

/// A single editable value beside the rail. Dragging, typing and wheel changes
/// all update the same integer, including ranges with a non-zero start.
pub fn slider_with_input(
    id: &'static str,
    value: i32,
    limits: std::ops::RangeInclusive<i32>,
    suffix: &'static str,
    on_change: impl Fn(i32, &mut Window, &mut App) + 'static,
) -> Div {
    let low = *limits.start();
    let span = limits.end().saturating_sub(low).max(1) as f32;
    let ratio = unit_ratio(value.saturating_sub(low) as f32 / span);
    let width = 142.;
    let rail_id: ElementId = SharedString::from(format!("{id}-slider")).into();
    let rail = slider_track(rail_id.clone(), ratio, width).flex_shrink_0();
    let change: ChangeNumber = std::rc::Rc::new(on_change);
    let drag = change.clone();
    let track = bind_slider(rail, rail_id, width, ratio, 1. / span, move |v, w, cx| {
        let next = low.saturating_add((span * v).round() as i32);
        if next != value {
            drag(next, w, cx);
        }
    });
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(5.))
        .child(div().mx(px(8.)).child(track))
        .child(NumberField {
            buttons: false,
            id: id.into(),
            value,
            range: limits,
            change,
        })
        .when(!suffix.is_empty(), |d| {
            d.child(div().text_size(px(11.)).text_color(muted()).child(suffix))
        })
}

fn bind_slider(
    slider: Stateful<Div>,
    id: ElementId,
    width: f32,
    ratio: f32,
    step_size: f32,
    on_change: impl Fn(f32, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let mut slider = slider.relative();
    if width == 0. {
        return slider;
    }
    let origin = std::rc::Rc::new(std::cell::Cell::new(px(0.)));
    let measured = origin.clone();
    let change = std::rc::Rc::new(on_change);
    let press = change.clone();
    let wheel = change.clone();
    slider = slider.on_scroll(move |event, w, cx| {
        if let Some(step) = wheel_step(event, cx) {
            let next = unit_ratio(unit_ratio(ratio) + step as f32 * step_size);
            if next != ratio {
                wheel(next, w, cx);
            }
        }
    });
    let target = div()
        .id("pointer")
        .absolute()
        .left_0()
        .top_0()
        .h_full()
        .w(px(width))
        .cursor_pointer()
        .occlude()
        .child(
            gpui::canvas(
                move |bounds, _, _| measured.set(bounds.origin.x),
                |_, _, _, _| {},
            )
            .size_full(),
        )
        .on_mouse_down(MouseButton::Left, move |e, window, cx| {
            // GPUI still needs this mouse-down to record the start of the drag.
            press(
                unit_ratio(f32::from(e.position.x - origin.get()) / width),
                window,
                cx,
            );
        })
        .on_drag(SliderDrag(id.clone()), |_, _, _, cx| cx.new(|_| Empty))
        .on_drag_move::<SliderDrag>(move |e, window, cx| {
            if e.drag(cx).0 == id {
                let x = f32::from(e.event.position.x - e.bounds.origin.x);
                change(unit_ratio(x / width), window, cx);
            }
        });
    slider = slider.child(target);
    slider
}

pub fn numeric_stepper_frame(
    id: impl Into<ElementId>,
    input: impl IntoElement,
    unit: impl Into<SharedString>,
    on_minus: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_plus: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let minus = std::rc::Rc::new(on_minus);
    let plus = std::rc::Rc::new(on_plus);
    let (dec, inc) = (minus.clone(), plus.clone());
    glass_surface(div())
        .bg(control_bg())
        .id(id)
        .on_scroll(move |event, w, cx| {
            if let Some(step) = wheel_step(event, cx) {
                let click = ClickEvent::default();
                if step > 0 {
                    plus(&click, w, cx);
                } else {
                    minus(&click, w, cx);
                }
            }
        })
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(4.))
        .p(px(2.))
        .child(icon_button("minus", "minus", "减少").on_click(move |e, w, cx| dec(e, w, cx)))
        .child(div().w(px(56.)).min_w_0().child(input))
        .child(
            div()
                .text_color(muted())
                .text_size(px(11.))
                .child(unit.into()),
        )
        .child(icon_button("plus", "plus", "增加").on_click(move |e, w, cx| inc(e, w, cx)))
}

pub const COLOR_SWATCHES: [[u8; 3]; 24] = [
    [0xf5, 0x9e, 0x0b],
    [0xf9, 0x73, 0x16],
    [0xff, 0x70, 0x60],
    [0xe8, 0x43, 0x65],
    [0xe2, 0x36, 0x96],
    [0xc1, 0x3c, 0xbd],
    [0x9b, 0x5d, 0xe5],
    [0x80, 0x5a, 0xd5],
    [0x58, 0x65, 0xf2],
    [0x28, 0x76, 0xe6],
    [0x0e, 0xa5, 0xe9],
    [0x22, 0xc6, 0xde],
    [0x0d, 0x94, 0x88],
    [0x10, 0xb9, 0x81],
    [0x65, 0xde, 0xb4],
    [0x65, 0xb8, 0x4b],
    [0xa3, 0xcc, 0x37],
    [0xf4, 0xde, 0x49],
    [0x24, 0x27, 0x30],
    [0x49, 0x55, 0x69],
    [0x82, 0x90, 0xa4],
    [0xb9, 0xc3, 0xd2],
    [0xe5, 0xe9, 0xf0],
    [0xff, 0xff, 0xff],
];
fn swatch_rgb([r, g, b]: [u8; 3]) -> Rgba {
    rgb(u32::from_be_bytes([0, r, g, b]))
}
pub fn color_dot_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    rgb: [u8; 3],
    active: bool,
) -> Stateful<Div> {
    let [r, g, b] = rgb;
    trigger(div(), id, active)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .flex_shrink_0()
                .size(px(15.))
                .rounded_full()
                .border_1()
                .border_color(border_strong())
                .bg(swatch_rgb(rgb)),
        )
        .child(single_line_div().child(label.into()))
        .child(
            div()
                .text_color(muted())
                .child(format!("#{r:02X}{g:02X}{b:02X}")),
        )
}

pub fn color_swatch_grid(
    scope: &'static str,
    current: [u8; 3],
    on_pick: impl Fn([u8; 3], &mut Window, &mut App) + 'static,
) -> Div {
    let pick = std::rc::Rc::new(on_pick);
    let mut grid = div().flex().flex_col().gap(px(6.));
    for (y, row) in COLOR_SWATCHES.as_chunks::<6>().0.iter().enumerate() {
        grid = grid.child(div().flex().flex_row().gap(px(6.)).children(
            row.iter().copied().enumerate().map(|(x, color)| {
                let pick = pick.clone();
                div()
                    .id((scope, y * 6 + x))
                    .size(px(30.))
                    .rounded(px(9.))
                    .p(px(2.))
                    .border_1()
                    .border_color(rgba(0))
                    .cursor_pointer()
                    .when(color == current, |d| d.border_color(accent()))
                    .hover(|s| s.border_color(accent()))
                    .child(
                        div()
                            .size_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(6.))
                            .bg(swatch_rgb(color))
                            .border_1()
                            .border_color(glass_border())
                            .when(color == current, |d| {
                                d.child(
                                    div()
                                        .rounded_full()
                                        .bg(rgba(0x00000088))
                                        .p(px(2.))
                                        .child(icon("check", 12., on_accent())),
                                )
                            }),
                    )
                    .on_click(move |_, w, cx| pick(color, w, cx))
            }),
        ));
    }
    grid
}
pub fn color_picker_panel(
    scope: &'static str,
    current: [u8; 3],
    on_pick: impl Fn([u8; 3], &mut Window, &mut App) + 'static,
) -> Div {
    let [r, g, b] = current;
    div()
        .flex()
        .flex_col()
        .gap(px(9.))
        .p(px(8.))
        .text_size(px(12.))
        .text_color(muted())
        .child(format!("当前颜色  #{r:02X}{g:02X}{b:02X}"))
        .child(color_swatch_grid(scope, current, on_pick))
}

fn caption(title: SharedString, detail: SharedString) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(3.))
        .child(
            div()
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(ink())
                .child(title),
        )
        .child(
            div()
                .text_size(px(12.))
                .line_height(px(17.))
                .text_color(muted())
                .child(detail),
        )
}
pub fn subpage_entry(
    id: impl Into<ElementId>,
    icon_name: &'static str,
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    summary: impl Into<SharedString>,
) -> Stateful<Div> {
    let summary = summary.into();
    let width = estimate_text_width(&summary, 11.).ceil() + 24.;
    card_surface()
        .id(id)
        .w_full()
        .flex()
        .items_center()
        .gap(px(10.))
        .p(px(12.))
        .cursor_pointer()
        .hover(|s| s.bg(control_hover_bg()).border_color(border_strong()))
        .child(
            div()
                .flex_shrink_0()
                .size(px(34.))
                .rounded_full()
                .bg(Tone::Accent.bg())
                .flex()
                .items_center()
                .justify_center()
                .child(icon(icon_name, 17., accent())),
        )
        .child(caption(title.into(), detail.into()))
        .child(
            single_line_div()
                .flex_shrink_0()
                .w(px(width))
                .max_w(relative(0.40))
                .text_center()
                .rounded_full()
                .px(px(8.))
                .py(px(3.))
                .text_size(px(11.))
                .text_color(muted())
                .bg(control_bg())
                .child(summary),
        )
        .child(icon("chevron-right", 15., muted()))
}
pub fn breadcrumb_bar(
    id: impl Into<ElementId>,
    parent_label: impl Into<SharedString>,
    current_label: impl Into<SharedString>,
    on_back: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let back = format!("返回 {}", parent_label.into());
    div()
        .w_full()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(8.))
        .text_size(px(13.))
        .text_color(muted())
        .child(
            div()
                .id(id)
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(5.))
                .cursor_pointer()
                .rounded(radius_control())
                .p(px(6.))
                .hover(|s| s.bg(control_hover_bg()).text_color(ink()))
                .child(icon("arrow-left", 14., muted()))
                .child(div().whitespace_nowrap().flex_shrink_0().child(back))
                .on_click(on_back),
        )
        .child("/")
        .child(
            div()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(ink())
                .child(current_label.into()),
        )
}

pub fn dropzone_card(
    id: impl Into<ElementId>,
    icon_name: &'static str,
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    actions: Vec<AnyElement>,
) -> Stateful<Div> {
    card_surface()
        .id(id)
        .w_full()
        .border_dashed()
        .border_color(border_strong())
        .p(px(20.))
        .flex()
        .flex_col()
        .items_center()
        .text_center()
        .gap(px(8.))
        .hover(|s| s.border_color(accent()).bg(Tone::Accent.bg()))
        .drag_over::<ExternalPaths>(|s, _, _, _| s.border_color(accent()).bg(Tone::Accent.bg()))
        .child(icon(icon_name, 26., accent()))
        .child(
            div()
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(ink())
                .child(title.into()),
        )
        .child(
            div()
                .text_size(px(12.))
                .text_color(muted())
                .child(detail.into()),
        )
        .when(!actions.is_empty(), |d| {
            d.child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap(px(6.))
                    .children(actions),
            )
        })
}

pub struct NavTabItem {
    pub id: &'static str,
    pub icon: &'static str,
    pub label: &'static str,
    pub badge: usize,
}
/// Mount in the bottom slot when the available width is below 640 px.
pub fn portrait_tab_bar(
    items: &[NavTabItem],
    active: &'static str,
    on_select: impl Fn(&'static str, &mut Window, &mut App) + 'static,
) -> Div {
    let select = std::rc::Rc::new(on_select);
    glass_surface(div())
        .rounded(radius_card())
        .flex_shrink_0()
        .w_full()
        .flex()
        .p(px(5.))
        .children(items.iter().map(|item| {
            let id = item.id;
            let selected = id == active;
            let fg = if selected { accent() } else { muted() };
            let select = select.clone();
            div()
                .id(ElementId::NamedChild(
                    std::sync::Arc::new("portrait-tabs".into()),
                    id.into(),
                ))
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .items_center()
                .rounded(radius_control())
                .gap(px(2.))
                .py(px(4.))
                .cursor_pointer()
                .hover(|s| s.bg(control_hover_bg()))
                .on_click(move |_, w, cx| select(id, w, cx))
                .child(
                    div()
                        .relative()
                        .w(px(46.))
                        .h(px(26.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .when(selected, |d| d.bg(accent().opacity(0.15)))
                        .child(icon(item.icon, 17., fg))
                        .when(item.badge > 0, |d| {
                            d.child(
                                badge_count(item.badge)
                                    .absolute()
                                    .top(px(-4.))
                                    .right(px(-4.)),
                            )
                        }),
                )
                .child(
                    single_line_div()
                        .max_w_full()
                        .text_size(px(11.))
                        .text_color(fg)
                        .child(item.label),
                )
        }))
}

pub fn checkbox_row(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .min_h(px(super::metrics::CONTROL_H))
        .px(px(7.))
        .py(px(6.))
        .line_height(px(18.))
        .gap(px(8.))
        .rounded(radius_control())
        .cursor_pointer()
        .hover(|s| s.bg(control_hover_bg()))
        .active(pressed)
        .text_color(ink())
        .text_size(px(13.))
        .child(
            div()
                .size(px(17.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(5.))
                .border_1()
                .border_color(border_strong())
                .bg(control_bg())
                .when(checked, |d| {
                    d.border_color(accent())
                        .bg(accent())
                        .child(icon("check", 12., on_accent()))
                }),
        )
        .child(div().min_w_0().child(label.into()))
}
pub fn radio_card(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    selected: bool,
) -> Stateful<Div> {
    card_surface()
        .id(id)
        .flex()
        .items_center()
        .gap(px(10.))
        .p(px(12.))
        .cursor_pointer()
        .hover(|s| s.border_color(accent()))
        .when(selected, |d| {
            d.border_color(accent()).bg(selection_fill(0.10))
        })
        .active(|s| s.border_color(accent()).bg(selection_fill(0.22)))
        .child(
            div()
                .flex_shrink_0()
                .size(px(16.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .border_1()
                .border_color(border_strong())
                .when(selected, |d| {
                    d.border_color(accent()).child(dot_marker(8., accent()))
                }),
        )
        .child(caption(title.into(), detail.into()))
}
pub fn progress_bar(ratio: f32, tone: Tone) -> Div {
    div()
        .w_full()
        .h(px(5.))
        .rounded_full()
        .bg(control_bg())
        .child(
            div()
                .h_full()
                .w(relative(unit_ratio(ratio)))
                .rounded_full()
                .bg(tone.fg()),
        )
}
pub fn sparkline(values: &[f32], tone: Tone) -> Div {
    let samples: Vec<_> = values
        .iter()
        .copied()
        .filter(|v| v.is_finite())
        .map(f64::from)
        .collect();
    let low = samples.iter().copied().fold(f64::INFINITY, f64::min);
    let high = samples.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    div().w_full().h(px(32.)).child(
        gpui::canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                if samples.is_empty() {
                    return;
                }
                let mut path = PathBuilder::stroke(px(1.75));
                let width = f32::from(bounds.size.width);
                let height = f32::from(bounds.size.height);
                let n = samples.len().max(2);
                for i in 0..n {
                    let v = samples[i.min(samples.len() - 1)];
                    let y = if high > low {
                        ((high - v) / (high - low)) as f32
                    } else {
                        0.5
                    };
                    let pos = bounds.origin
                        + point(
                            px(width * i as f32 / (n - 1) as f32),
                            px(2. + (height - 4.).max(0.) * y),
                        );
                    if i == 0 {
                        path.move_to(pos)
                    } else {
                        path.line_to(pos)
                    }
                }
                if let Ok(line) = path.build() {
                    window.paint_path(line, tone.fg())
                }
            },
        )
        .size_full(),
    )
}

#[cfg(test)]
mod tests {
    use super::{COLOR_SWATCHES, slider_value_from_x, unit_ratio};

    use super::estimate_text_width;
    #[test]
    fn text_width_uses_longest_line() {
        assert_eq!(estimate_text_width("", 12.), 0.);
        for (text, expected) in [
            ("abc", 16.8),
            ("中文", 20.8),
            ("A中！", 26.4),
            ("中\r\nabc\nx", 16.8),
        ] {
            assert!((estimate_text_width(text, 10.) - expected).abs() < 0.001);
        }
    }
    #[test]
    fn ratios_and_swatches_are_well_formed() {
        assert_eq!(unit_ratio(f32::NAN), 0.);
        assert_eq!(unit_ratio(f32::INFINITY), 1.);
        assert_eq!(unit_ratio(-1.), 0.);
        assert_eq!(unit_ratio(0.28), 0.28);
        for (i, swatch) in COLOR_SWATCHES.iter().enumerate() {
            assert!(!COLOR_SWATCHES[..i].contains(swatch));
        }
    }
    #[test]
    fn slider_value_from_x_edges() {
        assert_eq!(slider_value_from_x(-5., 100., 20, 100), 20);
        assert_eq!(slider_value_from_x(50., 100., 0, 255), 128);
        assert_eq!(slider_value_from_x(200., 100., 20, 100), 100);
        assert_eq!(slider_value_from_x(1., 0., 20, 100), 20);
        assert_eq!(slider_value_from_x(1., 10., 50, 20), 50);
        assert_eq!(slider_value_from_x(25., 100., 20, 100), 40);
    }
}
