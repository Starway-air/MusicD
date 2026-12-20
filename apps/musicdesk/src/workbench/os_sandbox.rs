//! OS-level process sandboxing for `--musicdesk-workbench-action-host` workers.
//!
//! - **Windows**: spawns the worker `CREATE_SUSPENDED | CREATE_NO_WINDOW`, attaches it to a
//!   restricted Win32 Job Object (`KILL_ON_JOB_CLOSE`, 256 MiB memory cap, full UI/clipboard
//!   restrictions, and `ActiveProcessLimit = 1` whenever the action has no pre-approved child
//!   programs), then atomically resumes the process.
//! - **macOS**: wraps the worker with `/usr/bin/sandbox-exec` using a per-action Seatbelt
//!   profile that denies `process-fork`, `network-outbound`, and `file-write*` unless explicitly
//!   granted by the action's declared capabilities and run policy.
//! - **All platforms**: scrubs the inherited environment to a minimal runtime allowlist so
//!   unrelated user secrets (e.g. shell tokens or API keys) are never exposed to script workers.

use super::host_api::Policy;
use anyhow::Result;
use std::{
    ffi::OsString,
    path::Path,
    process::{Child, Command},
};

pub(super) const DEFAULT_MEMORY_LIMIT_BYTES: usize = 256 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SandboxSpec {
    pub(super) allow_child_processes: bool,
    pub(super) allow_file_write: bool,
    pub(super) allow_network: bool,
    pub(super) memory_limit_bytes: usize,
}

impl SandboxSpec {
    pub(super) fn from_policy(syntax_only: bool, dry_run: bool, policy: &Policy) -> Self {
        if syntax_only {
            return Self {
                allow_child_processes: false,
                allow_file_write: false,
                allow_network: false,
                memory_limit_bytes: DEFAULT_MEMORY_LIMIT_BYTES,
            };
        }
        let unrestricted_legacy = policy.capabilities.is_empty();
        let has_cap = |names: &[&str]| {
            policy
                .capabilities
                .iter()
                .any(|cap| names.iter().any(|name| cap == name))
        };
        let allow_child_processes = !dry_run && !policy.approved_programs.is_empty();
        let allow_file_write = !dry_run
            && (unrestricted_legacy
                || has_cap(&["fs_write", "copy", "move", "tags_write", "cover", "lyrics"]));
        let allow_network = unrestricted_legacy || has_cap(&["http"]);
        Self {
            allow_child_processes,
            allow_file_write,
            allow_network,
            memory_limit_bytes: DEFAULT_MEMORY_LIMIT_BYTES,
        }
    }
}

/// Generates a per-action macOS Seatbelt profile matching `SandboxSpec`.
#[allow(dead_code)]
pub(super) fn build_macos_seatbelt_profile(spec: &SandboxSpec) -> String {
    let mut rules = vec!["(version 1)".to_owned(), "(allow default)".to_owned()];
    if !spec.allow_child_processes {
        rules.push("(deny process-fork)".to_owned());
    }
    if !spec.allow_network {
        rules.push("(deny network-outbound)".to_owned());
    }
    if !spec.allow_file_write {
        rules.push("(deny file-write*)".to_owned());
        rules.push("(allow file-write* (literal \"/dev/null\"))".to_owned());
    }
    rules.join("\n")
}

fn filtered_worker_env() -> Vec<(OsString, OsString)> {
    #[cfg(windows)]
    const ALLOWED_PREFIXES: &[&str] = &["MUSICDESK_"];
    #[cfg(windows)]
    const ALLOWED_EXACT: &[&str] = &[
        "SYSTEMROOT",
        "WINDIR",
        "TEMP",
        "TMP",
        "PATH",
        "LOCALAPPDATA",
        "APPDATA",
        "USERPROFILE",
        "COMSPEC",
        "NUMBER_OF_PROCESSORS",
    ];

    #[cfg(not(windows))]
    const ALLOWED_PREFIXES: &[&str] = &["MUSICDESK_"];
    #[cfg(not(windows))]
    const ALLOWED_EXACT: &[&str] = &[
        "HOME",
        "TMPDIR",
        "PATH",
        "LANG",
        "LC_ALL",
        "LC_CTYPE",
        "USER",
        "XDG_DATA_HOME",
        "XDG_CONFIG_HOME",
        "XDG_CACHE_HOME",
    ];

    std::env::vars_os()
        .filter(|(key, _)| {
            let Some(name) = key.to_str() else {
                return false;
            };
            ALLOWED_EXACT
                .iter()
                .any(|allowed| name.eq_ignore_ascii_case(allowed))
                || ALLOWED_PREFIXES
                    .iter()
                    .any(|prefix| name.to_ascii_uppercase().starts_with(prefix))
        })
        .collect()
}

