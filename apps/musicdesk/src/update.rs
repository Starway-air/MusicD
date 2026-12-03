use anyhow::{Context, Result, bail};
use futures_util::StreamExt;
use reqwest::{Client, StatusCode, Url};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering as AtomicOrdering},
    },
    time::Duration,
};
use tokio::{fs, io::AsyncWriteExt};

const WINDOWS_MANIFEST_URL: &str =
    "https://github.com/Starway-air/MusicD/releases/latest/download/update-windows-x64.json";
const MACOS_ARM64_MANIFEST_URL: &str =
    "https://github.com/Starway-air/MusicD/releases/latest/download/update-macos-arm64.json";
const MACOS_X86_64_MANIFEST_URL: &str =
    "https://github.com/Starway-air/MusicD/releases/latest/download/update-macos-x86_64.json";
const RELEASE_API: &str = "https://api.github.com/repos/Starway-air/MusicD/releases/latest";
const RELEASE_PAGE: &str = "https://github.com/Starway-air/MusicD/releases/latest";
const MAX_RELEASE_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReleaseKind {
    WindowsPortableExe,
    WindowsInstallerExe,
    MacosAppZip,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub version: String,
    pub url: String,
    pub size: u64,
    pub sha256: Option<String>,
    pub notes: String,
    pub html_url: String,
    pub kind: ReleaseKind,
}

#[derive(Clone, Debug)]
pub enum UpdateState {
    Idle,
    Checking,
    Current,
    Available(ReleaseInfo),
    Downloading {
        info: ReleaseInfo,
        downloaded: u64,
        total: u64,
    },
    Ready {
        info: ReleaseInfo,
        path: PathBuf,
    },
    Installing(ReleaseInfo),
    Failed(String),
    Unsupported,
}

impl Default for UpdateState {
    fn default() -> Self {
        if cfg!(any(target_os = "windows", target_os = "macos")) {
            Self::Idle
        } else {
            Self::Unsupported
        }
    }
}

pub fn is_newer(remote: &str, current: &str) -> bool {
    crate::version::is_newer(remote, current)
}

#[derive(Deserialize)]
struct ManifestPackage {
    url: String,
    size: u64,
    sha256: String,
}

#[derive(Deserialize)]
struct Manifest {
    version: String,
    url: String,
    size: u64,
    sha256: String,
    #[serde(default)]
    notes: String,
    #[serde(default = "release_page")]
    html_url: String,
    #[serde(default)]
    installer: Option<ManifestPackage>,
}

fn release_page() -> String {
    RELEASE_PAGE.into()
}

#[derive(Deserialize)]
struct GithubRelease {
    tag_name: String,
    body: Option<String>,
    html_url: String,
    assets: Vec<GithubAsset>,
}

#[derive(Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
    size: u64,
    digest: Option<String>,
}

fn digest_text(text: &str) -> Result<String> {
    let digest = text.split_whitespace().next().unwrap_or_default();
    if digest.len() != 64 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        bail!("更新 SHA-256 格式无效");
    }
    Ok(digest.to_ascii_lowercase())
}

fn http_url(raw: &str) -> Result<Url> {
    let url = Url::parse(raw).context("更新地址无效")?;
    if !matches!(url.scheme(), "https" | "http")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        bail!("更新地址必须使用 HTTP 或 HTTPS");
    }
    Ok(url)
}

#[allow(dead_code)]
fn is_inno_uninstaller_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix("unins") else {
        return false;
    };
    let Some(digits) = rest
        .strip_suffix(".exe")
        .or_else(|| rest.strip_suffix(".dat"))
    else {
        return false;
    };
    !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
}

#[allow(dead_code)]
pub(crate) fn is_windows_installer_dir(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if is_inno_uninstaller_name(&name) && entry.file_type().is_ok_and(|t| t.is_file()) {
            return true;
        }
    }
    false
}

#[allow(dead_code)]
pub(crate) fn detect_windows_release_kind(exe_path: &Path) -> ReleaseKind {
    if exe_path.parent().is_some_and(is_windows_installer_dir) {
        ReleaseKind::WindowsInstallerExe
    } else {
        ReleaseKind::WindowsPortableExe
    }
}

#[allow(dead_code)]
pub(crate) fn macos_app_bundle_for(exe_path: &Path) -> Option<PathBuf> {
    let macos_dir = exe_path.parent()?;
    if macos_dir.file_name()?.to_str()? != "MacOS" {
        return None;
    }
    let contents_dir = macos_dir.parent()?;
    if contents_dir.file_name()?.to_str()? != "Contents" {
        return None;
    }
    let bundle_dir = contents_dir.parent()?;
    let bundle_name = bundle_dir.file_name()?.to_str()?;
    if bundle_name.ends_with(".app") && bundle_name.len() > ".app".len() {
        Some(bundle_dir.to_path_buf())
    } else {
        None
    }
}

