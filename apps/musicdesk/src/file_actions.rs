//! Launch local files using the OS association and report launch failures.
use anyhow::{Result, bail};
use std::path::Path;
#[cfg(target_os = "windows")]
fn shell_path(path: &Path) -> Result<Vec<u16>> {
    use std::os::windows::ffi::OsStrExt;
    let absolute = std::path::absolute(path)?;
    let mut wide: Vec<u16> = absolute
        .as_os_str()
        .encode_wide()
        .map(|c| if c == 47 { 92 } else { c })
        .collect();
    // Win32 filesystem paths may have a verbatim prefix; Shell parsing expects normal DOS/UNC paths.
    if wide.starts_with(&[92, 92, 63, 92]) {
        if wide[4..].starts_with(&[85, 78, 67, 92]) {
            wide.splice(0..8, [92, 92]);
        } else {
            wide.drain(..4);
        }
    }
    wide.push(0);
    Ok(wide)
}
#[cfg(target_os = "windows")]
fn shell_open(path: &Path, parameters: Option<&str>) -> Result<()> {
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let wide = shell_path(path)?;
    let args: Vec<u16> = parameters
        .unwrap_or_default()
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let operation: Vec<u16> = "open".encode_utf16().chain(Some(0)).collect();
    let mut result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            operation.as_ptr(),
            wide.as_ptr(),
            if parameters.is_some() {
                args.as_ptr()
            } else {
                std::ptr::null()
            },
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    } as isize;
    if notepad_fallback(path, result) && path.is_file() {
        let notepad: Vec<u16> = "notepad.exe".encode_utf16().chain(Some(0)).collect();
        let quoted = quoted_shell_file(&wide);
        result = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                operation.as_ptr(),
                notepad.as_ptr(),
                quoted.as_ptr(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        } as isize;
    }
    if result <= 32 {
        bail!("Windows 未能启动关联程序（{result}），请检查文件的默认打开方式");
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn notepad_fallback(path: &Path, status: isize) -> bool {
    status <= 32
        && (status == 31
            || path
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| {
                    ["jsonl", "json", "log", "txt", "md", "lrc", "ttml"]
                        .iter()
                        .any(|kind| extension.eq_ignore_ascii_case(kind))
                }))
}

#[cfg(target_os = "windows")]
fn quoted_shell_file(path: &[u16]) -> Vec<u16> {
    let quote = u16::from(b'"');
    std::iter::once(quote)
        .chain(path.iter().copied().take_while(|unit| *unit != 0))
        .chain([quote, 0])
        .collect()
}
/// Use a PIDL rather than Explorer command-line quoting (including Unicode and spaces).
#[cfg(target_os = "windows")]
fn shell_reveal(path: &Path) -> Result<()> {
    use windows_sys::Win32::UI::Shell::{ILFree, SHOpenFolderAndSelectItems, SHParseDisplayName};
    let wide = shell_path(path)?;
    let mut pidl = std::ptr::null_mut();
    let parsed = unsafe {
        SHParseDisplayName(
            wide.as_ptr(),
            std::ptr::null_mut(),
            &mut pidl,
            0,
            std::ptr::null_mut(),
        )
    };
    if parsed < 0 || pidl.is_null() {
        bail!("无法解析文件位置（{parsed:#x}）");
    }
    let opened = unsafe { SHOpenFolderAndSelectItems(pidl, 0, std::ptr::null(), 0) };
    unsafe {
        ILFree(pidl);
    }
    if opened < 0 {
        bail!("无法在文件夹中显示文件（{opened:#x}）");
    }
    Ok(())
}
/// The shell may load third-party handlers and pump Windows messages. Keep it outside GPUI.
#[cfg(target_os = "windows")]
pub fn helper_entry() -> Option<i32> {
    let mut args = std::env::args_os().skip(1);
    let operation = args.next()?;
    let reveal = operation == "--shell-reveal";
    if !reveal && operation != "--shell-open" {
        return None;
    }
    let Some(path) = args.next() else {
        return Some(2);
    };
    unsafe {
        windows_sys::Win32::System::Com::CoInitializeEx(
            std::ptr::null(),
            windows_sys::Win32::System::Com::COINIT_APARTMENTTHREADED as u32,
        );
    }
    let result = if reveal {
        shell_reveal(Path::new(&path))
    } else {
        shell_open(Path::new(&path), None)
    };
    Some(if result.is_ok() { 0 } else { 1 })
}
#[cfg(target_os = "windows")]
fn dispatch(path: &Path, reveal: bool) -> Result<()> {
    use std::os::windows::process::CommandExt;
    let absolute = std::path::absolute(path)?;
    let mut child = std::process::Command::new(std::env::current_exe()?)
        .arg(if reveal {
            "--shell-reveal"
        } else {
            "--shell-open"
        })
        .arg(absolute)
        .creation_flags(0x08000000)
        .spawn()?;
    if !child.wait()?.success() {
        bail!(
            "{}",
            if reveal {
                "无法定位文件，请确认文件仍然存在"
            } else {
                "关联程序启动失败，请检查系统默认打开方式"
            }
        );
    }
    Ok(())
}
pub fn open(path: &Path) -> Result<()> {
    if !path.is_file() {
        bail!("文件已被移动或删除");
    }
    open_path(path)
}

