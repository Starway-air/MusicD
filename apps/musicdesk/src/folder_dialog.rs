//! Avoid GPUI 0.2 Windows HasDisplayHandle, which currently panics.
#[cfg(target_os = "windows")]
pub fn build(window: &gpui::Window) -> rfd::AsyncFileDialog {
    use raw_window_handle::{
        DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
    };
    struct Parent<'a>(&'a gpui::Window);
    impl HasWindowHandle for Parent<'_> {
        fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
            HasWindowHandle::window_handle(self.0)
        }
    }
    impl HasDisplayHandle for Parent<'_> {
        fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
            Ok(DisplayHandle::windows())
        }
    }
    rfd::AsyncFileDialog::new().set_parent(&Parent(window))
}
#[cfg(not(target_os = "windows"))]
pub fn build(window: &gpui::Window) -> rfd::AsyncFileDialog {
    rfd::AsyncFileDialog::new().set_parent(window)
}