fn default_manifest_url() -> Option<&'static str> {
    if cfg!(target_os = "windows") {
        Some(WINDOWS_MANIFEST_URL)
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some(MACOS_ARM64_MANIFEST_URL)
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        Some(MACOS_X86_64_MANIFEST_URL)
    } else {
        None
    }
}

fn current_target_kind() -> Result<ReleaseKind> {
    if cfg!(target_os = "windows") {
        let exe = std::env::current_exe()?;
        Ok(detect_windows_release_kind(&exe))
    } else if cfg!(target_os = "macos") {
        Ok(ReleaseKind::MacosAppZip)
    } else {
        bail!("当前平台暂不支持应用内自动更新")
    }
}

fn current_macos_arch() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x86_64"
    }
}

fn resolve_manifest(
    base_url: &Url,
    manifest: Manifest,
    current_version: &str,
    target_kind: ReleaseKind,
) -> Result<Option<ReleaseInfo>> {
    if !crate::version::is_valid(&manifest.version) {
        bail!("更新清单中的版本号无效");
    }
    if !is_newer(&manifest.version, current_version) {
        return Ok(None);
    }
    let (raw_url, size, raw_sha256, resolved_kind) = match (target_kind, manifest.installer) {
        (ReleaseKind::WindowsInstallerExe, Some(installer)) => (
            installer.url,
            installer.size,
            installer.sha256,
            ReleaseKind::WindowsInstallerExe,
        ),
        (ReleaseKind::WindowsInstallerExe, None) => (
            manifest.url,
            manifest.size,
            manifest.sha256,
            ReleaseKind::WindowsPortableExe,
        ),
        (ReleaseKind::WindowsPortableExe, _) => (
            manifest.url,
            manifest.size,
            manifest.sha256,
            ReleaseKind::WindowsPortableExe,
        ),
        (ReleaseKind::MacosAppZip, _) => (
            manifest.url,
            manifest.size,
            manifest.sha256,
            ReleaseKind::MacosAppZip,
        ),
    };
    let url = base_url.join(&raw_url).context("更新下载地址无效")?;
    http_url(url.as_str())?;
    Ok(Some(ReleaseInfo {
        version: manifest.version,
        url: url.into(),
        size,
        sha256: Some(digest_text(&raw_sha256)?),
        notes: manifest.notes,
        html_url: manifest.html_url,
        kind: resolved_kind,
    }))
}

fn parse_sha256sums(text: &str, filename: &str) -> Result<Option<String>> {
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.splitn(2, char::is_whitespace);
        let Some(hash) = parts.next() else {
            continue;
        };
        let Some(rest) = parts.next() else {
            continue;
        };
        let name = rest.trim_start().trim_start_matches('*');
        if name.eq_ignore_ascii_case(filename) {
            return Ok(Some(digest_text(hash)?));
        }
    }
    Ok(None)
}

fn select_api_asset<'a>(
    assets: &'a [GithubAsset],
    target_kind: ReleaseKind,
    macos_arch: &str,
) -> Option<(&'a GithubAsset, ReleaseKind)> {
    match target_kind {
        ReleaseKind::WindowsInstallerExe => assets
            .iter()
            .find(|asset| {
                let lower = asset.name.to_ascii_lowercase();
                lower.ends_with("-windows-x64-setup.exe") || lower.ends_with("-setup.exe")
            })
            .map(|asset| (asset, ReleaseKind::WindowsInstallerExe))
            .or_else(|| select_api_asset(assets, ReleaseKind::WindowsPortableExe, macos_arch)),
        ReleaseKind::WindowsPortableExe => assets
            .iter()
            .find(|asset| asset.name.eq_ignore_ascii_case("musicdesk.exe"))
            .or_else(|| {
                assets.iter().find(|asset| {
                    let lower = asset.name.to_ascii_lowercase();
                    lower.ends_with(".exe") && !lower.ends_with("-setup.exe")
                })
            })
            .map(|asset| (asset, ReleaseKind::WindowsPortableExe)),
        ReleaseKind::MacosAppZip => {
            let suffix = format!("-macos-{}.zip", macos_arch.to_ascii_lowercase());
            assets
                .iter()
                .find(|asset| {
                    let lower = asset.name.to_ascii_lowercase();
                    lower.starts_with("musicdesk-") && lower.ends_with(&suffix)
                })
                .map(|asset| (asset, ReleaseKind::MacosAppZip))
        }
    }
}

pub async fn check_latest(current_version: &str) -> Result<Option<ReleaseInfo>> {
    let client = crate::http::client();
    let override_url = std::env::var("MUSICDESK_UPDATE_URL")
        .ok()
        .filter(|value| !value.trim().is_empty());
    let default_url = default_manifest_url();
    let raw_url = override_url
        .as_deref()
        .or(default_url)
        .context("当前平台暂不支持应用内自动更新")?;
    let target_kind = current_target_kind()?;
    let url = http_url(raw_url)?;
    let response = client
        .get(url.clone())
        .timeout(Duration::from_secs(30))
        .send()
        .await?
        .error_for_status();
    match response {
        Ok(response) => {
            let manifest: Manifest = response.json().await.context("无法读取更新清单")?;
            resolve_manifest(&url, manifest, current_version, target_kind)
        }
        Err(error) if error.status() == Some(StatusCode::NOT_FOUND) && override_url.is_none() => {
            latest_from_api(client, current_version, target_kind).await
        }
        Err(error) => Err(error).context("无法获取更新清单"),
    }
}

