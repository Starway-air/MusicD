//! Cross-platform single-instance guard for the MusicDesk application.

use std::env;

pub struct InstanceGuard {
    handle: GuardHandle,
}

enum GuardHandle {
    Bypass,
    #[cfg(windows)]
    Windows {
        _handle: windows_sys::Win32::Foundation::HANDLE,
    },
    #[cfg(unix)]
    Unix {
        _file: std::fs::File,
    },
}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        let _ = &self.handle;
        #[cfg(windows)]
        if let GuardHandle::Windows { _handle } = &self.handle {
            // SAFETY: This handle was returned by CreateMutexW and is owned by this guard.
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(*_handle);
            }
        }
    }
}

pub fn acquire() -> Option<InstanceGuard> {
    if env_var_is_non_empty("MUSICDESK_ALLOW_MULTI_INSTANCE")
        || env_var_is_non_empty("MUSICDESK_TEST_DATA_DIR")
    {
        return Some(InstanceGuard {
            handle: GuardHandle::Bypass,
        });
    }

    #[cfg(windows)]
    {
        acquire_windows_named("Local\\MusicDesk.SingleInstance")
    }

    #[cfg(unix)]
    {
        let directories = directories::ProjectDirs::from("com", "MusicDesk", "MusicDesk")?;
        let directory = directories.data_local_dir();
        std::fs::create_dir_all(directory).ok()?;
        let path = directory.join("musicdesk.instance.lock");
        match acquire_unix_at(&path) {
            Some(guard) => Some(guard),
            None => {
                activate_existing_macos_instance();
                None
            }
        }
    }

    #[cfg(not(any(windows, unix)))]
    {
        Some(InstanceGuard {
            handle: GuardHandle::Bypass,
        })
    }
}

fn env_var_is_non_empty(name: &str) -> bool {
    env::var_os(name).is_some_and(|value| !value.is_empty())
}

#[cfg(windows)]
fn acquire_windows_named(name: &str) -> Option<InstanceGuard> {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError},
        System::Threading::CreateMutexW,
        UI::WindowsAndMessaging::{
            FindWindowW, IsIconic, SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow,
        },
    };

    let name: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: The name is NUL-terminated and valid for the duration of the call.
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    if handle.is_null() {
        return None;
    }

    // SAFETY: GetLastError is read immediately after CreateMutexW, as required by Win32.
    let already_exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    if already_exists {
        // SAFETY: The newly-created handle is owned here and must not be retained on this path.
        unsafe {
            CloseHandle(handle);
        }

        let title: Vec<u16> = "MusicDesk"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: A null class name and a valid NUL-terminated title are supported by FindWindowW.
        let window = unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) };
        if !window.is_null() {
            // SAFETY: The HWND was returned by FindWindowW and is used only with window APIs.
            unsafe {
                ShowWindow(window, SW_SHOW);
                if IsIconic(window) != 0 {
                    ShowWindow(window, SW_RESTORE);
                }
                SetForegroundWindow(window);
            }
        }
        return None;
    }

    Some(InstanceGuard {
        handle: GuardHandle::Windows { _handle: handle },
    })
}

#[cfg(unix)]
fn acquire_unix_at(path: &std::path::Path) -> Option<InstanceGuard> {
    use std::fs::OpenOptions;
    use std::os::fd::AsRawFd;

    const LOCK_EX: i32 = 2;
    const LOCK_NB: i32 = 4;

    unsafe extern "C" {
        fn flock(fd: i32, operation: i32) -> i32;
    }

    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)
        .ok()?;

    // SAFETY: The descriptor is a valid open file descriptor owned by `file`.
    if unsafe { flock(file.as_raw_fd(), LOCK_EX | LOCK_NB) } != 0 {
        return None;
    }

    Some(InstanceGuard {
        handle: GuardHandle::Unix { _file: file },
    })
}

#[cfg(target_os = "macos")]
fn activate_existing_macos_instance() {
    use std::process::{Command, Stdio};

    let _ = Command::new("/usr/bin/open")
        .args(["-a", "MusicDesk"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

#[cfg(all(unix, not(target_os = "macos")))]
fn activate_existing_macos_instance() {}

#[cfg(all(test, windows))]
mod tests {
    use super::acquire_windows_named;

    #[test]
    fn named_mutex_is_held_until_guard_drop() {
        let name = format!(
            "Local\\MusicDesk.SingleInstance.Test.{}",
            std::process::id()
        );
        let first = acquire_windows_named(&name).expect("first mutex acquisition should succeed");
        assert!(acquire_windows_named(&name).is_none());
        drop(first);
        assert!(acquire_windows_named(&name).is_some());
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::acquire_unix_at;

    #[test]
    fn file_lock_is_held_until_guard_drop() {
        let path = std::env::temp_dir().join(format!(
            "musicdesk-single-instance-test-{}.lock",
            std::process::id()
        ));
        let first = acquire_unix_at(&path).expect("first lock acquisition should succeed");
        assert!(acquire_unix_at(&path).is_none());
        drop(first);
        let third = acquire_unix_at(&path).expect("lock should be released after guard drop");
        drop(third);
        let _ = std::fs::remove_file(path);
    }
}
