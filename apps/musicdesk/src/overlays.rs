//! Ordered modal stack. One source of truth for which layer is on top,
//! which layer Escape dismisses and how overlays are stacked when drawn.

use gpui::IntoElement;

/// Modal layers, bottom to top. Order of the enum is the stacking order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Overlay {
    LibraryFolders,
    WorkbenchFolders,
    UnifiedImport,
    BulkExport,
    PackageUninstall,
    MatchPicker,
    CoverViewer,
    Calibration,
    MatchReport,
    CommandPalette,
}

impl Overlay {
    #[cfg(debug_assertions)]
    pub(crate) fn name(self) -> &'static str {
        match self {
            Overlay::LibraryFolders => "library-folders",
            Overlay::WorkbenchFolders => "workbench-folders",
            Overlay::UnifiedImport => "unified-import",
            Overlay::BulkExport => "bulk-export",
            Overlay::PackageUninstall => "package-uninstall",
            Overlay::MatchPicker => "match-picker",
            Overlay::CoverViewer => "cover-viewer",
            Overlay::Calibration => "calibration",
            Overlay::MatchReport => "match-report",
            Overlay::CommandPalette => "command-palette",
        }
    }

    /// Lower values are drawn below higher ones; two overlays of the same kind
    /// cannot be open at once.
    fn rank(self) -> u8 {
        self as u8
    }
}

/// The stack itself never touches GPUI; callers notify the window.
#[derive(Default, Debug)]
pub(crate) struct OverlayStack {
    stack: Vec<Overlay>,
}

impl OverlayStack {
    pub(crate) fn is_open(&self, overlay: Overlay) -> bool {
        self.stack.contains(&overlay)
    }

    pub(crate) fn top(&self) -> Option<Overlay> {
        self.stack
            .iter()
            .max_by_key(|overlay| overlay.rank())
            .copied()
    }

    /// Returns true when the stack changed.
    pub(crate) fn push(&mut self, overlay: Overlay) -> bool {
        if self.is_open(overlay) {
            return false;
        }
        self.stack.push(overlay);
        self.stack.sort_by_key(|overlay| overlay.rank());
        true
    }

    /// Returns true when the overlay was present and got removed.
    pub(crate) fn pop(&mut self, overlay: Overlay) -> bool {
        let before = self.stack.len();
        self.stack.retain(|item| *item != overlay);
        self.stack.len() != before
    }

    #[cfg(test)]
    pub(crate) fn pop_top(&mut self) -> Option<Overlay> {
        let top = self.top()?;
        self.pop(top);
        Some(top)
    }

    /// Layers from bottom to top, for a single ordered render pass.
    pub(crate) fn layers(&self) -> &[Overlay] {
        &self.stack
    }

    #[cfg(test)]
    pub(crate) fn kinds(&self) -> Vec<Overlay> {
        self.stack.clone()
    }
}

impl crate::MusicDesk {
    pub(crate) fn overlay_open(&self, overlay: Overlay) -> bool {
        self.overlays.is_open(overlay)
    }

    pub(crate) fn open_overlay(&mut self, overlay: Overlay, cx: &mut gpui::Context<Self>) {
        if self.overlays.push(overlay) {
            cx.notify();
        }
    }

    /// Matching keeps its picker on screen: Escape must not drop the search context.
    pub(crate) fn overlay_dismiss_blocked(&self, overlay: Overlay) -> bool {
        match overlay {
            Overlay::MatchPicker => self.matching_busy || self.candidate_searching,
            Overlay::UnifiedImport => self.package_import_busy,
            Overlay::BulkExport => self.package_ui.export_busy,
            _ => false,
        }
    }

    pub(crate) fn close_overlay(&mut self, overlay: Overlay, cx: &mut gpui::Context<Self>) {
        if self.overlays.pop(overlay) {
            match overlay {
                Overlay::UnifiedImport => self.package_ui.clear_import_stage(),
                Overlay::BulkExport => self.package_ui.clear_export_stage(),
                Overlay::PackageUninstall => self.package_ui.clear_uninstall_stage(),
                Overlay::Calibration => self.cancel_lyric_calibration(),
                _ => {}
            }
            cx.notify();
        }
    }
}
/// Which layer one Escape press dismisses. Order is the visual stacking order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum OverlayKind {
    LyricGesture,
    LibraryMenu,
    SidebarDrag,
    SettingsSubpage,
    LibrarySelection,
    WorkbenchSelection,
    SettingsPage,
}