pub fn open_directory(path: &Path) -> Result<()> {
    if !path.is_dir() {
        bail!("目录不存在或所选路径不是目录");
    }
    open_path(path).map_err(|_| anyhow::anyhow!("无法打开目录，请检查系统文件管理器"))
}

fn open_path(path: &Path) -> Result<()> {
    #[cfg(target_os = "windows")]
    {
        dispatch(path, false)
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::process::Command::new(if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        })
        .arg(path)
        .spawn()?;
        Ok(())
    }
}
pub fn reveal(path: &Path) -> Result<()> {
    if !path.is_file() {
        bail!("文件已被移动或删除");
    }
    #[cfg(target_os = "windows")]
    {
        dispatch(path, true)
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg("-R")
            .arg(path)
            .spawn()?;
        Ok(())
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(path.parent().unwrap_or(path))
            .spawn()?;
        Ok(())
    }
}

pub fn build_hdrop_payload(paths: &[std::path::PathBuf]) -> Result<Vec<u8>> {
    let mut wide_paths: Vec<Vec<u16>> = Vec::with_capacity(paths.len());
    for path in paths {
        if !path.exists() {
            continue;
        }
        let s = path.to_string_lossy();
        let cleaned = if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
            format!(r"\\{rest}")
        } else if let Some(rest) = s.strip_prefix(r"\\?\") {
            rest.to_owned()
        } else {
            s.replace('/', r"\")
        };
        if cleaned.is_empty() {
            continue;
        }
        let mut utf16: Vec<u16> = cleaned.encode_utf16().collect();
        utf16.push(0);
        wide_paths.push(utf16);
    }
    if wide_paths.is_empty() {
        bail!("没有可拖出的有效本地文件");
    }
    // Win32 DROPFILES header: pFiles (20), pt.x (0), pt.y (0), fNC (0), fWide (1).
    let header: [u32; 5] = [20, 0, 0, 0, 1];
    let total_units: usize = wide_paths.iter().map(Vec::len).sum::<usize>() + 1;
    let mut bytes = Vec::with_capacity(20 + total_units * 2);
    for word in header {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    for utf16 in wide_paths {
        for code in utf16 {
            bytes.extend_from_slice(&code.to_le_bytes());
        }
    }
    bytes.extend_from_slice(&0u16.to_le_bytes());
    Ok(bytes)
}

#[cfg(target_os = "windows")]
mod ole_drag {
    use anyhow::{Result, bail};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Mutex, OnceLock};
    use windows_sys::Win32::Foundation::{
        DATA_S_SAMEFORMATETC, DV_E_FORMATETC, E_NOINTERFACE, E_NOTIMPL, E_POINTER, GlobalFree,
        HWND, LPARAM, LRESULT, OLE_E_ADVISENOTSUPPORTED, S_FALSE, S_OK, WPARAM,
    };
    use windows_sys::Win32::System::Com::{
        DATADIR_GET, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL,
    };
    use windows_sys::Win32::System::Memory::{
        GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock,
    };
    use windows_sys::Win32::System::Ole::{CF_HDROP, DROPEFFECT_COPY};
    use windows_sys::Win32::UI::Shell::SHDoDragDrop;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallWindowProcW, GWLP_WNDPROC, PostMessageW, SetWindowLongPtrW, WM_APP, WM_NCDESTROY,
        WNDPROC,
    };
    use windows_sys::core::{GUID, HRESULT};

    const WM_START_OLE_DRAG: u32 = WM_APP + 0x71;
    const IID_IUNKNOWN: GUID = GUID {
        data1: 0x00000000,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };
    const IID_IDATAOBJECT: GUID = GUID {
        data1: 0x0000010E,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };
    const IID_IENUMFORMATETC: GUID = GUID {
        data1: 0x00000103,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };

    fn guid_eq(a: &GUID, b: &GUID) -> bool {
        a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
    }

    #[repr(C)]
    struct ComStgMedium {
        tymed: u32,
        h_global: *mut c_void,
        p_unk_for_release: *mut c_void,
    }

    #[repr(C)]
    struct EnumFmtVtbl {
        query_interface:
            unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        next: unsafe extern "system" fn(*mut c_void, u32, *mut FORMATETC, *mut u32) -> HRESULT,
        skip: unsafe extern "system" fn(*mut c_void, u32) -> HRESULT,
        reset: unsafe extern "system" fn(*mut c_void) -> HRESULT,
        clone: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
    }

    #[repr(C)]
    struct EnumFmtObj {
        vtbl: *const EnumFmtVtbl,
        refs: AtomicU32,
        index: AtomicU32,
    }

    static ENUM_VTBL: EnumFmtVtbl = EnumFmtVtbl {
        query_interface: enum_qi,
        add_ref: enum_add_ref,
        release: enum_release,
        next: enum_next,
        skip: enum_skip,
        reset: enum_reset,
        clone: enum_clone,
    };

    impl EnumFmtObj {
        fn into_raw_com(index: u32) -> *mut c_void {
            Box::into_raw(Box::new(Self {
                vtbl: &ENUM_VTBL,
                refs: AtomicU32::new(1),
                index: AtomicU32::new(index),
            })) as *mut c_void
        }
    }

    unsafe extern "system" fn enum_qi(
        this: *mut c_void,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> HRESULT {
        if ppv.is_null() {
            return E_POINTER;
        }
        unsafe {
            *ppv = std::ptr::null_mut();
            if riid.is_null() {
                return E_NOINTERFACE;
            }
            let iid = &*riid;
            if guid_eq(iid, &IID_IUNKNOWN) || guid_eq(iid, &IID_IENUMFORMATETC) {
                enum_add_ref(this);
                *ppv = this;
                S_OK
            } else {
                E_NOINTERFACE
            }
        }
    }

    unsafe extern "system" fn enum_add_ref(this: *mut c_void) -> u32 {
        let obj = unsafe { &*(this as *const EnumFmtObj) };
        obj.refs.fetch_add(1, Ordering::Relaxed) + 1
    }

    unsafe extern "system" fn enum_release(this: *mut c_void) -> u32 {
        let obj = unsafe { &*(this as *const EnumFmtObj) };
        let prev = obj.refs.fetch_sub(1, Ordering::Release);
        if prev == 1 {
            std::sync::atomic::fence(Ordering::Acquire);
            unsafe { drop(Box::from_raw(this as *mut EnumFmtObj)) };
        }
        prev.saturating_sub(1)
    }

    unsafe extern "system" fn enum_next(
        this: *mut c_void,
        celt: u32,
        rgelt: *mut FORMATETC,
        pcelt_fetched: *mut u32,
    ) -> HRESULT {
        if celt > 0 && rgelt.is_null() {
            return E_POINTER;
        }
        let obj = unsafe { &*(this as *const EnumFmtObj) };
        let mut fetched = 0u32;
        if celt >= 1 && obj.index.swap(1, Ordering::AcqRel) == 0 {
            unsafe {
                *rgelt = FORMATETC {
                    cfFormat: CF_HDROP,
                    ptd: std::ptr::null_mut(),
                    dwAspect: DVASPECT_CONTENT,
                    lindex: -1,
                    tymed: TYMED_HGLOBAL as u32,
                };
            }
            fetched = 1;
        }
        if !pcelt_fetched.is_null() {
            unsafe { *pcelt_fetched = fetched };
        }
        if fetched == celt { S_OK } else { S_FALSE }
    }

    unsafe extern "system" fn enum_skip(this: *mut c_void, celt: u32) -> HRESULT {
        let obj = unsafe { &*(this as *const EnumFmtObj) };
        let prev = obj.index.load(Ordering::Acquire);
        let next = prev.saturating_add(celt).min(1);
        obj.index.store(next, Ordering::Release);
        if next < 1 || prev.saturating_add(celt) <= 1 {
            S_OK
        } else {
            S_FALSE
        }
    }

    unsafe extern "system" fn enum_reset(this: *mut c_void) -> HRESULT {
        let obj = unsafe { &*(this as *const EnumFmtObj) };
        obj.index.store(0, Ordering::Release);
        S_OK
    }

    unsafe extern "system" fn enum_clone(this: *mut c_void, ppenum: *mut *mut c_void) -> HRESULT {
        if ppenum.is_null() {
            return E_POINTER;
        }
        let obj = unsafe { &*(this as *const EnumFmtObj) };
        unsafe { *ppenum = EnumFmtObj::into_raw_com(obj.index.load(Ordering::Acquire)) };
        S_OK
    }

    #[repr(C)]
    struct DataObjectVtbl {
        query_interface:
            unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        get_data:
            unsafe extern "system" fn(*mut c_void, *const FORMATETC, *mut ComStgMedium) -> HRESULT,
        get_data_here:
            unsafe extern "system" fn(*mut c_void, *const FORMATETC, *mut ComStgMedium) -> HRESULT,
        query_get_data: unsafe extern "system" fn(*mut c_void, *const FORMATETC) -> HRESULT,
        get_canonical_format_etc:
            unsafe extern "system" fn(*mut c_void, *const FORMATETC, *mut FORMATETC) -> HRESULT,
        set_data: unsafe extern "system" fn(
            *mut c_void,
            *const FORMATETC,
            *const ComStgMedium,
            i32,
        ) -> HRESULT,
        enum_format_etc: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> HRESULT,
        d_advise: unsafe extern "system" fn(
            *mut c_void,
            *const FORMATETC,
            u32,
            *mut c_void,
            *mut u32,
        ) -> HRESULT,
        d_unadvise: unsafe extern "system" fn(*mut c_void, u32) -> HRESULT,
        enum_d_advise: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
    }

    #[repr(C)]
    struct HdropDataObject {
        vtbl: *const DataObjectVtbl,
        refs: AtomicU32,
        payload: Vec<u8>,
    }

    static DATA_VTBL: DataObjectVtbl = DataObjectVtbl {
        query_interface: data_qi,
        add_ref: data_add_ref,
        release: data_release,
        get_data: data_get_data,
        get_data_here: data_get_data_here,
        query_get_data: data_query_get_data,
        get_canonical_format_etc: data_get_canonical,
        set_data: data_set_data,
        enum_format_etc: data_enum_format_etc,
        d_advise: data_d_advise,
        d_unadvise: data_d_unadvise,
        enum_d_advise: data_enum_d_advise,
    };

    fn is_hdrop_format(fmt: &FORMATETC) -> bool {
        fmt.cfFormat == CF_HDROP
            && fmt.dwAspect == DVASPECT_CONTENT
            && (fmt.tymed & TYMED_HGLOBAL as u32) != 0
    }

    unsafe extern "system" fn data_qi(
        this: *mut c_void,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> HRESULT {
        if ppv.is_null() {
            return E_POINTER;
        }
        unsafe {
            *ppv = std::ptr::null_mut();
            if riid.is_null() {
                return E_NOINTERFACE;
            }
            let iid = &*riid;
            if guid_eq(iid, &IID_IUNKNOWN) || guid_eq(iid, &IID_IDATAOBJECT) {
                data_add_ref(this);
                *ppv = this;
                S_OK
            } else {
                E_NOINTERFACE
            }
        }
    }

    unsafe extern "system" fn data_add_ref(this: *mut c_void) -> u32 {
        let obj = unsafe { &*(this as *const HdropDataObject) };
        obj.refs.fetch_add(1, Ordering::Relaxed) + 1
    }

    unsafe extern "system" fn data_release(this: *mut c_void) -> u32 {
        let obj = unsafe { &*(this as *const HdropDataObject) };
        let prev = obj.refs.fetch_sub(1, Ordering::Release);
        if prev == 1 {
            std::sync::atomic::fence(Ordering::Acquire);
            unsafe { drop(Box::from_raw(this as *mut HdropDataObject)) };
        }
        prev.saturating_sub(1)
    }

    unsafe extern "system" fn data_get_data(
        this: *mut c_void,
        fmt: *const FORMATETC,
        medium: *mut ComStgMedium,
    ) -> HRESULT {
        if fmt.is_null() || medium.is_null() {
            return E_POINTER;
        }
        let fmt_ref = unsafe { &*fmt };
        if !is_hdrop_format(fmt_ref) {
            return DV_E_FORMATETC;
        }
        let obj = unsafe { &*(this as *const HdropDataObject) };
        let hmem = unsafe { GlobalAlloc(GMEM_MOVEABLE, obj.payload.len()) };
        if hmem.is_null() {
            return DV_E_FORMATETC;
        }
        let ptr = unsafe { GlobalLock(hmem) } as *mut u8;
        if ptr.is_null() {
            unsafe { GlobalFree(hmem) };
            return DV_E_FORMATETC;
        }
        unsafe {
            std::ptr::copy_nonoverlapping(obj.payload.as_ptr(), ptr, obj.payload.len());
            GlobalUnlock(hmem);
            *medium = ComStgMedium {
                tymed: TYMED_HGLOBAL as u32,
                h_global: hmem,
                p_unk_for_release: std::ptr::null_mut(),
            };
        }
        S_OK
    }

    unsafe extern "system" fn data_get_data_here(
        _: *mut c_void,
        _: *const FORMATETC,
        _: *mut ComStgMedium,
    ) -> HRESULT {
        E_NOTIMPL
    }

    unsafe extern "system" fn data_query_get_data(
        _: *mut c_void,
        fmt: *const FORMATETC,
    ) -> HRESULT {
        if fmt.is_null() {
            return E_POINTER;
        }
        if is_hdrop_format(unsafe { &*fmt }) {
            S_OK
        } else {
            DV_E_FORMATETC
        }
    }

    unsafe extern "system" fn data_get_canonical(
        _: *mut c_void,
        fmt_in: *const FORMATETC,
        fmt_out: *mut FORMATETC,
    ) -> HRESULT {
        if !fmt_in.is_null() && !fmt_out.is_null() {
            unsafe {
                *fmt_out = *fmt_in;
                (*fmt_out).ptd = std::ptr::null_mut();
            }
        }
        DATA_S_SAMEFORMATETC
    }

    unsafe extern "system" fn data_set_data(
        _: *mut c_void,
        _: *const FORMATETC,
        _: *const ComStgMedium,
        _: i32,
    ) -> HRESULT {
        E_NOTIMPL
    }

    unsafe extern "system" fn data_enum_format_etc(
        _: *mut c_void,
        direction: u32,
        ppenum: *mut *mut c_void,
    ) -> HRESULT {
        if ppenum.is_null() {
            return E_POINTER;
        }
        if direction == DATADIR_GET as u32 {
            unsafe { *ppenum = EnumFmtObj::into_raw_com(0) };
            S_OK
        } else {
            E_NOTIMPL
        }
    }

    unsafe extern "system" fn data_d_advise(
        _: *mut c_void,
        _: *const FORMATETC,
        _: u32,
        _: *mut c_void,
        _: *mut u32,
    ) -> HRESULT {
        OLE_E_ADVISENOTSUPPORTED
    }

    unsafe extern "system" fn data_d_unadvise(_: *mut c_void, _: u32) -> HRESULT {
        OLE_E_ADVISENOTSUPPORTED
    }

    unsafe extern "system" fn data_enum_d_advise(_: *mut c_void, _: *mut *mut c_void) -> HRESULT {
        OLE_E_ADVISENOTSUPPORTED
    }

    static ORIG_PROCS: OnceLock<Mutex<HashMap<isize, isize>>> = OnceLock::new();
    static PENDING_PATHS: OnceLock<Mutex<Vec<PathBuf>>> = OnceLock::new();

    unsafe extern "system" fn subclass_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let key = hwnd as isize;
        if msg == WM_START_OLE_DRAG {
            let paths = PENDING_PATHS
                .get_or_init(Default::default)
                .lock()
                .map(|mut guard| std::mem::take(&mut *guard))
                .unwrap_or_default();
            if let Ok(payload) = super::build_hdrop_payload(&paths) {
                let obj = Box::into_raw(Box::new(HdropDataObject {
                    vtbl: &DATA_VTBL,
                    refs: AtomicU32::new(1),
                    payload,
                })) as *mut c_void;
                let mut effect = 0u32;
                let _ = unsafe {
                    SHDoDragDrop(
                        hwnd,
                        obj,
                        std::ptr::null_mut(),
                        DROPEFFECT_COPY,
                        &mut effect,
                    )
                };
                unsafe { data_release(obj) };
            }
            return 0;
        }
        let orig = ORIG_PROCS
            .get_or_init(Default::default)
            .lock()
            .ok()
            .and_then(|mut map| {
                if msg == WM_NCDESTROY {
                    map.remove(&key)
                } else {
                    map.get(&key).copied()
                }
            });
        if let Some(orig_fn) = orig.filter(|&p| p != 0) {
            let wnd_proc: WNDPROC = unsafe { std::mem::transmute(orig_fn) };
            unsafe { CallWindowProcW(wnd_proc, hwnd, msg, wparam, lparam) }
        } else {
            0
        }
    }

    pub fn start_external_drag(window: &gpui::Window, paths: &[std::path::PathBuf]) -> Result<()> {
        if paths.is_empty() {
            bail!("没有可拖出的文件");
        }
        let hwnd: HWND = match HasWindowHandle::window_handle(window) {
            Ok(handle) => match handle.as_raw() {
                RawWindowHandle::Win32(win32) => win32.hwnd.get() as HWND,
                _ => bail!("非 Windows 窗口"),
            },
            Err(_) => bail!("无法获取窗口句柄"),
        };
        let key = hwnd as isize;
        {
            let mut map = ORIG_PROCS
                .get_or_init(Default::default)
                .lock()
                .map_err(|_| anyhow::anyhow!("OLE 拖放锁异常"))?;
            if let std::collections::hash_map::Entry::Vacant(slot) = map.entry(key) {
                let proc_ptr = subclass_proc as *const () as isize;
                let prev = unsafe { SetWindowLongPtrW(hwnd, GWLP_WNDPROC, proc_ptr) };
                if prev != 0 {
                    slot.insert(prev);
                }
            }
        }
        if let Ok(mut pending) = PENDING_PATHS.get_or_init(Default::default).lock() {
            *pending = paths.to_vec();
        }
        unsafe {
            PostMessageW(hwnd, WM_START_OLE_DRAG, 0, 0);
        }
        Ok(())
    }
}