async fn latest_from_api(
    client: &Client,
    current_version: &str,
    target_kind: ReleaseKind,
) -> Result<Option<ReleaseInfo>> {
    let response = client
        .get(RELEASE_API)
        .timeout(Duration::from_secs(30))
        .send()
        .await?;
    if response.status() == StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let release: GithubRelease = response
        .error_for_status()?
        .json()
        .await
        .context("无法读取 GitHub 发布信息")?;
    if !is_newer(&release.tag_name, current_version) {
        return Ok(None);
    }
    let (asset, resolved_kind) =
        select_api_asset(&release.assets, target_kind, current_macos_arch()).with_context(
            || match target_kind {
                ReleaseKind::MacosAppZip => "此版本未提供 macOS 更新包",
                ReleaseKind::WindowsInstallerExe | ReleaseKind::WindowsPortableExe => {
                    "此版本未提供 Windows 可执行文件"
                }
            },
        )?;
    let checksum_name = format!("{}.sha256", asset.name);
    let checksum = if let Some(digest) = asset
        .digest
        .as_deref()
        .and_then(|digest| digest.strip_prefix("sha256:"))
    {
        Some(digest_text(digest)?)
    } else if let Some(checksum) = release
        .assets
        .iter()
        .find(|candidate| candidate.name.eq_ignore_ascii_case(&checksum_name))
    {
        if checksum.size > 4096 {
            bail!("更新校验文件过大");
        }
        let text = client
            .get(http_url(&checksum.browser_download_url)?)
            .timeout(Duration::from_secs(30))
            .send()
            .await?
            .error_for_status()?
            .text()
            .await?;
        Some(digest_text(&text)?)
    } else if let Some(sums) = release
        .assets
        .iter()
        .find(|candidate| candidate.name.eq_ignore_ascii_case("SHA256SUMS.txt"))
    {
        if sums.size > 65_536 {
            bail!("更新校验清单过大");
        }
        let text = client
            .get(http_url(&sums.browser_download_url)?)
            .timeout(Duration::from_secs(30))
            .send()
            .await?
            .error_for_status()?
            .text()
            .await?;
        parse_sha256sums(&text, &asset.name)?
    } else {
        None
    };
    http_url(&asset.browser_download_url)?;
    Ok(Some(ReleaseInfo {
        version: release.tag_name,
        url: asset.browser_download_url.clone(),
        size: asset.size,
        sha256: checksum,
        notes: release.body.unwrap_or_default(),
        html_url: release.html_url,
        kind: resolved_kind,
    }))
}

fn updates_dir() -> Result<PathBuf> {
    Ok(
        directories::ProjectDirs::from("com", "MusicDesk", "MusicDesk")
            .context("无法定位 MusicDesk 数据目录")?
            .data_local_dir()
            .join("updates"),
    )
}

struct PartialFile(PathBuf);

impl Drop for PartialFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub async fn download_release(
    info: &ReleaseInfo,
    cancel: Arc<AtomicBool>,
    on_progress: impl Fn(u64, u64) + Send + Sync,
) -> Result<PathBuf> {
    download_to(info, &updates_dir()?, &cancel, on_progress).await
}

