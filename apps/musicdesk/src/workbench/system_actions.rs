use super::{
    ActionImplementation, WorkflowStep, run_plan::RunProgress, substitute_references_deep,
};
use anyhow::{Context, Result, bail};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum SystemAction {
    Program {
        program: PathBuf,
        args: Vec<String>,
        working_dir: PathBuf,
        timeout: u64,
    },
    Power {
        mode: PowerMode,
        delay: u64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum PowerMode {
    Shutdown,
    Reboot,
    Sleep,
    Logoff,
}

impl PowerMode {
    fn label(self) -> &'static str {
        match self {
            Self::Shutdown => "关机",
            Self::Reboot => "重启",
            Self::Sleep => "睡眠",
            Self::Logoff => "注销",
        }
    }
}

pub(super) const PROGRAM_TIMEOUT_MAX: u64 = 300;

pub(super) fn prepare_script_program(
    program: &Value,
    args: Option<&Value>,
    options: Option<&Value>,
) -> Result<SystemAction> {
    let mut parameters = Map::new();
    parameters.insert("program".into(), program.clone());
    if let Some(args) = args {
        parameters.insert("args".into(), args.clone());
    }
    if let Some(options) = options {
        for (key, value) in options.as_object().context("options 必须是对象")? {
            if !matches!(key.as_str(), "working_dir" | "timeout_seconds") {
                bail!("未知进程选项：{key}");
            }
            parameters.insert(key.clone(), value.clone());
        }
    }
    prepare(
        &ActionImplementation::RunProgram,
        &WorkflowStep {
            parameters,
            ..Default::default()
        },
        &Map::new(),
    )
}

pub(super) fn prepare(
    implementation: &ActionImplementation,
    step: &WorkflowStep,
    inputs: &Map<String, Value>,
) -> Result<SystemAction> {
    let params = &step.parameters;
    let expand = |text: &str| -> Result<String> {
        let expanded = substitute_references_deep(text, params, inputs)?;
        if expanded.contains('\0') {
            bail!("参数不能包含 NUL 字符");
        }
        Ok(expanded)
    };
    let text = |id: &str| -> Result<Option<String>> {
        params
            .get(id)
            .map(|value| expand(value.as_str().with_context(|| format!("{id} 必须是文本"))?))
            .transpose()
    };
    match implementation {
        ActionImplementation::RunProgram => {
            let program = text("program")?.context("请填写程序路径或命令")?;
            let working_dir = match text("working_dir")? {
                Some(directory) if !directory.trim().is_empty() => PathBuf::from(directory),
                _ => std::env::current_dir().context("无法确定默认工作目录")?,
            };
            let working_dir = working_dir
                .canonicalize()
                .context("工作目录不存在或不可访问")?;
            if !working_dir.is_dir() {
                bail!("工作路径必须是目录");
            }
            let args = match params.get("args") {
                None => Vec::new(),
                Some(Value::String(text)) => split_args(text)?
                    .iter()
                    .map(|arg| expand(arg))
                    .collect::<Result<_>>()?,
                Some(Value::Array(items)) => items
                    .iter()
                    .map(|arg| expand(arg.as_str().context("参数数组必须只包含字符串")?))
                    .collect::<Result<_>>()?,
                _ => bail!("args 必须是文本或字符串数组"),
            };
            if args.len() > 256
                || args
                    .iter()
                    .map(|arg| arg.encode_utf16().count())
                    .sum::<usize>()
                    > 24_000
            {
                bail!("外部程序参数过长（最多 256 项，合计 24000 个 UTF-16 单元）");
            }
            let timeout = seconds(params, "timeout_seconds", 30, 1, PROGRAM_TIMEOUT_MAX)?;
            Ok(SystemAction::Program {
                program: resolve_program(&program, &working_dir)?,
                args,
                working_dir,
                timeout,
            })
        }
        ActionImplementation::PowerOperation => {
            let mode = match text("mode")?.as_deref().unwrap_or("shutdown") {
                "shutdown" => PowerMode::Shutdown,
                "reboot" => PowerMode::Reboot,
                "sleep" => PowerMode::Sleep,
                "logoff" => PowerMode::Logoff,
                _ => bail!("未知的系统电源操作"),
            };
            Ok(SystemAction::Power {
                mode,
                delay: seconds(params, "delay_seconds", 60, 10, 86_400)?,
            })
        }
        _ => bail!("该动作不是系统动作"),
    }
}

fn seconds(params: &Map<String, Value>, id: &str, default: u64, min: u64, max: u64) -> Result<u64> {
    let Some(value) = params.get(id) else {
        return Ok(default);
    };
    if let Some(seconds) = value
        .as_u64()
        .filter(|seconds| (min..=max).contains(seconds))
    {
        return Ok(seconds);
    }
    if let Some(seconds) = value
        .as_f64()
        .filter(|seconds| seconds.fract() == 0. && *seconds >= min as f64 && *seconds <= max as f64)
    {
        return Ok(seconds as u64);
    }
    bail!("{id} 必须是 {min} 到 {max} 的整数（秒）");
}

fn split_args(text: &str) -> Result<Vec<String>> {
    let mut chars = text.chars().peekable();
    let mut args = Vec::new();
    while let Some(first) = chars.peek() {
        if first.is_whitespace() {
            chars.next();
            continue;
        }
        let mut arg = String::new();
        let mut quoted = false;
        while let Some(&character) = chars.peek() {
            if !quoted && character.is_whitespace() {
                break;
            }
            let mut slashes = 0;
            while chars.peek() == Some(&'\\') {
                chars.next();
                slashes += 1;
            }
            if chars.peek() == Some(&'"') {
                chars.next();
                arg.extend(std::iter::repeat_n('\\', slashes / 2));
                if slashes % 2 == 1 {
                    arg.push('"');
                } else {
                    quoted = !quoted;
                }
            } else if slashes != 0 {
                arg.extend(std::iter::repeat_n('\\', slashes));
            } else {
                chars.next();
                arg.push(character);
            }
        }
        if quoted {
            bail!("参数文本存在未闭合的双引号");
        }
        args.push(arg);
    }
    Ok(args)
}

fn resolve_program(text: &str, working_dir: &Path) -> Result<PathBuf> {
    let path = Path::new(text.trim());
    if path.as_os_str().is_empty() {
        bail!("请填写程序路径或命令");
    }
    let candidates =
        if path.components().count() > 1 || path.is_absolute() || text.contains(['/', '\\']) {
            vec![working_dir.join(path)]
        } else {
            std::env::var_os("PATH")
                .map(|paths| {
                    std::env::split_paths(&paths)
                        .filter(|dir| dir.is_absolute())
                        .map(|dir| dir.join(path))
                        .collect()
                })
                .unwrap_or_default()
        };
    for mut candidate in candidates {
        if cfg!(windows) && candidate.extension().is_none() {
            candidate.set_extension("exe");
        }
        if let Ok(resolved) = candidate.canonicalize()
            && resolved.is_file()
            && (!cfg!(windows)
                || resolved.extension().is_some_and(|ext| {
                    ext.eq_ignore_ascii_case("exe") || ext.eq_ignore_ascii_case("com")
                }))
        {
            return Ok(resolved);
        }
    }
    bail!("找不到可执行程序：{}", path.display());
}

impl SystemAction {
    pub(super) fn preview(&self) -> String {
        match self {
            Self::Program {
                program,
                args,
                working_dir,
                timeout,
            } => format!(
                "程序：{}\n参数：{}\n工作目录：{}\n超时：{timeout} 秒",
                program.display(),
                serde_json::to_string(args).unwrap_or_default(),
                working_dir.display()
            ),
            Self::Power { mode, delay } => {
                let behavior = match mode {
                    PowerMode::Shutdown | PowerMode::Reboot => {
                        "Windows 将安排倒计时，可能强制关闭应用。倒计时内可用 shutdown /a 取消。"
                    }
                    PowerMode::Sleep | PowerMode::Logoff => "应用内倒计时期间可点击「取消执行」。",
                };
                format!("{} · 延时 {delay} 秒\n{behavior}", mode.label())
            }
        }
    }

    pub(super) fn path(&self) -> &Path {
        match self {
            Self::Program { program, .. } => program,
            Self::Power { .. } => Path::new(""),
        }
    }

    pub(super) fn execute(&self, progress: &RunProgress) -> Result<SystemOutput> {
        #[cfg(windows)]
        {
            windows::execute(self, progress)
        }
        #[cfg(not(windows))]
        {
            let _ = progress;
            bail!("系统动作目前仅支持 Windows")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ActionImplementation, PowerMode, SystemAction, WorkflowStep, prepare, split_args};
    use serde_json::{Map, Value, json};

    fn step(parameters: Value) -> WorkflowStep {
        WorkflowStep {
            parameters: parameters.as_object().unwrap().clone(),
            ..Default::default()
        }
    }

    #[test]
    fn program_preview_validates_args_timeout_and_working_directory() {
        let executable = std::env::current_exe().unwrap();
        let directory = executable.parent().unwrap();
        let inputs = json!({"phrase":"two words"}).as_object().unwrap().clone();
        let action = prepare(
            &ActionImplementation::RunProgram,
            &step(json!({
                "program": executable, "working_dir": directory, "args": ["{input:phrase}", ""],
            })),
            &inputs,
        )
        .unwrap();
        assert!(
            matches!(&action, SystemAction::Program { args, timeout: 30, .. } if args == &["two words", ""])
        );
        assert!(action.preview().contains("超时：30 秒"));
        assert_eq!(
            split_args(r#"--value "two words" "" C:\Music"#).unwrap(),
            ["--value", "two words", "", r"C:\Music"]
        );
        for invalid in [
            json!({"args": [false]}),
            json!({"args":"\"unterminated"}),
            json!({"timeout_seconds":301}),
            json!({"timeout_seconds":1.5}),
            json!({"working_dir": executable}),
        ] {
            let mut invalid = step(invalid);
            invalid
                .parameters
                .insert("program".into(), json!(executable));
            assert!(prepare(&ActionImplementation::RunProgram, &invalid, &inputs).is_err());
        }
    }

    #[test]
    fn power_modes_use_a_cancellable_delay_in_the_preview() {
        let config = prepare(
            &ActionImplementation::PowerOperation,
            &step(json!({})),
            &Map::new(),
        )
        .unwrap();
        assert_eq!(
            config,
            SystemAction::Power {
                mode: PowerMode::Shutdown,
                delay: 60
            }
        );
        assert!(config.preview().contains("shutdown /a"));
        for mode in ["sleep", "logoff"] {
            let config = prepare(
                &ActionImplementation::PowerOperation,
                &step(json!({"mode": mode, "delay_seconds":10})),
                &Map::new(),
            )
            .unwrap();
            assert!(config.preview().contains("取消执行"));
        }
        for invalid in [
            json!({"mode":"hibernate"}),
            json!({"delay_seconds":9}),
            json!({"delay_seconds":10.5}),
        ] {
            assert!(
                prepare(
                    &ActionImplementation::PowerOperation,
                    &step(invalid),
                    &Map::new()
                )
                .is_err()
            );
        }
    }
}

#[derive(Debug)]
pub(super) struct SystemOutput {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
    pub message: String,
}

#[cfg(windows)]
mod windows {
    use super::{PowerMode, RunProgress, SystemAction, SystemOutput};
    use anyhow::{Context, Result, bail};
    use std::{
        io::{self, Read},
        os::windows::{io::AsRawHandle, process::CommandExt},
        path::PathBuf,
        process::{Command, Stdio},
        thread,
        time::{Duration, Instant},
    };
    use windows_sys::Win32::{
        Foundation::{CloseHandle, GetLastError, HANDLE, LUID},
        Security::{
            AdjustTokenPrivileges, ImpersonateSelf, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW,
            RevertToSelf, SE_PRIVILEGE_ENABLED, SE_SHUTDOWN_NAME, SecurityImpersonation,
            TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES,
        },
        System::{
            JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
                JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
                SetInformationJobObject,
            },
            Power::SetSuspendState,
            Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED, GetCurrentThread, OpenThreadToken},
        },
    };

    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtResumeProcess(process: HANDLE) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetSystemDirectoryW(buffer: *mut u16, size: u32) -> u32;
    }

    struct Job(HANDLE);

    impl Job {
        fn new() -> io::Result<Self> {
            let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            let job = Self(handle);
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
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
            Ok(job)
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    fn capture(mut pipe: impl Read) -> io::Result<String> {
        const LIMIT: usize = 64 * 1024;
        let mut data = Vec::new();
        let mut buffer = [0; 4096];
        let mut truncated = false;
        loop {
            let read = pipe.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            let retained = read.min(LIMIT - data.len());
            truncated |= read > retained;
            data.extend_from_slice(&buffer[..retained]);
        }
        let mut text = String::from_utf8_lossy(&data).into_owned();
        if truncated {
            text.push_str("\n[输出超过 64 KiB，已截断]");
        }
        Ok(text)
    }

    fn run(command: &mut Command, timeout: u64, progress: &RunProgress) -> Result<SystemOutput> {
        if progress.is_cancelled() {
            bail!("任务已取消");
        }
        let job = Job::new().context("无法创建进程清理作业")?;
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_SUSPENDED | CREATE_NO_WINDOW)
            .spawn()
            .context("启动进程失败")?;
        let handle = child.as_raw_handle();
        if unsafe { AssignProcessToJobObject(job.0, handle) } == 0 {
            let error = io::Error::last_os_error();
            let _ = child.kill();
            let _ = child.wait();
            return Err(error).context("无法约束进程树");
        }
        let stdout = child.stdout.take().context("无法读取进程标准输出")?;
        let stderr = child.stderr.take().context("无法读取进程标准错误")?;
        let resume = unsafe { NtResumeProcess(handle) };
        if resume < 0 {
            bail!("无法恢复挂起的进程（NTSTATUS {resume:#x}）");
        }
        let stdout = thread::spawn(move || capture(stdout));
        let stderr = thread::spawn(move || capture(stderr));
        let deadline = Instant::now() + Duration::from_secs(timeout);
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break Some(status);
            }
            if progress.is_cancelled() || Instant::now() >= deadline {
                break None;
            }
            thread::sleep(Duration::from_millis(25));
        };
        drop(job);
        let reaped = child.wait().context("无法回收外部进程")?;
        let stdout = stdout
            .join()
            .map_err(|_| anyhow::anyhow!("标准输出读取失败"))??;
        let stderr = stderr
            .join()
            .map_err(|_| anyhow::anyhow!("标准错误读取失败"))??;
        let message = if status.is_some() {
            "外部进程已退出".into()
        } else if progress.is_cancelled() {
            "已取消并终止进程树".into()
        } else {
            format!("超过 {timeout} 秒，已终止进程树")
        };
        Ok(SystemOutput {
            exit_code: if status.is_some() {
                reaped.code().unwrap_or(-1)
            } else {
                -1
            },
            stdout,
            stderr,
            message,
        })
    }

    fn shutdown_exe() -> Result<PathBuf> {
        use std::os::windows::ffi::OsStringExt;
        let mut buffer = vec![0u16; 32_768];
        let length =
            unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
        if length == 0 || length >= buffer.len() {
            return Err(io::Error::last_os_error()).context("无法定位 Windows 系统目录");
        }
        Ok(PathBuf::from(std::ffi::OsString::from_wide(&buffer[..length])).join("shutdown.exe"))
    }

    fn request_sleep() -> Result<()> {
        thread::spawn(|| {
            struct Impersonation;
            impl Drop for Impersonation {
                fn drop(&mut self) {
                    unsafe {
                        RevertToSelf();
                    }
                }
            }

            if unsafe { ImpersonateSelf(SecurityImpersonation) } == 0 {
                return Err(io::Error::last_os_error()).context("无法创建睡眠请求的线程令牌");
            }
            let _impersonation = Impersonation;
            let mut token = std::ptr::null_mut();
            if unsafe {
                OpenThreadToken(GetCurrentThread(), TOKEN_ADJUST_PRIVILEGES, 1, &mut token)
            } == 0
            {
                return Err(io::Error::last_os_error()).context("无法打开睡眠请求的线程令牌");
            }
            let mut luid = LUID::default();
            let result = (|| -> Result<()> {
                if unsafe { LookupPrivilegeValueW(std::ptr::null(), SE_SHUTDOWN_NAME, &mut luid) }
                    == 0
                {
                    return Err(io::Error::last_os_error()).context("无法查询系统电源权限");
                }
                let privileges = TOKEN_PRIVILEGES {
                    PrivilegeCount: 1,
                    Privileges: [LUID_AND_ATTRIBUTES {
                        Luid: luid,
                        Attributes: SE_PRIVILEGE_ENABLED,
                    }],
                };
                let adjusted = unsafe {
                    AdjustTokenPrivileges(
                        token,
                        0,
                        &privileges,
                        0,
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                    )
                };
                if adjusted == 0 || unsafe { GetLastError() } != 0 {
                    return Err(io::Error::last_os_error())
                        .context("Windows 账户无法启用系统电源权限");
                }
                Ok(())
            })();
            unsafe {
                CloseHandle(token);
            }
            result?;
            if !unsafe { SetSuspendState(false, false, false) } {
                return Err(io::Error::last_os_error()).context("Windows 睡眠请求失败");
            }
            Ok(())
        })
        .join()
        .map_err(|_| anyhow::anyhow!("Windows 睡眠请求线程异常"))?
    }

    pub(super) fn execute(action: &SystemAction, progress: &RunProgress) -> Result<SystemOutput> {
        match action {
            SystemAction::Program {
                program,
                args,
                working_dir,
                timeout,
            } => run(
                Command::new(program).args(args).current_dir(working_dir),
                *timeout,
                progress,
            ),
            SystemAction::Power { mode, delay } => {
                if matches!(mode, PowerMode::Sleep | PowerMode::Logoff) {
                    let deadline = Instant::now() + Duration::from_secs(*delay);
                    loop {
                        if progress.is_cancelled() {
                            bail!("已取消{}", mode.label());
                        }
                        let remaining = deadline.saturating_duration_since(Instant::now());
                        if remaining.is_zero() {
                            break;
                        }
                        progress.set_stage(format!(
                            "{}倒计时 · {} 秒",
                            mode.label(),
                            remaining.as_secs() + 1
                        ));
                        thread::sleep(remaining.min(Duration::from_millis(100)));
                    }
                }
                if progress.is_cancelled() {
                    bail!("已取消{}", mode.label());
                }
                if *mode == PowerMode::Sleep {
                    request_sleep()?;
                    return Ok(SystemOutput {
                        exit_code: 0,
                        stdout: String::new(),
                        stderr: String::new(),
                        message: "已从系统睡眠返回".into(),
                    });
                }
                let mut command = Command::new(shutdown_exe()?);
                if *mode == PowerMode::Logoff {
                    command.arg("/l");
                } else {
                    command
                        .arg(if *mode == PowerMode::Shutdown {
                            "/s"
                        } else {
                            "/r"
                        })
                        .args(["/t", &delay.to_string()]);
                }
                let mut output = run(&mut command, 30, progress)?;
                if output.exit_code == 0 {
                    output.message = if *mode == PowerMode::Logoff {
                        "已请求注销".into()
                    } else {
                        format!("已安排{}，{delay} 秒内可用 shutdown /a 取消", mode.label())
                    };
                }
                Ok(output)
            }
        }
    }
}
