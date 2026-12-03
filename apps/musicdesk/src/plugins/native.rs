use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    ffi::{CString, c_char, c_void},
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    path::Path,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

pub const EXPECTED_ABI_VERSION: u32 = 1;
pub const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NativePluginTransport {
    DynamicLibrary,
    StdioExecutable,
}

type AbiVersionFn = unsafe extern "C" fn() -> u32;
type ManifestJsonFn = unsafe extern "C" fn() -> *mut c_char;
type InvokeJsonFn = unsafe extern "C" fn(*const c_char) -> *mut c_char;
type FreeStringFn = unsafe extern "C" fn(*mut c_char);

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryW(filename: *const u16) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
    fn FreeLibrary(module: *mut c_void) -> i32;
}

#[cfg(unix)]
#[cfg_attr(target_os = "linux", link(name = "dl"))]
unsafe extern "C" {
    fn dlopen(filename: *const c_char, flags: i32) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlclose(handle: *mut c_void) -> i32;
}

pub fn detect_transport(path: &Path) -> Result<NativePluginTransport> {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default();
    if ["dll", "dylib", "so"]
        .iter()
        .any(|known| extension.eq_ignore_ascii_case(known))
    {
        ensure!(path.is_file(), "动态库不是常规文件");
        return Ok(NativePluginTransport::DynamicLibrary);
    }

    let metadata = fs::metadata(path).context("插件文件不存在或无法读取")?;
    ensure!(metadata.is_file(), "插件不是常规文件");

    #[cfg(windows)]
    {
        ensure!(
            ["exe", "bat", "cmd"]
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known)),
            "Windows 插件必须是 .exe、.bat 或 .cmd 文件"
        );
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        ensure!(
            metadata.permissions().mode() & 0o111 != 0,
            "插件文件没有执行权限"
        );
    }

    #[cfg(not(any(windows, unix)))]
    bail!("当前平台不支持独立可执行插件");

    Ok(NativePluginTransport::StdioExecutable)
}

pub fn invoke_dynamic_library(lib_path: &Path, request_json: &str) -> Result<Value> {
    let request = CString::new(request_json).context("插件请求包含 NUL 字节")?;
    let (_library, symbols) = load_library(lib_path)?;
    // SAFETY: The symbol is resolved from the loaded library using the declared C ABI.
    let abi_version = unsafe { (symbols.abi_version)() };
    ensure!(
        abi_version == EXPECTED_ABI_VERSION,
        "插件 ABI 版本不兼容：期望 {EXPECTED_ABI_VERSION}，实际 {abi_version}"
    );
    // SAFETY: The symbol is resolved from the loaded library using the declared C ABI.
    let response = unsafe { (symbols.invoke_json)(request.as_ptr()) };
    copy_and_free_foreign_string(response, symbols.free_string)
        .and_then(|bytes| parse_plugin_response(&bytes))
        .with_context(|| format!("调用动态插件失败：{}", lib_path.display()))
}

pub fn inspect_dynamic_library(lib_path: &Path) -> Result<Value> {
    let (_library, symbols) = load_library(lib_path)?;
    // SAFETY: The symbol is resolved from the loaded library using the declared C ABI.
    let abi_version = unsafe { (symbols.abi_version)() };
    ensure!(
        abi_version == EXPECTED_ABI_VERSION,
        "插件 ABI 版本不兼容：期望 {EXPECTED_ABI_VERSION}，实际 {abi_version}"
    );
    // SAFETY: The symbol is resolved from the loaded library using the declared C ABI.
    let manifest = unsafe { (symbols.manifest_json)() };
    let bytes = copy_and_free_foreign_string(manifest, symbols.free_string)?;
    serde_json::from_slice(&bytes).context("插件 manifest 不是有效 JSON")
}