async fn download_to(
    info: &ReleaseInfo,
    dir: &Path,
    cancel: &AtomicBool,
    on_progress: impl Fn(u64, u64),
) -> Result<PathBuf> {
    if cancel.load(AtomicOrdering::Relaxed) {
        bail!("已取消更新下载");
    }
    if info.size > MAX_RELEASE_BYTES {
        bail!("更新文件过大");
    }
    let expected_checksum = info.sha256.as_deref().map(digest_text).transpose()?;
    let client = crate::http::client();
    let request = client
        .get(http_url(&info.url)?)
        .header(reqwest::header::ACCEPT_ENCODING, "identity")
        .timeout(Duration::from_secs(600))
        .send();
    let response = while_active(cancel, request).await??.error_for_status()?;
    let header_size = response.content_length().unwrap_or(0);
    if header_size > MAX_RELEASE_BYTES
        || (info.size != 0 && header_size != 0 && header_size != info.size)
    {
        bail!("更新文件大小与发布信息不符");
    }
    let total = if info.size > 0 {
        info.size
    } else {
        header_size
    };
    fs::create_dir_all(dir).await?;
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let nonce = SEQUENCE.fetch_add(1, AtomicOrdering::Relaxed);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos();
    let (prefix, ext, expected_magic, magic_error): (&str, &str, &[u8], &str) = match info.kind {
        ReleaseKind::WindowsPortableExe => {
            ("musicdesk", "exe", b"MZ", "更新下载不是 Windows 可执行文件")
        }
        ReleaseKind::WindowsInstallerExe => (
            "musicdesk-setup",
            "exe",
            b"MZ",
            "更新下载不是 Windows 安装程序",
        ),
        ReleaseKind::MacosAppZip => (
            "musicdesk",
            "zip",
            b"PK\x03\x04",
            "更新下载不是有效的 macOS ZIP 压缩包",
        ),
    };
    let path = dir.join(format!(
        "{prefix}-{}-{stamp}-{nonce}.{ext}",
        std::process::id()
    ));
    let temporary = path.with_extension(format!("{ext}.part"));
    let mut output = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .await?;
    let cleanup = PartialFile(temporary);
    let result = async {
        let mut digest = Sha256::new();
        let mut downloaded = 0_u64;
        let mut magic = Vec::with_capacity(expected_magic.len());
        let mut chunks = response.bytes_stream();
        on_progress(0, total);
        while let Some(chunk) = while_active(cancel, chunks.next()).await? {
            let chunk = chunk?;
            let need = expected_magic.len() - magic.len();
            magic.extend_from_slice(&chunk[..chunk.len().min(need)]);
            if magic.len() == expected_magic.len() && magic.as_slice() != expected_magic {
                bail!("{magic_error}");
            }
            downloaded += chunk.len() as u64;
            if downloaded > MAX_RELEASE_BYTES || (total != 0 && downloaded > total) {
                bail!("更新文件大小超出发布信息");
            }
            digest.update(&chunk);
            output.write_all(&chunk).await?;
            on_progress(downloaded, total);
        }
        if magic.as_slice() != expected_magic || (total != 0 && downloaded != total) {
            bail!("更新文件不完整或文件头无效");
        }
        if expected_checksum.is_some_and(|expected| hex::encode(digest.finalize()) != expected) {
            bail!("更新文件 SHA-256 校验失败");
        }
        if cancel.load(AtomicOrdering::Relaxed) {
            bail!("已取消更新下载");
        }
        output.sync_all().await?;
        Ok::<_, anyhow::Error>(())
    }
    .await;
    drop(output);
    result?;
    fs::rename(&cleanup.0, &path).await?;
    Ok(path)
}

async fn while_active<T>(cancel: &AtomicBool, future: impl Future<Output = T>) -> Result<T> {
    tokio::pin!(future);
    let mut poll = tokio::time::interval(Duration::from_millis(150));
    loop {
        if cancel.load(AtomicOrdering::Relaxed) {
            bail!("已取消更新下载");
        }
        tokio::select! {
            result = &mut future => return Ok(result),
            _ = poll.tick() => {},
        }
    }
}

#[allow(dead_code)]
pub(crate) fn strip_windows_verbatim_prefix(path: &Path) -> PathBuf {
    let path_string = path.as_os_str().to_string_lossy();
    if let Some(path_without_prefix) = path_string.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{path_without_prefix}"))
    } else if let Some(path_without_prefix) = path_string.strip_prefix(r"\\?\") {
        PathBuf::from(path_without_prefix)
    } else {
        path.to_path_buf()
    }
}

