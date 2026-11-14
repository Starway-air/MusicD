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
    let result = unsafe {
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
    if result <= 32 {
        bail!("Windows 未能启动关联程序（{result}），请检查文件的默认打开方式");
    }
    Ok(())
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
                "关联程序启动失败，请检查 Windows 默认播放器"
            }
        );
    }
    Ok(())
}
pub fn open(path: &Path) -> Result<()> {
    if !path.is_file() {
        bail!("文件已被移动或删除");
    }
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

#[cfg(test)]
mod tests {
    use super::*;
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
}
