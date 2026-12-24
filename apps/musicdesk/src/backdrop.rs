use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GlassScope {
    #[default]
    FullWindow,
    SidebarOnly,
    Off,
}
impl GlassScope {
    pub const ALL: [Self; 3] = [Self::FullWindow, Self::SidebarOnly, Self::Off];
    pub fn label(self) -> &'static str {
        match self {
            Self::FullWindow => "全窗",
            Self::SidebarOnly => "仅侧栏",
            Self::Off => "纯色",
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

impl BackdropMaterial {
    pub const ALL: [Self; 4] = [Self::Acrylic, Self::Mica, Self::MicaAlt, Self::Solid];

    pub fn label(self) -> &'static str {
        match self {
            Self::Acrylic => "亚克力",
            Self::Mica => "云母",
            Self::MicaAlt => "深云母",
            Self::Solid => "纯色",
        }
    }

    pub fn is_translucent(self) -> bool {
        self != Self::Solid
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum BackdropStrategy {
    Solid,
    Win11SystemBackdrop,
    Win11MicaLegacy,
    Win10Acrylic,
    Win10BlurBehind,
}
#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackdropPlan {
    pub strategy: BackdropStrategy,
    pub dark_mode_attr: i32,
    pub extend_frame_margins: [i32; 4],
    pub accent_state: u32,
    pub accent_flags: u32,
    pub accent_color: u32,
    pub apply_round_corners: bool,
}
#[cfg(any(windows, test))]
pub fn resolve_backdrop_plan(
    build: u32,
    material: BackdropMaterial,
    dark_mode: bool,
    transparency_enabled: bool,
) -> BackdropPlan {
    let mut p = BackdropPlan {
        strategy: BackdropStrategy::Solid,
        dark_mode_attr: if build >= 18985 { 20 } else { 19 },
        extend_frame_margins: [0; 4],
        accent_state: 0,
        accent_flags: 0,
        accent_color: 0,
        apply_round_corners: false,
    };
    if material == BackdropMaterial::Solid || build < 17763 || !transparency_enabled {
        return p;
    }
    p.apply_round_corners = build >= 22000;
    p.strategy = if build >= 22621 {
        BackdropStrategy::Win11SystemBackdrop
    } else if build >= 22000 && material != BackdropMaterial::Acrylic {
        BackdropStrategy::Win11MicaLegacy
    } else if material == BackdropMaterial::Acrylic {
        BackdropStrategy::Win10Acrylic
    } else {
        BackdropStrategy::Win10BlurBehind
    };
    // Only DWM system materials require extending the non-client frame.
    // On Windows 10 the accent already covers the client area.
    if matches!(
        p.strategy,
        BackdropStrategy::Win11SystemBackdrop | BackdropStrategy::Win11MicaLegacy
    ) {
        p.extend_frame_margins = [-1; 4];
    }
    if p.strategy == BackdropStrategy::Win10BlurBehind {
        p.accent_state = 3;
        p.accent_flags = 2;
    } else {
        p.accent_state = 4;
        // ACCENT_POLICY uses AABBGGRR. Do not use the blur-behind flags
        // for acrylic. The application draws the rest of the tint itself.
        p.accent_color = if dark_mode { 0x24201b19 } else { 0x24fbf7f4 };
    }
    p
}

#[cfg(any(windows, test))]
impl BackdropPlan {
    fn try_accent(self, mut set: impl FnMut(u32, u32, u32) -> bool) -> BackdropStrategy {
        use BackdropStrategy::*;
        if self.accent_state == 4 && set(4, self.accent_flags, self.accent_color) {
            Win10Acrylic
        } else if self.accent_state != 0 && set(3, 2, 0) {
            Win10BlurBehind
        } else {
            set(0, 0, 0);
            Solid
        }
    }
}

impl BackdropStrategy {
    /// Legacy blur has no theme-aware base. Keep a third of the remaining
    /// tint for legibility, leaving room for the separate canvas overlay.
    pub fn glass(self, scope: GlassScope, sidebar: u8) -> (GlassScope, u8) {
        match self {
            Self::Solid => (GlassScope::Off, sidebar),
            Self::Win10Acrylic | Self::Win10BlurBehind if scope != GlassScope::Off => {
                let opacity = sidebar.min(100);
                (scope, opacity + (100 - opacity).div_ceil(3))
            }
            _ => (scope, sidebar),
        }
    }
}

#[cfg(windows)]
pub fn windows_build_number() -> u32 {
    static BUILD: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *BUILD.get_or_init(|| {
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
            #[repr(C)]
            struct Version {
                size: u32,
                major: u32,
                minor: u32,
                build: u32,
                platform: u32,
                service: [u16; 128],
            }
            let module = GetModuleHandleW(windows_sys::w!("ntdll.dll"));
            if !module.is_null()
                && let Some(proc) = GetProcAddress(module, c"RtlGetVersion".as_ptr().cast())
            {
                let get: unsafe extern "system" fn(*mut Version) -> i32 = std::mem::transmute(proc);
                let mut v = Version {
                    size: size_of::<Version>() as u32,
                    major: 0,
                    minor: 0,
                    build: 0,
                    platform: 0,
                    service: [0; 128],
                };
                if get(&mut v) == 0 {
                    return v.build;
                }
            }
        }
        0
    })
}
pub fn system_animations_enabled() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
        };
        let mut enabled: i32 = 1;
        // SAFETY: SPI_GETCLIENTAREAANIMATION writes one BOOL to pvParam.
        let ok = unsafe {
            SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut enabled).cast(), 0)
        };
        ok == 0 || enabled != 0
    }
    #[cfg(not(windows))]
    true
}
#[cfg(windows)]
pub fn system_transparency_enabled() -> bool {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Registry::*;
        use windows_sys::Win32::UI::{
            Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
            WindowsAndMessaging::{SPI_GETHIGHCONTRAST, SystemParametersInfoW},
        };
        let mut contrast = HIGHCONTRASTW {
            cbSize: size_of::<HIGHCONTRASTW>() as u32,
            ..Default::default()
        };
        if SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            contrast.cbSize,
            (&raw mut contrast).cast(),
            0,
        ) != 0
            && contrast.dwFlags & HCF_HIGHCONTRASTON != 0
        {
            return false;
        }
        let mut key = std::ptr::null_mut();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            windows_sys::w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            0,
            KEY_QUERY_VALUE,
            &mut key,
        ) == 0
        {
            let mut value = 1u32;
            let mut size = 4;
            let mut kind = 0;
            let code = RegQueryValueExW(
                key,
                windows_sys::w!("EnableTransparency"),
                std::ptr::null(),
                &mut kind,
                (&raw mut value).cast(),
                &mut size,
            );
            RegCloseKey(key);
            if code == 0 && kind == REG_DWORD && size == 4 {
                return value != 0;
            }
        }
    }
    true
}
#[cfg(windows)]
pub fn apply_window_backdrop(
    hwnd: isize,
    material: BackdropMaterial,
    dark_mode: bool,
) -> BackdropStrategy {
    let build = windows_build_number();
    use windows_sys::Win32::Graphics::Dwm::*;
    // GPUI uses an alpha-ignoring swap chain when DirectComposition is disabled.
    let composition = unsafe {
        GetWindowLongW(hwnd as HWND, GWL_EXSTYLE) as u32 & WS_EX_NOREDIRECTIONBITMAP != 0
    };
    let plan = resolve_backdrop_plan(
        build,
        material,
        dark_mode,
        composition && system_transparency_enabled(),
    );
    let backdrop = match material {
        BackdropMaterial::Acrylic => DWMSBT_TRANSIENTWINDOW,
        BackdropMaterial::Mica => DWMSBT_MAINWINDOW,
        BackdropMaterial::MicaAlt => DWMSBT_TABBEDWINDOW,
        BackdropMaterial::Solid => DWMSBT_NONE,
    };
    use windows_sys::Win32::{
        Foundation::HWND,
        System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW},
        UI::WindowsAndMessaging::{GWL_EXSTYLE, GetWindowLongW, WS_EX_NOREDIRECTIONBITMAP},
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

        let module = GetModuleHandleW(windows_sys::w!("user32.dll"));
        let set = if module.is_null() {
            None
        } else {
            GetProcAddress(module, c"SetWindowCompositionAttribute".as_ptr().cast())
        };
        let accent = |state, flags, color| {
            if let Some(proc) = set {
                let set: SetComposition = std::mem::transmute(proc);
                let mut policy = AccentPolicy {
                    state,
                    flags,
                    color,
                    animation: 0,
                };
                let mut data = AttributeData {
                    attribute: 19,
                    data: &raw mut policy,
                    size: size_of::<AccentPolicy>(),
                };
                return set(hwnd, &raw mut data) != 0;
            }
            false
        };
        let set_dwm = |attribute: i32, value: i32| {
            DwmSetWindowAttribute(
                hwnd,
                attribute as u32,
                (&raw const value).cast(),
                size_of::<i32>() as u32,
            )
        };
        set_dwm(plan.dark_mode_attr, i32::from(dark_mode));
        if build >= 22000 {
            set_dwm(
                DWMWA_WINDOW_CORNER_PREFERENCE,
                if plan.apply_round_corners {
                    DWMWCP_ROUND
                } else {
                    DWMWCP_DEFAULT
                },
            );
        }
        if build < 22000 {
            return plan.try_accent(accent);
        }
        if build >= 22621 {
            set_dwm(DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_NONE);
        } else {
            set_dwm(1029, 0);
        }
        accent(0, 0, 0);
        let extended = DwmExtendFrameIntoClientArea(hwnd, &plan.extend_frame_margins) == 0;
        let applied = extended
            && match plan.strategy {
                BackdropStrategy::Win11SystemBackdrop => {
                    set_dwm(DWMWA_SYSTEMBACKDROP_TYPE, backdrop) == 0
                }
                BackdropStrategy::Win11MicaLegacy => set_dwm(1029, 1) == 0,
                _ => false,
            };
        if applied || plan.strategy == BackdropStrategy::Solid {
            return plan.strategy;
        }
        // A failed system material must not leave an extended black frame
        // underneath the compatibility blur.
        DwmExtendFrameIntoClientArea(hwnd, &[0; 4]);
        plan.try_accent(accent)
    }
}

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
            ["亚克力", "云母", "深云母", "纯色"]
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

