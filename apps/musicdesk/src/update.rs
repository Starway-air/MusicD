use anyhow::{Context, Result, bail};
use futures_util::StreamExt;
use reqwest::{Client, StatusCode, Url};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    cmp::Ordering,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering as AtomicOrdering},
    },
    time::Duration,
};
use tokio::{fs, io::AsyncWriteExt};

const MANIFEST_URL: &str =
    "https://github.com/Starway-air/MusicD/releases/latest/download/update-windows-x64.json";
const RELEASE_API: &str = "https://api.github.com/repos/Starway-air/MusicD/releases/latest";
const RELEASE_PAGE: &str = "https://github.com/Starway-air/MusicD/releases/latest";
const MAX_RELEASE_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub version: String,
    pub url: String,
    pub size: u64,
    pub sha256: Option<String>,
    pub notes: String,
    pub html_url: String,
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
        if cfg!(target_os = "windows") {
            Self::Idle
        } else {
            Self::Unsupported
        }
    }
}

fn version_parts(version: &str) -> Option<([u64; 3], Option<&str>)> {
    let version = version.trim().trim_start_matches(['v', 'V']);
    let version = version.split_once('+').map_or(version, |(core, _)| core);
    let (core, pre) = version
        .split_once('-')
        .map_or((version, None), |(core, pre)| (core, Some(pre)));
    if pre.is_some_and(|pre| {
        pre.split('.').any(|id| {
            id.is_empty()
                || !id
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        })
    }) {
        return None;
    }
    let mut numbers = [0; 3];
    let mut count = 0;
    for (index, part) in core.split('.').enumerate() {
        if part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        *numbers.get_mut(index)? = part.parse().ok()?;
        count += 1;
    }
    (count >= 2).then_some((numbers, pre))
}