pub fn invoke_stdio_executable(
    exe_path: &Path,
    request_json: &str,
    timeout: Duration,
) -> Result<Value> {
    ensure!(
        !request_json
            .chars()
            .any(|character| matches!(character, '\n' | '\r')),
        "插件请求必须是单行 JSON"
    );
    let _: Value = serde_json::from_str(request_json).context("插件请求不是有效 JSON")?;

    #[cfg(windows)]
    let mut command = {
        let extension = exe_path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or_default();
        if ["bat", "cmd"]
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
        {
            let mut command = Command::new("cmd.exe");
            command.args(["/D", "/S", "/C"]);
            command.arg(format!("\"{}\"", exe_path.display()));
            command
        } else {
            Command::new(exe_path)
        }
    };
    #[cfg(not(windows))]
    let mut command = Command::new(exe_path);
    command
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    copy_environment_variable(&mut command, "PATH");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
        for name in ["TEMP", "TMP", "SystemRoot", "WINDIR"] {
            copy_environment_variable(&mut command, name);
        }
    }
    #[cfg(unix)]
    copy_environment_variable(&mut command, "TMPDIR");

    let mut child = command.spawn().context("启动原生插件失败")?;
    let stdin = child.stdin.take().context("插件 stdin 不可用")?;
    let stdout = child.stdout.take().context("插件 stdout 不可用")?;
    let request = request_json.as_bytes().to_vec();
    let writer = std::thread::spawn(move || -> io::Result<()> {
        let mut stdin = stdin;
        stdin.write_all(&request)?;
        stdin.write_all(b"\n")?;
        stdin.flush()
    });
    let reader = std::thread::spawn(move || -> io::Result<Vec<u8>> {
        let mut stdout = BufReader::new(stdout);
        let mut line = Vec::new();
        stdout
            .by_ref()
            .take((MAX_RESPONSE_BYTES + 1) as u64)
            .read_until(b'\n', &mut line)?;
        Ok(line)
    });

    if let Err(error) = wait_for_child(&mut child, timeout) {
        let _ = child.kill();
        let _ = child.wait();
        let _ = writer.join();
        let _ = reader.join();
        return Err(error);
    }

    writer
        .join()
        .map_err(|_| anyhow::anyhow!("插件 stdin 写入线程异常退出"))?
        .context("写入插件请求失败")?;
    let mut response = reader
        .join()
        .map_err(|_| anyhow::anyhow!("插件 stdout 读取线程异常退出"))?
        .context("读取插件响应失败")?;
    if response.last() == Some(&b'\n') {
        response.pop();
    }
    parse_plugin_response(&response)
}

pub fn invoke_native(
    artifact_path: &Path,
    transport: NativePluginTransport,
    method: &str,
    argument: &Value,
    config: &Value,
) -> Result<Value> {
    let request = serde_json::json!({
        "method": method,
        "argument": argument,
        "config": config,
    });
    let request_json = serde_json::to_string(&request)?;
    match transport {
        NativePluginTransport::DynamicLibrary => {
            if matches!(method, "manifest" | "inspect") {
                inspect_dynamic_library(artifact_path)
            } else {
                invoke_dynamic_library(artifact_path, &request_json)
            }
        }
        NativePluginTransport::StdioExecutable => {
            invoke_stdio_executable(artifact_path, &request_json, DEFAULT_TIMEOUT)
        }
    }
}

fn parse_plugin_response(response: &[u8]) -> Result<Value> {
    ensure!(response.len() <= MAX_RESPONSE_BYTES, "插件响应超过大小上限");
    let response: Value = serde_json::from_slice(response).context("插件响应不是有效 JSON")?;
    match response.get("ok").and_then(Value::as_bool) {
        Some(true) => response
            .get("value")
            .cloned()
            .context("插件成功响应缺少 value"),
        Some(false) => {
            let error = response
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("插件调用失败");
            bail!("{error}")
        }
        None => bail!("插件响应缺少布尔值 ok"),
    }
}

fn wait_for_child(child: &mut Child, timeout: Duration) -> Result<()> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait().context("检查插件进程状态失败")? {
            ensure!(status.success(), "插件进程异常退出：{status}");
            return Ok(());
        }
        if Instant::now() >= deadline {
            bail!("插件响应超时");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn copy_environment_variable(command: &mut Command, name: &str) {
    if let Some(value) = std::env::var_os(name) {
        command.env(name, value);
    }
}

struct DynamicSymbols {
    abi_version: AbiVersionFn,
    manifest_json: ManifestJsonFn,
    invoke_json: InvokeJsonFn,
    free_string: FreeStringFn,
}

struct LibraryGuard {
    handle: *mut c_void,
}

impl Drop for LibraryGuard {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            // SAFETY: The handle was returned by LoadLibraryW and is released once here.
            unsafe {
                FreeLibrary(self.handle);
            }
        }
        #[cfg(unix)]
        {
            // SAFETY: The handle was returned by dlopen and is released once here.
            unsafe {
                dlclose(self.handle);
            }
        }
    }
}

fn load_library(path: &Path) -> Result<(LibraryGuard, DynamicSymbols)> {
    let handle = open_library(path)?;
    let library = LibraryGuard { handle };
    let abi_version = load_symbol::<AbiVersionFn>(&library, "musicdesk_plugin_abi_version")?;
    let manifest_json = load_symbol::<ManifestJsonFn>(&library, "musicdesk_plugin_manifest_json")?;
    let invoke_json = load_symbol::<InvokeJsonFn>(&library, "musicdesk_plugin_invoke_json")?;
    let free_string = load_symbol::<FreeStringFn>(&library, "musicdesk_plugin_free_string")?;
    Ok((
        library,
        DynamicSymbols {
            abi_version,
            manifest_json,
            invoke_json,
            free_string,
        },
    ))
}

#[cfg(windows)]
fn open_library(path: &Path) -> Result<*mut c_void> {
    use std::os::windows::ffi::OsStrExt;
    let mut filename: Vec<u16> = path.as_os_str().encode_wide().collect();
    ensure!(!filename.contains(&0), "动态库路径包含 NUL 字符");
    filename.push(0);
    // SAFETY: filename is UTF-16 encoded and NUL-terminated for the duration of the call.
    let handle = unsafe { LoadLibraryW(filename.as_ptr()) };
    ensure!(!handle.is_null(), "加载动态库失败：{}", path.display());
    Ok(handle)
}