#[cfg(test)]
mod plan_tests {
    use super::*;
    #[test]
    fn build_matrix() {
        for build in [17763, 19045, 22000, 22621, 26100] {
            for material in BackdropMaterial::ALL {
                let p = resolve_backdrop_plan(build, material, true, true);
                assert_eq!(p.dark_mode_attr, if build >= 18985 { 20 } else { 19 });
                if material == BackdropMaterial::Solid {
                    assert_eq!(p.strategy, BackdropStrategy::Solid);
                    assert_eq!(p.extend_frame_margins, [0; 4]);
                } else {
                    let system =
                        build >= 22621 || (build >= 22000 && material != BackdropMaterial::Acrylic);
                    assert_eq!(
                        p.extend_frame_margins,
                        if system { [-1; 4] } else { [0; 4] }
                    );
                    assert_eq!(p.apply_round_corners, build >= 22000);
                    assert_eq!(
                        p.strategy,
                        if build >= 22621 {
                            BackdropStrategy::Win11SystemBackdrop
                        } else if build >= 22000 && material != BackdropMaterial::Acrylic {
                            BackdropStrategy::Win11MicaLegacy
                        } else if material == BackdropMaterial::Acrylic {
                            BackdropStrategy::Win10Acrylic
                        } else {
                            BackdropStrategy::Win10BlurBehind
                        }
                    );
                }
                assert_eq!(
                    resolve_backdrop_plan(build, material, false, false).strategy,
                    BackdropStrategy::Solid
                );
            }
        }
        assert_eq!(
            resolve_backdrop_plan(19045, BackdropMaterial::Acrylic, true, true).accent_color,
            0x24201b19
        );
        assert_eq!(
            resolve_backdrop_plan(17763, BackdropMaterial::Acrylic, false, true).accent_color,
            0x24fbf7f4
        );
        assert_eq!(
            resolve_backdrop_plan(10240, BackdropMaterial::Mica, false, true).strategy,
            BackdropStrategy::Solid
        );
    }