pub fn start_external_drag(window: &gpui::Window, paths: &[std::path::PathBuf]) -> Result<()> {
    #[cfg(target_os = "windows")]
    {
        ole_drag::start_external_drag(window, paths)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (window, paths);
        bail!("当前平台暂不支持外部拖出")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(target_os = "windows")]
    #[test]
    fn notepad_handles_unassociated_and_common_text_files() {
        assert!(notepad_fallback(Path::new("run.JSONL"), 5));
        assert!(notepad_fallback(Path::new("run.custom"), 31));
        assert!(!notepad_fallback(Path::new("song.mp3"), 5));
        assert!(!notepad_fallback(Path::new("run.JSONL"), 33));
        let path = shell_path(Path::new(r"C:\日志 文件\运行.jsonl")).unwrap();
        let quoted = quoted_shell_file(&path);
        assert_eq!(quoted.last(), Some(&0));
        assert_eq!(
            String::from_utf16(&quoted[..quoted.len() - 1]).unwrap(),
            "\"C:\\日志 文件\\运行.jsonl\""
        );
    }
    #[test]
    fn open_directory_rejects_missing_paths_and_files() {
        let file = std::env::current_exe().unwrap();
        for path in [&file, &file.join("missing-directory")] {
            assert!(
                open_directory(path)
                    .unwrap_err()
                    .to_string()
                    .contains("不是目录")
            );
        }
    }
    #[cfg(target_os = "windows")]
    #[test]
    fn shell_paths_normalize_separators_and_verbatim_prefixes_without_losing_unicode() {
        let decode = |path: &str| {
            let wide = shell_path(Path::new(path)).unwrap();
            assert_eq!(wide.last(), Some(&0));
            String::from_utf16(&wide[..wide.len() - 1]).unwrap()
        };
        assert_eq!(decode("C:/音乐/song name.mp3"), r"C:\音乐\song name.mp3");
        assert_eq!(
            decode(r"\\?\C:\音乐\song name.mp3"),
            r"C:\音乐\song name.mp3"
        );
        assert_eq!(
            decode(r"\\?\UNC\server\share\song.mp3"),
            r"\\server\share\song.mp3"
        );
    }
    #[test]
    fn missing_files_report_an_error_instead_of_dispatching_to_the_shell() {
        let path = std::env::temp_dir().join(format!(
            "musicdesk-missing-{}-{}.mp3",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        assert!(
            open(&path)
                .unwrap_err()
                .to_string()
                .contains("文件已被移动或删除")
        );
        assert!(
            reveal(&path)
                .unwrap_err()
                .to_string()
                .contains("文件已被移动或删除")
        );
    }

    #[test]
    fn hdrop_payload_encodes_existing_unicode_paths_and_terminates_double_null() {
        let dir = std::env::temp_dir().join(format!("musicdesk-hdrop-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let a = dir.join("晴天.flac");
        let b = dir.join("Demo.mp3");
        std::fs::write(&a, b"").unwrap();
        std::fs::write(&b, b"").unwrap();

        let bytes = build_hdrop_payload(&[a.clone(), b.clone()]).unwrap();
        assert_eq!(u32::from_le_bytes(bytes[0..4].try_into().unwrap()), 20);
        assert_eq!(u32::from_le_bytes(bytes[16..20].try_into().unwrap()), 1);
        let (pairs, rem) = bytes[20..].as_chunks::<2>();
        assert!(rem.is_empty());
        let u16s: Vec<u16> = pairs.iter().map(|c| u16::from_le_bytes(*c)).collect();
        assert_eq!(u16s.last(), Some(&0));
        let decoded = String::from_utf16(&u16s[..u16s.len() - 1]).unwrap();
        let parts: Vec<&str> = decoded.split('\0').collect();
        assert!(parts.len() >= 3);
        assert!(parts[0].ends_with("晴天.flac"));
        assert!(parts[1].ends_with("Demo.mp3"));
        assert_eq!(parts[2], "");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