#[cfg(unix)]
fn open_library(path: &Path) -> Result<*mut c_void> {
    use std::os::unix::ffi::OsStrExt;
    let filename = CString::new(path.as_os_str().as_bytes()).context("动态库路径包含 NUL 字节")?;
    // SAFETY: filename is a valid NUL-terminated path and RTLD_NOW resolves symbols before return.
    let handle = unsafe { dlopen(filename.as_ptr(), 2) };
    ensure!(!handle.is_null(), "加载动态库失败：{}", path.display());
    Ok(handle)
}

#[cfg(windows)]
fn load_symbol<T: Copy>(library: &LibraryGuard, name: &str) -> Result<T> {
    let name = CString::new(name)?;
    // SAFETY: library is live and name is NUL-terminated; GetProcAddress returns a symbol address.
    let address = unsafe { GetProcAddress(library.handle, name.as_ptr().cast()) };
    ensure!(
        !address.is_null(),
        "动态库缺少导出符号 {}",
        name.to_string_lossy()
    );
    // SAFETY: The caller requests the exact function pointer type specified by the plugin ABI.
    Ok(unsafe { std::mem::transmute_copy(&address) })
}

#[cfg(unix)]
fn load_symbol<T: Copy>(library: &LibraryGuard, name: &str) -> Result<T> {
    let name = CString::new(name)?;
    // SAFETY: library is live and name is NUL-terminated; dlsym returns a symbol address.
    let address = unsafe { dlsym(library.handle, name.as_ptr()) };
    ensure!(
        !address.is_null(),
        "动态库缺少导出符号 {}",
        name.to_string_lossy()
    );
    // SAFETY: The caller requests the exact function pointer type specified by the plugin ABI.
    Ok(unsafe { std::mem::transmute_copy(&address) })
}

fn copy_and_free_foreign_string(
    pointer: *mut c_char,
    free_string: FreeStringFn,
) -> Result<Vec<u8>> {
    ensure!(!pointer.is_null(), "插件返回空字符串指针");
    let mut length = 0;
    // SAFETY: The plugin ABI requires a valid NUL-terminated allocation released by free_string.
    unsafe {
        while length <= MAX_RESPONSE_BYTES && *pointer.add(length).cast::<u8>() != 0 {
            length += 1;
        }
    }
    if length > MAX_RESPONSE_BYTES {
        // SAFETY: The returned allocation belongs to the plugin and must be released by its ABI.
        unsafe { free_string(pointer) };
        bail!("插件响应超过大小上限");
    }
    // SAFETY: The preceding bounded scan found the terminating NUL within readable plugin output.
    let bytes = unsafe { std::slice::from_raw_parts(pointer.cast::<u8>(), length) }.to_vec();
    // SAFETY: The returned allocation belongs to the plugin and is released exactly once.
    unsafe { free_string(pointer) };
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::{
        MAX_RESPONSE_BYTES, NativePluginTransport, detect_transport, parse_plugin_response,
    };
    use std::{
        fs,
        path::{Path, PathBuf},
        sync::atomic::{AtomicU64, Ordering},
    };

    static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

    struct TempFile(PathBuf);

    impl TempFile {
        fn new(extension: &str) -> Self {
            let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "musicdesk-native-{}-{id}.{extension}",
                std::process::id()
            ));
            fs::write(&path, b"").expect("create temporary file");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempFile {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }

    #[test]
    fn detects_dynamic_library_extensions() {
        for extension in ["dll", "dylib", "so"] {
            let file = TempFile::new(extension);
            assert_eq!(
                detect_transport(file.path()).unwrap(),
                NativePluginTransport::DynamicLibrary
            );
        }
    }

    #[test]
    fn detects_executable_transport() {
        #[cfg(unix)]
        let extensions = ["plugin", "exe"];
        #[cfg(windows)]
        let extensions = ["exe", "bat", "cmd"];

        for extension in extensions {
            let file = TempFile::new(extension);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(file.path(), fs::Permissions::from_mode(0o700))
                    .expect("set executable bit");
            }
            assert_eq!(
                detect_transport(file.path()).unwrap(),
                NativePluginTransport::StdioExecutable
            );
        }
    }

    #[test]
    fn parses_plugin_success_and_error() {
        assert_eq!(
            parse_plugin_response(br#"{"ok":true,"value":{"ready":true}}"#).unwrap(),
            serde_json::json!({"ready": true})
        );
        assert!(
            parse_plugin_response(br#"{"ok":false,"error":"rejected"}"#)
                .unwrap_err()
                .to_string()
                .contains("rejected")
        );
    }

    #[test]
    fn rejects_invalid_and_oversized_responses() {
        assert!(parse_plugin_response(b"not-json").is_err());
        assert!(parse_plugin_response(&vec![b' '; MAX_RESPONSE_BYTES + 1]).is_err());
    }
}