    #[test]
    fn accent_failure_retries_blur_then_disables_transparency() {
        use BackdropStrategy::*;
        let p = resolve_backdrop_plan(19045, BackdropMaterial::Acrylic, false, true);
        let mut calls = Vec::new();
        let actual = p.try_accent(|state, flags, color| {
            calls.push((state, flags, color));
            state == 3
        });
        assert_eq!(actual, Win10BlurBehind);
        assert_eq!(calls, [(4, 0, 0x24fbf7f4), (3, 2, 0)]);
        calls.clear();
        let failed = p.try_accent(|s, f, c| {
            calls.push((s, f, c));
            false
        });
        assert_eq!(calls, [(4, 0, 0x24fbf7f4), (3, 2, 0), (0, 0, 0)]);
        assert_eq!(
            failed.glass(GlassScope::FullWindow, 28),
            (GlassScope::Off, 28)
        );
        let off = resolve_backdrop_plan(19045, BackdropMaterial::Acrylic, false, false);
        assert_eq!(
            off.try_accent(|s, _, _| {
                assert_eq!(s, 0);
                true
            }),
            Solid
        );
    }
    #[test]
    fn compatibility_tint_is_bounded_and_never_changes_win11_opacity() {
        use BackdropStrategy::*;
        for scope in [GlassScope::FullWindow, GlassScope::SidebarOnly] {
            for strategy in [Win10Acrylic, Win10BlurBehind] {
                assert_eq!(strategy.glass(scope, 8), (scope, 39));
                assert_eq!(strategy.glass(scope, 28), (scope, 52));
                assert_eq!(strategy.glass(scope, 90), (scope, 94));
                assert_eq!(strategy.glass(scope, 255), (scope, 100));
            }
            assert_eq!(Win11SystemBackdrop.glass(scope, 28), (scope, 28));
        }
    }
}