#[cfg(target_os = "windows")]
pub fn launch_install(downloaded_path: &Path, kind: ReleaseKind) -> Result<()> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use std::{io::Read, os::windows::process::CommandExt};
    if kind == ReleaseKind::MacosAppZip {
        bail!("Windows 平台不支持安装 macOS 更新包");
    }
    let downloaded = downloaded_path
        .canonicalize()
        .context("更新文件已移动或删除")?;
    let current = std::env::current_exe()?.canonicalize()?;
    if !downloaded.is_file() || downloaded == current {
        bail!("更新文件路径无效");
    }
    let mut magic = [0; 2];
    std::fs::File::open(&downloaded)?.read_exact(&mut magic)?;
    if &magic != b"MZ" {
        bail!("更新文件的 Windows PE 头无效");
    }
    let script = match kind {
        ReleaseKind::WindowsPortableExe => {
            r#"
$ErrorActionPreference = 'Stop'
$current = $env:MUSICDESK_REPLACE_CURRENT
$incoming = $env:MUSICDESK_REPLACE_INCOMING
$backup = $current + '.old'
$staged = $current + '.' + [Guid]::NewGuid().ToString('N') + '.new'
$moved = $false
function Move-WithRetry($source, $destination) {
    for ($attempt = 0; $attempt -lt 30; $attempt++) {
        try {
            [System.IO.File]::Move($source, $destination)
            return
        } catch {
            if ($attempt -eq 29) { throw }
            Start-Sleep -Milliseconds 150
        }
    }
}
try {
    Wait-Process -Id ([int]$env:MUSICDESK_REPLACE_PID) -Timeout 15 -ErrorAction SilentlyContinue
    [System.IO.File]::Copy($incoming, $staged, $false)
    [System.IO.File]::Delete($backup)
    Move-WithRetry $current $backup
    $moved = $true
    Move-WithRetry $staged $current
    Start-Process -FilePath $current -WorkingDirectory ([System.IO.Path]::GetDirectoryName($current))
    try { [System.IO.File]::Delete($incoming) } catch {}
} catch {
    if ($moved) {
        [System.IO.File]::Delete($current)
        [System.IO.File]::Move($backup, $current)
    }
    if ([System.IO.File]::Exists($current)) {
        Start-Process -FilePath $current -WorkingDirectory ([System.IO.Path]::GetDirectoryName($current))
    }
    exit 1
} finally {
    [System.IO.File]::Delete($staged)
}
"#
        }
        ReleaseKind::WindowsInstallerExe => {
            r#"
$ErrorActionPreference = 'Stop'
$current = $env:MUSICDESK_REPLACE_CURRENT
$incoming = $env:MUSICDESK_REPLACE_INCOMING
Wait-Process -Id ([int]$env:MUSICDESK_REPLACE_PID) -Timeout 15 -ErrorAction SilentlyContinue
$exitCode = 1
$restartCurrent = $true
try {
    $proc = Start-Process -FilePath $incoming -ArgumentList @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/CLOSEAPPLICATIONS', '/UPDATE=1') -Wait -PassThru
    $exitCode = $proc.ExitCode
    if ($exitCode -eq 0) {
        try { [System.IO.File]::Delete($incoming) } catch {}
        $restartCurrent = $false
    }
} catch {
    $exitCode = 1
}
if ($restartCurrent -and [System.IO.File]::Exists($current)) {
    Start-Process -FilePath $current -WorkingDirectory ([System.IO.Path]::GetDirectoryName($current))
}
exit $exitCode
"#
        }
        ReleaseKind::MacosAppZip => unreachable!(),
    };
    let encoded = STANDARD.encode(
        script
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>(),
    );
    std::process::Command::new("powershell.exe")
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-EncodedCommand",
            &encoded,
        ])
        .env("MUSICDESK_REPLACE_PID", std::process::id().to_string())
        .env(
            "MUSICDESK_REPLACE_CURRENT",
            strip_windows_verbatim_prefix(&current),
        )
        .env(
            "MUSICDESK_REPLACE_INCOMING",
            strip_windows_verbatim_prefix(&downloaded),
        )
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(0x08000000)
        .spawn()
        .context("无法启动 Windows 更新程序")?;
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn launch_install(downloaded_path: &Path, kind: ReleaseKind) -> Result<()> {
    use std::{io::Read, os::unix::process::CommandExt, process::Stdio};
    if kind != ReleaseKind::MacosAppZip {
        bail!("macOS 平台不支持安装该类型的更新包");
    }
    let downloaded = downloaded_path
        .canonicalize()
        .context("更新文件已移动或删除")?;
    if !downloaded.is_file() {
        bail!("更新文件路径无效");
    }
    let mut magic = [0; 4];
    std::fs::File::open(&downloaded)?.read_exact(&mut magic)?;
    if &magic != b"PK\x03\x04" {
        bail!("更新下载不是有效的 macOS ZIP 压缩包");
    }
    let current = std::env::current_exe()?.canonicalize()?;
    let app_bundle = macos_app_bundle_for(&current)
        .context("仅在 MusicDesk.app 应用包中支持应用内自动更新，请前往 GitHub Releases 下载")?;
    let parent_dir = app_bundle
        .parent()
        .context("无法定位 MusicDesk.app 所在目录")?;
    let probe_path = parent_dir.join(format!(".musicdesk-update-probe-{}", std::process::id()));
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe_path)
        .context(
            "当前对 MusicDesk.app 所在目录没有写入权限，请将其移至「应用程序」或下载 DMG 手动更新",
        )?;
    let _ = std::fs::remove_file(&probe_path);

    let script = r#"
set -u
PID="$MUSICDESK_REPLACE_PID"
APP="$MUSICDESK_REPLACE_APP"
ZIP="$MUSICDESK_REPLACE_ZIP"
STAGE=""
cleanup() {
    if [ -n "$STAGE" ] && [ -d "$STAGE" ]; then
        rm -rf "$STAGE" >/dev/null 2>&1 || true
    fi
}
trap cleanup EXIT

elapsed=0
while kill -0 "$PID" >/dev/null 2>&1; do
    sleep 0.2
    elapsed=$((elapsed + 1))
    if [ "$elapsed" -ge 150 ]; then
        exit 1
    fi
done

STAGE="$(mktemp -d "${TMPDIR:-/tmp}/musicdesk-update.XXXXXX")" || exit 1
ditto -x -k "$ZIP" "$STAGE" >/dev/null 2>&1 || exit 1
NEW_APP="$STAGE/MusicDesk.app"
if [ ! -x "$NEW_APP/Contents/MacOS/musicdesk" ]; then
    exit 1
fi
xattr -dr com.apple.quarantine "$NEW_APP" >/dev/null 2>&1 || true

BACKUP="${APP}.old"
rm -rf "$BACKUP" >/dev/null 2>&1 || true
if ! mv "$APP" "$BACKUP" >/dev/null 2>&1; then
    /usr/bin/open -n "$APP" >/dev/null 2>&1 || true
    exit 1
