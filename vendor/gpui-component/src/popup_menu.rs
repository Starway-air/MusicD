use crate::{menu::PopupMenu, popover::Popover, Selectable};
use gpui::{Anchor, Context, ElementId, InteractiveElement, IntoElement, Styled, Window};

pub use crate::menu::PopupMenuItem;

pub trait PopupMenuExt: Styled + Selectable + InteractiveElement + IntoElement + 'static {
    fn popup_menu(
        self,
        f: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> Popover {
        self.popup_menu_with_anchor(Anchor::TopLeft, f)
    }

    fn popup_menu_with_anchor(
        mut self,
        anchor: impl Into<Anchor>,
        f: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> Popover {
        let style = self.style().clone();
        let id = self.interactivity().element_id.clone();
        let state_id: ElementId = format!("popup-menu:{id:?}").into();
        Popover::new(state_id.clone())
            .appearance(false)
            .trigger(self)
            .trigger_style(style)
            .anchor(anchor)
            .content(move |_, window, cx| {
                let state = window.use_keyed_state(state_id.clone(), cx, |_, _| {
                    Option::<gpui::Entity<PopupMenu>>::None
                });
                match state.read(cx).clone() {
                    Some(menu) => menu,
                    None => {
                        let menu = PopupMenu::build(window, cx, |menu, window, cx| {
                            f(menu, window, cx)
                        });
                        state.update(cx, |current, _| *current = Some(menu.clone()));
                        menu
                    }
                }
            })
    }
}

impl<T> PopupMenuExt for T where T: Styled + Selectable + InteractiveElement + IntoElement + 'static {}