/// Snapshot of which dismissible layers are currently present.
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct OverlayPresence {
    pub lyric_gesture: bool,
    pub library_menu: bool,
    pub sidebar_drag: bool,
    pub settings_subpage: bool,
    pub library_selection: bool,
    pub workbench_selection: bool,
    pub settings_page: bool,
}

/// Pure ordering: the first present layer wins, topmost first.
pub(crate) fn top_overlay(presence: &OverlayPresence) -> Option<OverlayKind> {
    use OverlayKind::*;
    let ordered = [
        (presence.lyric_gesture, LyricGesture),
        (presence.library_menu, LibraryMenu),
        (presence.sidebar_drag, SidebarDrag),
        (presence.settings_subpage, SettingsSubpage),
        (presence.library_selection, LibrarySelection),
        (presence.workbench_selection, WorkbenchSelection),
        (presence.settings_page, SettingsPage),
    ];
    ordered
        .into_iter()
        .find_map(|(present, kind)| present.then_some(kind))
}

impl crate::MusicDesk {
    /// Escape handling in one place: modal stack first, then transient layers.
    pub(crate) fn dismiss_top_layer(&mut self, cx: &mut gpui::Context<Self>) {
        if let Some(
            overlay @ (Overlay::UnifiedImport | Overlay::BulkExport | Overlay::PackageUninstall),
        ) = self.overlays.top()
        {
            if !self.overlay_dismiss_blocked(overlay) {
                self.close_overlay(overlay, cx);
                trace_dismissal(self.overlays.top());
            }
            return;
        }
        if self.audition_volume_menu_open {
            self.audition_volume_menu_open = false;
            self.audition_volume_dragging = false;
            cx.notify();
            return;
        }
        if self.page == crate::Page::Search && self.search_source_menu_open {
            self.search_source_menu_open = false;
            cx.notify();
            return;
        }
        if self.match_source_menu_open {
            self.match_source_menu_open = false;
            cx.notify();
            return;
        }
        if self.page == crate::Page::Settings && self.source_context_menu.take().is_some() {
            cx.notify();
            return;
        }
        if self.page == crate::Page::Workbench {
            if self.workbench_ui.action_context_menu.take().is_some()
                || self.workbench_ui.action_filter_open
                || self.workbench_ui.action_group_modal.take().is_some()
                || self.workbench_ui.action_picker.take().is_some()
            {
                self.workbench_ui.action_filter_open = false;
                cx.notify();
                return;
            }
            if self.workbench_chat_open && self.workbench_ai.has_editing_turn() {
                self.workbench_ai.clear_editing_turn();
                cx.notify();
                return;
            }
            if self.workbench_dismiss_run(cx) {
                return;
            }
        }
        if let Some(overlay) = self.overlays.top() {
            if !self.overlay_dismiss_blocked(overlay) {
                if overlay == Overlay::MatchPicker {
                    self.match_source_menu_open = false;
                }
                self.close_overlay(overlay, cx);
                trace_dismissal(self.overlays.top());
                cx.notify();
            }
            return;
        }
        if self.page == crate::Page::Workbench {
            if self.workbench_pending_action_import.take().is_some()
                || self.workbench_pending_flow_import.take().is_some()
            {
                cx.notify();
                return;
            }
            if self.workbench_page != crate::workbench::home::WorkbenchPage::Home {
                self.workbench_return_home(cx);
                return;
            }
        }
        self.dismiss_transient_layer(cx);
    }

    /// Non-mutating snapshot used by `top_overlay` so the order has one source.
    fn overlay_presence(&self) -> OverlayPresence {
        let settings_page = self.page == crate::Page::Settings;
        OverlayPresence {
            lyric_gesture: self.lyric_output_intent.is_some() || self.timeline_drag_active(),
            library_menu: self.library_menu.is_some(),
            sidebar_drag: self.sidebar_drag,
            settings_subpage: settings_page && self.settings_page.parent() != self.settings_page,
            library_selection: self.page == crate::Page::Library
                && !self.editor_open
                && !self.lyric_editor_open
                && !self.matching_busy,
            workbench_selection: self.page == crate::Page::Workbench
                && !self.workbench_selected_assets.is_empty(),
            settings_page,
        }
    }