fi
if ! mv "$NEW_APP" "$APP" >/dev/null 2>&1; then
    mv "$BACKUP" "$APP" >/dev/null 2>&1 || true
    /usr/bin/open -n "$APP" >/dev/null 2>&1 || true
    exit 1
fi
rm -rf "$BACKUP" >/dev/null 2>&1 || true
rm -f "$ZIP" >/dev/null 2>&1 || true
/usr/bin/open -n "$APP" >/dev/null 2>&1 || true
"#;
    std::process::Command::new("/bin/sh")
        .arg("-c")
        .arg(script)
        .env("MUSICDESK_REPLACE_PID", std::process::id().to_string())
        .env("MUSICDESK_REPLACE_APP", app_bundle)
        .env("MUSICDESK_REPLACE_ZIP", downloaded)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .context("无法启动 macOS 更新程序")?;
    Ok(())
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub fn launch_install(_downloaded_path: &Path, _kind: ReleaseKind) -> Result<()> {
    bail!("当前平台暂不支持应用内自动更新")
}

#[cfg(test)]
mod tests {
    use super::{
        GithubAsset, Manifest, ReleaseInfo, ReleaseKind, detect_windows_release_kind, digest_text,
        download_to, is_newer, is_windows_installer_dir, macos_app_bundle_for, parse_sha256sums,
        resolve_manifest, select_api_asset, strip_windows_verbatim_prefix,
    };
    use reqwest::Url;
    use sha2::{Digest, Sha256};
    use std::{
        path::{Path, PathBuf},
        sync::atomic::AtomicBool,
    };

