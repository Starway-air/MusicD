use serde::{Deserialize, Serialize};

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GlassScope {
    #[default]
    FullWindow,
    SidebarOnly,
    Off,
}
#[allow(dead_code)]
impl GlassScope {
    pub const ALL: [Self; 3] = [Self::FullWindow, Self::SidebarOnly, Self::Off];
    pub fn label(self) -> &'static str {
        match self {
            Self::FullWindow => "全窗通透毛玻璃",
            Self::SidebarOnly => "仅侧栏毛玻璃",
            Self::Off => "纯色不透明",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackdropMaterial {
    #[default]
    Acrylic,
    Mica,
    MicaAlt,
    Solid,
}

#[allow(dead_code)]
impl BackdropMaterial {
    pub const ALL: [Self; 4] = [Self::Acrylic, Self::Mica, Self::MicaAlt, Self::Solid];

    pub fn label(self) -> &'static str {
        match self {
            Self::Acrylic => "亚克力毛玻璃",
            Self::Mica => "云母 Mica",
            Self::MicaAlt => "云母加深",
            Self::Solid => "纯色不透明",
        }
    }

    pub fn is_translucent(self) -> bool {
        self != Self::Solid
    }
}

#[cfg(windows)]
pub fn apply_window_backdrop(hwnd: isize, material: BackdropMaterial, dark_mode: bool) {
    use windows_sys::Win32::Graphics::Dwm::*;
    let backdrop = match material {
        BackdropMaterial::Acrylic => DWMSBT_TRANSIENTWINDOW,
        BackdropMaterial::Mica => DWMSBT_MAINWINDOW,
        BackdropMaterial::MicaAlt => DWMSBT_TABBEDWINDOW,
        BackdropMaterial::Solid => DWMSBT_NONE,
    };
    use windows_sys::Win32::{
        Foundation::HWND,
        System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW},
        UI::WindowsAndMessaging::{
            GWL_STYLE, GetWindowLongW, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
            SWP_NOZORDER, SetWindowLongW, SetWindowPos, WS_CAPTION, WS_SYSMENU,
        },
    };
    #[repr(C)]
    struct WtaOptions {
        flags: u32,
        mask: u32,
    }
    type SetThemeAttribute = unsafe extern "system" fn(HWND, i32, *const WtaOptions, u32) -> i32;
    const WTA_NONCLIENT: i32 = 1;
    #[repr(C)]
    struct AccentPolicy {
        state: u32,
        flags: u32,
        color: u32,
        animation: u32,
    }
    #[repr(C)]
    struct AttributeData {
        attribute: u32,
        data: *mut AccentPolicy,
        size: usize,
    }
    type SetComposition = unsafe extern "system" fn(HWND, *mut AttributeData) -> i32;
    // Same ABI as MARGINS without requiring the optional Win32_UI_Controls feature.
    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmExtendFrameIntoClientArea(hwnd: HWND, margins: *const [i32; 4]) -> i32;
    }
    let hwnd = hwnd as HWND;
    // user32 is already loaded by GPUI. The attribute buffers live through each synchronous call.
    unsafe {
        // GPUI owns the caption, including when DWM extends glass over a maximized window.
        let theme = windows_sys::w!("uxtheme.dll");
        let mut module = GetModuleHandleW(theme);
        if module.is_null() {
            module = LoadLibraryW(theme);
        }
        if !module.is_null()
            && let Some(proc) = GetProcAddress(module, c"SetWindowThemeAttribute".as_ptr().cast())
        {
            let set_theme: SetThemeAttribute = std::mem::transmute(proc);
            // Suppress the caption, icon, system menu and mirrored help button.
            let options = WtaOptions {
                flags: 0x0f,
                mask: 0x0f,
            };
            set_theme(
                hwnd,
                WTA_NONCLIENT,
                &options,
                size_of::<WtaOptions>() as u32,
            );
        }

        // Preserve the resize frame and both min/max boxes for snapping and hit testing.
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        let clean = style & !(WS_SYSMENU | WS_CAPTION);
        if clean != style {
            SetWindowLongW(hwnd, GWL_STYLE, clean as i32);
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }

        let module = GetModuleHandleW(windows_sys::w!("user32.dll"));
        let set = if module.is_null() {
            None
        } else {
            GetProcAddress(module, c"SetWindowCompositionAttribute".as_ptr().cast())
        };
        let accent = |state| {
            if let Some(proc) = set {
                let set: SetComposition = std::mem::transmute(proc);
                let mut policy = AccentPolicy {
                    state,
                    flags: 0,
                    color: if state == 0 {
                        0
                    } else if dark_mode {
                        0x99202020
                    } else {
                        0x99ffffff
                    },
                    animation: 0,
                };
                let mut data = AttributeData {
                    attribute: 19,
                    data: &raw mut policy,
                    size: size_of::<AccentPolicy>(),
                };
                set(hwnd, &raw mut data);
            }
        };
        accent(0);
        let margins = if material.is_translucent() {
            [-1; 4]
        } else {
            [0; 4]
        };
        DwmExtendFrameIntoClientArea(hwnd, &margins);
        let set_dwm = |attribute: i32, value: i32| {
            DwmSetWindowAttribute(
                hwnd,
                attribute as u32,
                (&raw const value).cast(),
                size_of::<i32>() as u32,
            )
        };
        set_dwm(DWMWA_USE_IMMERSIVE_DARK_MODE, i32::from(dark_mode));
        set_dwm(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND);
        if set_dwm(DWMWA_SYSTEMBACKDROP_TYPE, backdrop) != 0 && material.is_translucent() {
            accent(4);
        }
    }
}

#[cfg(not(windows))]
pub fn apply_window_backdrop(_: isize, _: BackdropMaterial, _: bool) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_defaults_and_names() {
        assert_eq!(GlassScope::default(), GlassScope::FullWindow);
        assert_eq!(
            serde_json::to_string(&GlassScope::ALL).unwrap(),
            r#"["full_window","sidebar_only","off"]"#
        );
        assert!(GlassScope::ALL.iter().all(|v| !v.label().is_empty()));
    }
    #[test]
    fn material_choices_and_wire_names() {
        assert_eq!(
            BackdropMaterial::ALL.map(BackdropMaterial::label),
            ["亚克力毛玻璃", "云母 Mica", "云母加深", "纯色不透明"]
        );
        for (material, name) in BackdropMaterial::ALL
            .into_iter()
            .zip(["acrylic", "mica", "mica_alt", "solid"])
        {
            let json = serde_json::to_string(&material).unwrap();
            assert_eq!(json, format!("{name:?}"));
            assert_eq!(
                serde_json::from_str::<BackdropMaterial>(&json).unwrap(),
                material
            );
            assert_eq!(material.is_translucent(), name != "solid");
        }
    }
}