    fn dismiss_transient_layer(&mut self, cx: &mut gpui::Context<Self>) {
        let Some(top) = top_overlay(&self.overlay_presence()) else {
            return;
        };
        match top {
            OverlayKind::LyricGesture => {
                self.lyric_output_intent = None;
                self.cancel_timeline_drag();
                cx.notify();
            }
            OverlayKind::LibraryMenu => {
                self.library_menu = None;
                cx.notify();
            }
            OverlayKind::SidebarDrag => {
                self.sidebar_drag = false;
                self.persist_preferences(cx);
            }
            OverlayKind::SettingsSubpage => {
                self.navigate_settings(self.settings_page.parent(), cx);
            }
            OverlayKind::LibrarySelection => {
                self.library_batch = false;
                self.selected_paths.clear();
                cx.notify();
            }
            OverlayKind::WorkbenchSelection => {
                self.workbench_selected_assets.clear();
                self.workbench_selection_anchor = None;
                cx.notify();
            }
            OverlayKind::SettingsPage => self.close_settings(cx),
        }
    }
}

impl crate::MusicDesk {
    /// One root-level pass draws the page-independent modals in stack order.
    pub(crate) fn render_overlays(&self, cx: &mut gpui::Context<Self>) -> Vec<gpui::AnyElement> {
        let mut layers = Vec::new();
        for overlay in self.overlays.layers() {
            match overlay {
                Overlay::LibraryFolders => layers.push(self.render_library_folders_dialog(cx)),
                Overlay::WorkbenchFolders => layers.push(self.render_workbench_folders_dialog(cx)),
                Overlay::UnifiedImport => layers.push(self.render_unified_import_dialog(cx)),
                Overlay::BulkExport => layers.push(self.render_bulk_export_dialog(cx)),
                Overlay::PackageUninstall => layers.push(self.render_package_uninstall_dialog(cx)),
                Overlay::MatchPicker => {
                    layers.push(self.render_match_picker(cx).into_any_element())
                }
                Overlay::CoverViewer => {
                    layers.push(self.render_cover_viewer(cx).into_any_element())
                }
                Overlay::Calibration => {
                    layers.push(self.render_calibration_dialog(cx).into_any_element())
                }
                Overlay::MatchReport => layers.push(self.render_match_report_dialog(cx)),
                Overlay::CommandPalette => layers.push(self.render_command_palette(cx)),
            }
        }
        layers
    }
}

/// Debug-only interaction trace: every dismissal appends one JSON line so an
/// external input driver can verify the layer order with real key presses.
fn trace_dismissal(remaining_top: Option<Overlay>) {
    #[cfg(debug_assertions)]
    if let Some(path) = std::env::var_os("MUSICDESK_TEST_INTERACTION_LOG") {
        let line = format!(
            "{{\"top\":{:?}}}\n",
            remaining_top.map(Overlay::name).unwrap_or("none")
        );
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            use std::io::Write;
            let _ = file.write_all(line.as_bytes());
        }
    }
    #[cfg(not(debug_assertions))]
    let _ = remaining_top;
}
#[cfg(test)]
mod tests {
    use super::{Overlay, OverlayStack};

    #[test]
    fn pushing_keeps_one_entry_per_layer_and_orders_by_rank() {
        let mut stack = OverlayStack::default();
        assert!(stack.push(Overlay::MatchReport));
        assert!(stack.push(Overlay::LibraryFolders));
        assert!(!stack.push(Overlay::MatchReport));
        assert_eq!(
            stack.kinds(),
            vec![Overlay::LibraryFolders, Overlay::MatchReport]
        );
        assert_eq!(stack.top(), Some(Overlay::MatchReport));
    }

    #[test]
    fn popping_top_walks_back_down_the_stack() {
        let mut stack = OverlayStack::default();
        stack.push(Overlay::MatchPicker);
        stack.push(Overlay::CoverViewer);
        assert_eq!(stack.pop_top(), Some(Overlay::CoverViewer));
        assert_eq!(stack.pop_top(), Some(Overlay::MatchPicker));
        assert_eq!(stack.pop_top(), None);
        assert!(stack.top().is_none());
    }

    #[test]
    fn closing_a_layer_below_the_top_keeps_the_top_open() {
        let mut stack = OverlayStack::default();
        stack.push(Overlay::LibraryFolders);
        stack.push(Overlay::CoverViewer);
        assert!(stack.pop(Overlay::LibraryFolders));
        assert_eq!(stack.top(), Some(Overlay::CoverViewer));
        assert!(!stack.pop(Overlay::LibraryFolders));
    }
}