    fn test_temp_dir(label: &str) -> std::path::PathBuf {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "musicdesk-update-{label}-{}-{stamp}",
            std::process::id()
        ))
    }

    #[test]
    fn compares_version_components_and_prerelease_numbers() {
        assert!(is_newer("v1.10.0", "1.9.9"));
        assert!(is_newer("1.0.0", "v1.0.0-rc.2"));
        assert!(is_newer("v1.0.0-rc.10", "v1.0.0-rc.2"));
        assert!(!is_newer("v1.0.0-rc.1", "1.0.0"));
        assert!(!is_newer("v1.0.0+other", "1.0.0"));
        assert!(!is_newer("release-nightly", "1.0.0"));
    }

    #[test]
    fn strips_windows_verbatim_path_prefixes() {
        assert_eq!(
            strip_windows_verbatim_prefix(Path::new(r"C:\MusicDesk\musicdesk.exe")),
            PathBuf::from(r"C:\MusicDesk\musicdesk.exe")
        );
        assert_eq!(
            strip_windows_verbatim_prefix(Path::new(r"\\?\C:\MusicDesk\musicdesk.exe")),
            PathBuf::from(r"C:\MusicDesk\musicdesk.exe")
        );
        assert_eq!(
            strip_windows_verbatim_prefix(Path::new(r"\\?\UNC\server\share\musicdesk.exe")),
            PathBuf::from(r"\\server\share\musicdesk.exe")
        );
    }

    #[test]
    fn accepts_only_valid_sha256_digests() {
        assert_eq!(
            digest_text(&format!("{}  musicdesk.exe", "AB".repeat(32))).unwrap(),
            "ab".repeat(32)
        );
        assert!(digest_text(&"z1".repeat(32)).is_err());
        assert!(digest_text("invalid").is_err());
    }

    #[test]
    fn detects_windows_installer_and_macos_app_bundle_paths() {
        let root = test_temp_dir("paths");
        let portable_dir = root.join("portable");
        let installed_dir = root.join("installed");
        std::fs::create_dir_all(&portable_dir).unwrap();
        std::fs::create_dir_all(&installed_dir).unwrap();
        let portable_exe = portable_dir.join("musicdesk.exe");
        let installed_exe = installed_dir.join("musicdesk.exe");
        std::fs::write(&portable_exe, b"MZ").unwrap();
        std::fs::write(&installed_exe, b"MZ").unwrap();
        assert!(!is_windows_installer_dir(&portable_dir));
        assert_eq!(
            detect_windows_release_kind(&portable_exe),
            ReleaseKind::WindowsPortableExe
        );

        std::fs::write(installed_dir.join("unins000.exe"), b"MZ").unwrap();
        assert!(is_windows_installer_dir(&installed_dir));
        assert_eq!(
            detect_windows_release_kind(&installed_exe),
            ReleaseKind::WindowsInstallerExe
        );

        let dat_only_dir = root.join("installed-dat");
        std::fs::create_dir_all(&dat_only_dir).unwrap();
        let dat_exe = dat_only_dir.join("musicdesk.exe");
        std::fs::write(&dat_exe, b"MZ").unwrap();
        std::fs::write(dat_only_dir.join("UNINS001.DAT"), b"inno").unwrap();
        assert_eq!(
            detect_windows_release_kind(&dat_exe),
            ReleaseKind::WindowsInstallerExe
        );

        assert_eq!(
            macos_app_bundle_for(Path::new(
                "/Applications/MusicDesk.app/Contents/MacOS/musicdesk"
            ))
            .as_deref(),
            Some(Path::new("/Applications/MusicDesk.app"))
        );
        assert!(macos_app_bundle_for(Path::new("/usr/local/bin/musicdesk")).is_none());
        assert!(
            macos_app_bundle_for(Path::new("/Applications/.app/Contents/MacOS/musicdesk"))
                .is_none()
        );

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn resolves_windows_installer_and_portable_and_macos_manifests() {
        let base = Url::parse("https://github.com/Starway-air/MusicD/releases/latest/download/update-windows-x64.json").unwrap();
        let win_sha = "11".repeat(32);
        let setup_sha = "22".repeat(32);
        let mac_sha = "33".repeat(32);

        let with_installer: Manifest = serde_json::from_str(&format!(
            r#"{{
                "version": "1.0.2",
                "url": "https://example.com/musicdesk.exe",
                "size": 100,
                "sha256": "{win_sha}",
                "installer": {{
                    "url": "https://example.com/MusicDesk-1.0.2-windows-x64-setup.exe",
                    "size": 200,
                    "sha256": "{setup_sha}"
                }}
            }}"#
        ))
        .unwrap();
        let installed_info = resolve_manifest(
            &base,
            with_installer,
            "1.0.1",
            ReleaseKind::WindowsInstallerExe,
        )
        .unwrap()
        .unwrap();
        assert_eq!(installed_info.kind, ReleaseKind::WindowsInstallerExe);
        assert_eq!(installed_info.size, 200);
        assert_eq!(installed_info.sha256.as_deref(), Some(setup_sha.as_str()));

        let without_installer: Manifest = serde_json::from_str(&format!(
            r#"{{
                "version": "1.0.2",
                "url": "https://example.com/musicdesk.exe",
                "size": 100,
                "sha256": "{win_sha}"
            }}"#
        ))
        .unwrap();
        let fallback_info = resolve_manifest(
            &base,
            without_installer,
            "1.0.1",
            ReleaseKind::WindowsInstallerExe,
        )
        .unwrap()
        .unwrap();
        assert_eq!(fallback_info.kind, ReleaseKind::WindowsPortableExe);
        assert_eq!(fallback_info.size, 100);
        assert_eq!(fallback_info.sha256.as_deref(), Some(win_sha.as_str()));

        let mac_base = Url::parse("https://github.com/Starway-air/MusicD/releases/latest/download/update-macos-arm64.json").unwrap();
        let mac_manifest: Manifest = serde_json::from_str(&format!(
            r#"{{
                "version": "1.0.2",
                "url": "https://example.com/MusicDesk-1.0.2-macos-arm64.zip",
                "size": 300,
                "sha256": "{mac_sha}"
            }}"#
        ))
        .unwrap();
        let mac_info = resolve_manifest(&mac_base, mac_manifest, "1.0.1", ReleaseKind::MacosAppZip)
            .unwrap()
            .unwrap();
        assert_eq!(mac_info.kind, ReleaseKind::MacosAppZip);
        assert_eq!(mac_info.size, 300);
        assert_eq!(mac_info.sha256.as_deref(), Some(mac_sha.as_str()));
    }

    #[test]
    fn parses_sha256sums_and_selects_platform_api_assets() {
        let sum_a = "aa".repeat(32);
        let sum_b = "bb".repeat(32);
        let sums = format!(
            "{sum_a}  MusicDesk-1.0.2-windows-x64-setup.exe\n{sum_b} *MusicDesk-1.0.2-macos-arm64.zip\n"
        );
        assert_eq!(
            parse_sha256sums(&sums, "MusicDesk-1.0.2-windows-x64-setup.exe").unwrap(),
            Some(sum_a)
        );
        assert_eq!(
            parse_sha256sums(&sums, "MusicDesk-1.0.2-macos-arm64.zip").unwrap(),
            Some(sum_b)
        );
        assert_eq!(parse_sha256sums(&sums, "missing.zip").unwrap(), None);

        let assets = vec![
            GithubAsset {
                name: "MusicDesk-1.0.2-windows-x64-setup.exe".into(),
                browser_download_url: "https://example.com/setup.exe".into(),
                size: 20,
                digest: None,
            },
            GithubAsset {
                name: "musicdesk.exe".into(),
                browser_download_url: "https://example.com/musicdesk.exe".into(),
                size: 10,
                digest: None,
            },
            GithubAsset {
                name: "MusicDesk-1.0.2-macos-arm64.zip".into(),
                browser_download_url: "https://example.com/arm64.zip".into(),
                size: 30,
                digest: None,
            },
            GithubAsset {
                name: "MusicDesk-1.0.2-macos-x86_64.zip".into(),
                browser_download_url: "https://example.com/x86_64.zip".into(),
                size: 31,
                digest: None,
            },
        ];
        assert_eq!(
            select_api_asset(&assets, ReleaseKind::WindowsInstallerExe, "arm64")
                .map(|(a, k)| (a.name.as_str(), k)),
            Some((
                "MusicDesk-1.0.2-windows-x64-setup.exe",
                ReleaseKind::WindowsInstallerExe
            ))
        );
        assert_eq!(
            select_api_asset(&assets, ReleaseKind::WindowsPortableExe, "arm64")
                .map(|(a, k)| (a.name.as_str(), k)),
            Some(("musicdesk.exe", ReleaseKind::WindowsPortableExe))
        );
        assert_eq!(
            select_api_asset(&assets, ReleaseKind::MacosAppZip, "arm64")
                .map(|(a, k)| (a.name.as_str(), k)),
            Some(("MusicDesk-1.0.2-macos-arm64.zip", ReleaseKind::MacosAppZip))
        );
        assert_eq!(
            select_api_asset(&assets[1..], ReleaseKind::WindowsInstallerExe, "arm64")
                .map(|(a, k)| (a.name.as_str(), k)),
            Some(("musicdesk.exe", ReleaseKind::WindowsPortableExe))
        );
    }

    #[tokio::test]
    async fn downloads_only_matching_pe_and_removes_invalid_partials() {
        use tokio::{
            io::{AsyncReadExt, AsyncWriteExt},
            net::TcpListener,
        };
        let fixture = b"MZexample-executable";
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            for body in [&b"<!not-a-pe-binary!>"[..], &fixture[..], &fixture[..]] {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = [0; 4096];
                assert!(socket.read(&mut request).await.unwrap() > 0);
                socket
                    .write_all(
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        )
                        .as_bytes(),
                    )
                    .await
                    .unwrap();
                socket.write_all(body).await.unwrap();
            }
        });
        let folder = test_temp_dir("pe");
        let cancel = AtomicBool::new(false);
        let mut info = ReleaseInfo {
            version: "1.0.1".into(),
            url: format!("http://{address}/musicdesk.exe"),
            size: 0,
            sha256: None,
            notes: String::new(),
            html_url: String::new(),
            kind: ReleaseKind::WindowsPortableExe,
        };
        assert!(
            download_to(&info, &folder, &cancel, |_, _| {})
                .await
                .unwrap_err()
                .to_string()
                .contains("可执行文件")
        );
        let size = fixture.len() as u64;
        info.size = size;
        info.sha256 = Some("0".repeat(64));
        assert!(
            download_to(&info, &folder, &cancel, |_, _| {})
                .await
                .unwrap_err()
                .to_string()
                .contains("SHA-256")
        );
        assert!(
            tokio::fs::read_dir(&folder)
                .await
                .unwrap()
                .next_entry()
                .await
                .unwrap()
                .is_none()
        );
        info.sha256 = Some(hex::encode(Sha256::digest(fixture)));
        let path = download_to(&info, &folder, &cancel, |received, total| {
            assert_eq!(total, size);
            assert!(received <= total);
        })
        .await
        .unwrap();
        assert_eq!(tokio::fs::read(&path).await.unwrap(), fixture);
        server.await.unwrap();
        tokio::fs::remove_file(path).await.unwrap();
        tokio::fs::remove_dir(folder).await.unwrap();
    }

    #[tokio::test]
    async fn downloads_and_validates_macos_zip_magic_and_checksum() {
        use tokio::{
            io::{AsyncReadExt, AsyncWriteExt},
            net::TcpListener,
        };
        let fixture = b"PK\x03\x04example-macos-app-zip";
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            for body in [&b"MZnot-a-zip"[..], &fixture[..]] {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = [0; 4096];
                assert!(socket.read(&mut request).await.unwrap() > 0);
                socket
                    .write_all(
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        )
                        .as_bytes(),
                    )
                    .await
                    .unwrap();
                socket.write_all(body).await.unwrap();
            }
        });
        let folder = test_temp_dir("zip");
        let cancel = AtomicBool::new(false);
        let mut info = ReleaseInfo {
            version: "1.0.2".into(),
            url: format!("http://{address}/MusicDesk-1.0.2-macos-arm64.zip"),
            size: 0,
            sha256: None,
            notes: String::new(),
            html_url: String::new(),
            kind: ReleaseKind::MacosAppZip,
        };
        assert!(
            download_to(&info, &folder, &cancel, |_, _| {})
                .await
                .unwrap_err()
                .to_string()
                .contains("ZIP")
        );
        info.size = fixture.len() as u64;
        info.sha256 = Some(hex::encode(Sha256::digest(fixture)));
        let path = download_to(&info, &folder, &cancel, |_, _| {})
            .await
            .unwrap();
        assert_eq!(path.extension().and_then(|ext| ext.to_str()), Some("zip"));
        assert_eq!(tokio::fs::read(&path).await.unwrap(), fixture);
        server.await.unwrap();
        tokio::fs::remove_file(path).await.unwrap();
        tokio::fs::remove_dir(folder).await.unwrap();
    }
}
