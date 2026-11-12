use anyhow::{Context, Result, bail};
use futures_util::StreamExt;
use reqwest::{Client, Url, header::CONTENT_LENGTH};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::{
    fs::{self, OpenOptions},
    io::AsyncWriteExt,
    sync::Semaphore,
};

use crate::domain::{DownloadDescriptor, Song, safe_filename};

#[derive(Clone)]
pub struct DownloadManager {
    client: Client,
    limit: Arc<Semaphore>,
}

impl DownloadManager {
    pub fn new(max_parallel: usize) -> Result<Self> {
        Ok(Self {
            client: Client::builder()
                .user_agent(concat!("MusicDesk/", env!("CARGO_PKG_VERSION")))
                .build()?,
            limit: Arc::new(Semaphore::new(max_parallel.max(1))),
        })
    }

    pub async fn download(
        &self,
        descriptor: &DownloadDescriptor,
        directory: &Path,
        on_progress: impl Fn(u64, Option<u64>) + Send + Sync,
    ) -> Result<PathBuf> {
        let _permit = self.limit.acquire().await?;
        let url = Url::parse(&descriptor.url).context("下载链接无效")?;
        if !matches!(url.scheme(), "https" | "http") {
            bail!("下载链接必须使用 HTTP 或 HTTPS");
        }
        fs::create_dir_all(directory)
            .await
            .context("创建下载目录失败")?;
        let file_name = safe_filename(&descriptor.song, &descriptor.format);
        let (destination, temporary, mut output) = reserve_path(directory, &file_name).await?;

        let result = async {
            let response = self
                .client
                .get(url)
                .send()
                .await
                .context("连接下载源失败")?
                .error_for_status()
                .context("下载源返回错误")?;
            let total = response
                .headers()
                .get(CONTENT_LENGTH)
                .and_then(|header| header.to_str().ok())
                .and_then(|length| length.parse::<u64>().ok());
            let mut stream = response.bytes_stream();
            let mut received = 0_u64;
            while let Some(chunk) = stream.next().await {
                let chunk = chunk.context("下载中断，请重试")?;
                output.write_all(&chunk).await.context("写入下载文件失败")?;
                received = received.saturating_add(chunk.len() as u64);
                on_progress(received, total);
            }
            if received == 0 {
                bail!("下载源返回了空文件");
            }
            output.flush().await?;
            drop(output);
            fs::rename(&temporary, &destination)
                .await
                .context("保存下载文件失败")?;
            Ok::<_, anyhow::Error>(destination)
        }
        .await;

        if result.is_err() {
            let _ = fs::remove_file(&temporary).await;
        }
        result
    }
}

async fn reserve_path(
    directory: &Path,
    file_name: &str,
) -> Result<(PathBuf, PathBuf, tokio::fs::File)> {
    let source = Path::new(file_name);
    let stem = source
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("music");
    let ext = source
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("mp3");
    for suffix in 1..u32::MAX {
        let name = if suffix == 1 {
            file_name.to_owned()
        } else {
            format!("{stem} ({suffix}).{ext}")
        };
        let destination = directory.join(name);
        if fs::try_exists(&destination).await? {
            continue;
        }
        let temporary = destination.with_extension(format!("{ext}.part"));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .await
        {
            Ok(file) => return Ok((destination, temporary, file)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    }
    bail!("找不到可用的文件名")
}

#[derive(Clone, Debug)]
pub struct QueueItem {
    pub song: Song,
    pub status: String,
    pub progress: Option<u8>,
    pub path: Option<PathBuf>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::Song;

    #[tokio::test]
    async fn reserves_unique_sibling_names_without_clobbering() {
        let dir = std::env::temp_dir().join(format!("musicdesk-{}", uuidless_random()));
        fs::create_dir_all(&dir).await.unwrap();
        let song = Song {
            provider_id: "chksz",
            platform: "qq",
            source_name: "QQ 音乐",
            id: "1".into(),
            title: "Track".into(),
            artist: "Artist".into(),
            album: String::new(),
            duration_seconds: None,
            cover_url: None,
        };
        let a = reserve_path(&dir, &safe_filename(&song, "mp3"))
            .await
            .unwrap();
        drop(a.2);
        let b = reserve_path(&dir, &safe_filename(&song, "mp3"))
            .await
            .unwrap();
        assert_eq!(b.0.file_name().unwrap(), "Track-Artist (2).mp3");
        drop(b.2);
        fs::remove_dir_all(dir).await.unwrap();
    }

    fn uuidless_random() -> u128 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    }
}