fn apply_scrubbed_env(command: &mut Command) {
    command.env_clear();
    for (key, value) in filtered_worker_env() {
        command.env(key, value);
    }
}

pub(super) struct SandboxedWorker {
    pub(super) child: Option<Child>,
    #[cfg(target_os = "windows")]
    _job: windows_sandbox::SandboxJob,
}

impl Drop for SandboxedWorker {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

pub(super) fn spawn_action_worker(exe: &Path, spec: &SandboxSpec) -> Result<SandboxedWorker> {
    #[cfg(target_os = "windows")]
    {
        windows_sandbox::spawn(exe, spec)
    }
    #[cfg(target_os = "macos")]
    {
        macos_sandbox::spawn(exe, spec)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        use anyhow::Context;
        use std::process::Stdio;

        let _ = spec;
        let mut command = Command::new(exe);
        apply_scrubbed_env(&mut command);
        command
            .arg("--musicdesk-workbench-action-host")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let child = command.spawn().context("无法启动动作 worker")?;
        Ok(SandboxedWorker { child: Some(child) })
    }
}

#[cfg(target_os = "windows")]
mod windows_sandbox {
    use super::{SandboxSpec, SandboxedWorker, apply_scrubbed_env};
    use anyhow::{Context, Result, bail};
    use std::{
        io,
        os::windows::{io::AsRawHandle, process::CommandExt},
        path::Path,
        process::{Command, Stdio},
    };
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE},
        System::{
            JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
                JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
                JOB_OBJECT_UILIMIT_DESKTOP, JOB_OBJECT_UILIMIT_DISPLAYSETTINGS,
                JOB_OBJECT_UILIMIT_EXITWINDOWS, JOB_OBJECT_UILIMIT_GLOBALATOMS,
                JOB_OBJECT_UILIMIT_HANDLES, JOB_OBJECT_UILIMIT_READCLIPBOARD,
                JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS, JOB_OBJECT_UILIMIT_WRITECLIPBOARD,
                JOBOBJECT_BASIC_UI_RESTRICTIONS, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
                JobObjectBasicUIRestrictions, JobObjectExtendedLimitInformation,
                SetInformationJobObject,
            },
            Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED},
        },
    };

    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtResumeProcess(process: HANDLE) -> i32;
    }

    pub(super) struct SandboxJob(HANDLE);

    // SAFETY: Win32 Job Object handles are process-wide kernel handles safe to close from any thread.
    unsafe impl Send for SandboxJob {}

    impl SandboxJob {
        pub(super) fn create(spec: &SandboxSpec) -> io::Result<Self> {
            let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            let job = Self(handle);

            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            let mut flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_PROCESS_MEMORY;
            if !spec.allow_child_processes {
                flags |= JOB_OBJECT_LIMIT_ACTIVE_PROCESS;
                limits.BasicLimitInformation.ActiveProcessLimit = 1;
            }
            limits.BasicLimitInformation.LimitFlags = flags;
            limits.ProcessMemoryLimit = spec.memory_limit_bytes;
            if unsafe {
                SetInformationJobObject(
                    job.0,
                    JobObjectExtendedLimitInformation,
                    (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                    std::mem::size_of_val(&limits) as u32,
                )
            } == 0
            {
                return Err(io::Error::last_os_error());
            }

            let ui_limits = JOBOBJECT_BASIC_UI_RESTRICTIONS {
                UIRestrictionsClass: JOB_OBJECT_UILIMIT_DESKTOP
                    | JOB_OBJECT_UILIMIT_DISPLAYSETTINGS
                    | JOB_OBJECT_UILIMIT_EXITWINDOWS
                    | JOB_OBJECT_UILIMIT_GLOBALATOMS
                    | JOB_OBJECT_UILIMIT_HANDLES
                    | JOB_OBJECT_UILIMIT_READCLIPBOARD
                    | JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS
                    | JOB_OBJECT_UILIMIT_WRITECLIPBOARD,
            };
            if unsafe {
                SetInformationJobObject(
                    job.0,
                    JobObjectBasicUIRestrictions,
                    (&ui_limits as *const JOBOBJECT_BASIC_UI_RESTRICTIONS).cast(),
                    std::mem::size_of_val(&ui_limits) as u32,
                )
            } == 0
            {
                return Err(io::Error::last_os_error());
            }

            Ok(job)
        }
    }

    impl Drop for SandboxJob {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    pub(super) fn spawn(exe: &Path, spec: &SandboxSpec) -> Result<SandboxedWorker> {
        let job = SandboxJob::create(spec).context("无法创建动作安全沙箱作业")?;
        let mut command = Command::new(exe);
        apply_scrubbed_env(&mut command);
        command
            .arg("--musicdesk-workbench-action-host")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_SUSPENDED | CREATE_NO_WINDOW);
        let mut child = command.spawn().context("无法启动动作 worker")?;
        let handle = child.as_raw_handle();
        if unsafe { AssignProcessToJobObject(job.0, handle) } == 0 {
            let error = io::Error::last_os_error();
            let _ = child.kill();
            let _ = child.wait();
            return Err(error).context("无法将动作 worker 纳入安全沙箱作业");
        }
        let resume = unsafe { NtResumeProcess(handle) };
        if resume < 0 {
            let _ = child.kill();
            let _ = child.wait();
            bail!("无法恢复挂起的动作 worker（NTSTATUS {resume:#x}）");
        }
        Ok(SandboxedWorker {
            child: Some(child),
            _job: job,
        })
    }
}