pub fn is_newer(remote: &str, current: &str) -> bool {
    let Some(((remote_core, remote_pre), (current_core, current_pre))) =
        version_parts(remote).zip(version_parts(current))
    else {
        return false;
    };
    match remote_core.cmp(&current_core) {
        Ordering::Greater => true,
        Ordering::Less => false,
        Ordering::Equal => match (remote_pre, current_pre) {
            (None, Some(_)) => true,
            (Some(remote), Some(current)) => {
                let mut lhs = remote.split('.');
                let mut rhs = current.split('.');
                loop {
                    match (lhs.next(), rhs.next()) {
                        (Some(left), Some(right)) => {
                            let cmp = match (left.parse::<u64>(), right.parse::<u64>()) {
                                (Ok(left), Ok(right)) => left.cmp(&right),
                                (Ok(_), Err(_)) => Ordering::Less,
                                (Err(_), Ok(_)) => Ordering::Greater,
                                (Err(_), Err(_)) => left.cmp(right),
                            };
                            if cmp != Ordering::Equal {
                                break cmp == Ordering::Greater;
                            }
                        }
                        (Some(_), None) => break true,
                        _ => break false,
                    }
                }
            }
            _ => false,
        },
    }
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

fn client(timeout: Duration) -> Result<Client> {
    Ok(Client::builder()
        .user_agent(concat!("MusicDesk/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(10))
        .timeout(timeout)
        .build()?)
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

pub async fn check_latest(current_version: &str) -> Result<Option<ReleaseInfo>> {
    let client = client(Duration::from_secs(30))?;
    let override_url = std::env::var("MUSICDESK_UPDATE_URL")
        .ok()
        .filter(|value| !value.trim().is_empty());
    let url = http_url(override_url.as_deref().unwrap_or(MANIFEST_URL))?;
    let response = client.get(url.clone()).send().await?.error_for_status();
    match response {
        Ok(response) => {
            let manifest: Manifest = response.json().await.context("无法读取更新清单")?;
            if version_parts(&manifest.version).is_none() {
                bail!("更新清单中的版本号无效");
            }
            if !is_newer(&manifest.version, current_version) {
                return Ok(None);
            }
            let url = url.join(&manifest.url).context("更新下载地址无效")?;
            http_url(url.as_str())?;
            Ok(Some(ReleaseInfo {
                version: manifest.version,
                url: url.into(),
                size: manifest.size,
                sha256: Some(digest_text(&manifest.sha256)?),
                notes: manifest.notes,
                html_url: manifest.html_url,
            }))
        }
        Err(error) if error.status() == Some(StatusCode::NOT_FOUND) && override_url.is_none() => {
            latest_from_api(&client, current_version).await
        }
        Err(error) => Err(error).context("无法获取更新清单"),
    }
}

async fn latest_from_api(client: &Client, current_version: &str) -> Result<Option<ReleaseInfo>> {
    let response = client.get(RELEASE_API).send().await?;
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
    let asset = release
        .assets
        .iter()
        .find(|asset| asset.name.eq_ignore_ascii_case("musicdesk.exe"))
        .or_else(|| {
            release
                .assets
                .iter()
                .find(|asset| asset.name.to_ascii_lowercase().ends_with(".exe"))
        })
        .context("此版本未提供 Windows 可执行文件")?;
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
        .find(|asset| asset.name.eq_ignore_ascii_case(&checksum_name))
    {
        if checksum.size > 4096 {
            bail!("更新校验文件过大");
        }
        let text = client
            .get(http_url(&checksum.browser_download_url)?)
            .send()
            .await?
            .error_for_status()?
            .text()
            .await?;
        Some(digest_text(&text)?)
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
    let client = client(Duration::from_secs(600))?;
    let request = client
        .get(http_url(&info.url)?)
        .header(reqwest::header::ACCEPT_ENCODING, "identity")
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
    let path = dir.join(format!(
        "musicdesk-{}-{stamp}-{nonce}.exe",
        std::process::id()
    ));
    let temporary = path.with_extension("exe.part");
    let mut output = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .await?;
    let cleanup = PartialFile(temporary);
    let result = async {
        let mut digest = Sha256::new();
        let mut downloaded = 0_u64;
        let mut magic = Vec::with_capacity(2);
        let mut chunks = response.bytes_stream();
        on_progress(0, total);
        while let Some(chunk) = while_active(cancel, chunks.next()).await? {
            let chunk = chunk?;
            let need = 2 - magic.len();
            magic.extend_from_slice(&chunk[..chunk.len().min(need)]);
            if magic.len() == 2 && magic != b"MZ" {
                bail!("更新下载不是 Windows 可执行文件");
            }
            downloaded += chunk.len() as u64;
            if downloaded > MAX_RELEASE_BYTES || (total != 0 && downloaded > total) {
                bail!("更新文件大小超出发布信息");
            }
            digest.update(&chunk);
            output.write_all(&chunk).await?;
            on_progress(downloaded, total);
        }
        if magic != b"MZ" || (total != 0 && downloaded != total) {
            bail!("更新文件不完整或 PE 头无效");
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

#[cfg(target_os = "windows")]
pub fn launch_self_replace(downloaded_exe: &Path) -> Result<()> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use std::os::windows::process::CommandExt;
    let downloaded = downloaded_exe
        .canonicalize()
        .context("更新文件已移动或删除")?;
    let current = std::env::current_exe()?.canonicalize()?;
    if !downloaded.is_file() || downloaded == current {
        bail!("更新文件路径无效");
    }
    use std::io::Read;
    let mut magic = [0; 2];
    std::fs::File::open(&downloaded)?.read_exact(&mut magic)?;
    if &magic != b"MZ" {
        bail!("更新文件的 Windows PE 头无效");
    }
    let script = r#"
$ErrorActionPreference = 'Stop'
$current = $env:MUSICDESK_REPLACE_CURRENT
$incoming = $env:MUSICDESK_REPLACE_INCOMING
$backup = $current + '.old'
$staged = $current + '.' + [Guid]::NewGuid().ToString('N') + '.new'
$moved = $false
try {
    Wait-Process -Id ([int]$env:MUSICDESK_REPLACE_PID) -ErrorAction SilentlyContinue
    [System.IO.File]::Copy($incoming, $staged, $false)
    [System.IO.File]::Delete($backup)
    [System.IO.File]::Move($current, $backup)
    $moved = $true
    [System.IO.File]::Move($staged, $current)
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
"#;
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
        .env("MUSICDESK_REPLACE_CURRENT", current)
        .env("MUSICDESK_REPLACE_INCOMING", downloaded)
        .creation_flags(0x08000000)
        .spawn()
        .context("无法启动 Windows 更新程序")?;
    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub fn launch_self_replace(_downloaded_exe: &Path) -> Result<()> {
    bail!("当前平台不支持自动替换程序")
}

#[cfg(test)]
mod tests {
    use super::{ReleaseInfo, digest_text, download_to, is_newer};
    use sha2::{Digest, Sha256};
    use std::sync::atomic::AtomicBool;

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
    fn accepts_only_valid_sha256_digests() {
        assert_eq!(
            digest_text(&format!("{}  musicdesk.exe", "AB".repeat(32))).unwrap(),
            "ab".repeat(32)
        );
        assert!(digest_text(&"z1".repeat(32)).is_err());
        assert!(digest_text("invalid").is_err());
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
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let folder = std::env::temp_dir().join(format!(
            "musicdesk-update-test-{}-{stamp}",
            std::process::id()
        ));
        let cancel = AtomicBool::new(false);
        let mut info = ReleaseInfo {
            version: "1.0.1".into(),
            url: format!("http://{address}/musicdesk.exe"),
            size: 0,
            sha256: None,
            notes: String::new(),
            html_url: String::new(),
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
}