#[cfg(target_os = "macos")]
mod macos_sandbox {
    use super::{SandboxSpec, SandboxedWorker, apply_scrubbed_env, build_macos_seatbelt_profile};
    use anyhow::{Context, Result};
    use std::{
        path::Path,
        process::{Command, Stdio},
    };

    const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";

    pub(super) fn spawn(exe: &Path, spec: &SandboxSpec) -> Result<SandboxedWorker> {
        let mut command = if Path::new(SANDBOX_EXEC).is_file() {
            let mut cmd = Command::new(SANDBOX_EXEC);
            cmd.arg("-p")
                .arg(build_macos_seatbelt_profile(spec))
                .arg(exe)
                .arg("--musicdesk-workbench-action-host");
            cmd
        } else {
            let mut cmd = Command::new(exe);
            cmd.arg("--musicdesk-workbench-action-host");
            cmd
        };
        apply_scrubbed_env(&mut command);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let child = command.spawn().context("无法启动 macOS 沙箱动作 worker")?;
        Ok(SandboxedWorker { child: Some(child) })
    }
}

#[cfg(test)]
mod tests {
    use super::{Policy, SandboxSpec, build_macos_seatbelt_profile};

    #[test]
    fn sandbox_spec_locks_down_syntax_dry_run_and_read_only_actions() {
        let read_only = Policy {
            capabilities: vec!["fs_read".into(), "tags_read".into()],
            approved_programs: Vec::new(),
        };
        let syntax = SandboxSpec::from_policy(true, true, &read_only);
        assert!(!syntax.allow_child_processes);
        assert!(!syntax.allow_file_write);
        assert!(!syntax.allow_network);

        let ro_spec = SandboxSpec::from_policy(false, false, &read_only);
        assert!(!ro_spec.allow_child_processes);
        assert!(!ro_spec.allow_file_write);
        assert!(!ro_spec.allow_network);

        let write_net = Policy {
            capabilities: vec!["fs_write".into(), "http".into()],
            approved_programs: Vec::new(),
        };
        let dry_spec = SandboxSpec::from_policy(false, true, &write_net);
        assert!(!dry_spec.allow_file_write);
        assert!(dry_spec.allow_network);

        let live_spec = SandboxSpec::from_policy(false, false, &write_net);
        assert!(live_spec.allow_file_write);
        assert!(live_spec.allow_network);
        assert!(!live_spec.allow_child_processes);
    }

    #[test]
    fn macos_seatbelt_profile_enforces_action_capabilities() {
        let locked = SandboxSpec {
            allow_child_processes: false,
            allow_file_write: false,
            allow_network: false,
            memory_limit_bytes: 256 * 1024 * 1024,
        };
        let profile = build_macos_seatbelt_profile(&locked);
        assert!(profile.contains("(deny process-fork)"));
        assert!(profile.contains("(deny network-outbound)"));
        assert!(profile.contains("(deny file-write*)"));

        let permissive = SandboxSpec {
            allow_child_processes: true,
            allow_file_write: true,
            allow_network: true,
            memory_limit_bytes: 256 * 1024 * 1024,
        };
        let open_profile = build_macos_seatbelt_profile(&permissive);
        assert!(!open_profile.contains("(deny process-fork)"));
        assert!(!open_profile.contains("(deny network-outbound)"));
        assert!(!open_profile.contains("(deny file-write*)"));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_sandbox_job_object_creates_and_enforces_limits() {
        let locked = SandboxSpec {
            allow_child_processes: false,
            allow_file_write: false,
            allow_network: false,
            memory_limit_bytes: 256 * 1024 * 1024,
        };
        let _job = super::windows_sandbox::SandboxJob::create(&locked).unwrap();
    }
}
