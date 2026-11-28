//! Visible rows request bounded thumbnails. Original cover data is never kept for the whole library.
use crate::*;
use gpui::{prelude::*, *};
use std::{io::Cursor, path::PathBuf};
static LOADS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
pub(crate) fn dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .into_dimensions()
        .ok()
}
fn thumbnail(bytes: &[u8], resolution: u32) -> Option<(Arc<Image>, (u32, u32))> {
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().ok()?;
    let dimensions = (image.width(), image.height());
    let image = image.thumbnail(resolution, resolution);
    let mut out = Cursor::new(Vec::new());
    image.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some((
        Arc::new(Image::from_bytes(ImageFormat::Png, out.into_inner())),
        dimensions,
    ))
}
impl MusicDesk {
    pub(crate) fn thumbnail(
        &mut self,
        key: String,
        local: Option<PathBuf>,
        url: Option<String>,
        cx: &mut Context<Self>,
    ) -> Div {
        self.thumbnail_at(key, local, url, 40., cx)
    }
    pub(crate) fn thumbnail_at(
        &mut self,
        key: String,
        local: Option<PathBuf>,
        url: Option<String>,
        size: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        self.thumbnail_at_with_size(key, local, url, size, false, cx)
    }
    pub(crate) fn thumbnail_at_with_size(
        &mut self,
        key: String,
        local: Option<PathBuf>,
        url: Option<String>,
        size: f32,
        show_dimensions: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let resolution = if size > 40. { 384 } else { 80 };
        let key = if let Some(url) = &url {
            format!("remote:{url}:{resolution}")
        } else {
            format!("{key}:{resolution}")
        };
        if !self.thumbnail_cache.contains_key(&key)
            && !self.thumbnail_loading.contains(&key)
            && self.thumbnail_loading.len() < 16
        {
            self.thumbnail_loading.insert(key.clone());
            let id = key.clone();
            let is_local = local.is_some();
            let task = self.runtime.spawn(async move {
                let _permit = LOADS.acquire().await.ok()?;
                let bytes = if let Some(path) = local {
                    tokio::task::spawn_blocking(move || library::read_cover(&path))
                        .await
                        .ok()?
                        .ok()??
                } else {
                    matching::fetch_cover(url.as_deref()).await.ok()??
                };
                tokio::task::spawn_blocking(move || thumbnail(&bytes, resolution))
                    .await
                    .ok()
                    .flatten()
            });
            cx.spawn(async move |this, cx| {
                let image = task.await.ok().flatten();
                let _ = this.update(cx, |this, cx| {
                    this.thumbnail_loading.remove(&id);
                    if image.is_none() && !is_local {
                        cx.notify();
                        return;
                    }
                    if this.thumbnail_cache.len() >= 128
                        && let Some(key) = this.thumbnail_cache.keys().next().cloned()
                    {
                        this.thumbnail_cache.remove(&key);
                    }
                    let image = image.map(|(image, dimensions)| {
                        this.thumbnail_dimensions.insert(id.clone(), dimensions);
                        image
                    });
                    this.thumbnail_dimensions
                        .retain(|k, _| this.thumbnail_cache.contains_key(k) || k == &id);
                    this.thumbnail_cache.insert(id, image);
                    cx.notify();
                });
            })
            .detach();
        }
        div()
            .relative()
            .size(px(size))
            .flex_none()
            .rounded(px(6.))
            .overflow_hidden()
            .bg(theme_color(0xf0f1f3, 0x303135))
            .flex()
            .items_center()
            .justify_center()
            .when_some(
                self.thumbnail_cache.get(&key).and_then(Clone::clone),
                |d, image| d.child(img(image).size_full().object_fit(ObjectFit::Cover)),
            )
            .when(show_dimensions && size > 40., |d| {
                d.when_some(self.thumbnail_dimensions.get(&key), |d, (w, h)| {
                    d.child(
                        div()
                            .absolute()
                            .bottom_1()
                            .right_1()
                            .px_1()
                            .rounded(px(3.))
                            .bg(rgba(0x00000099))
                            .text_color(rgb(0xffffff))
                            .text_size(px(11.))
                            .child(format!("{w} × {h}")),
                    )
                })
            })
            .when(
                !self.thumbnail_cache.get(&key).is_some_and(Option::is_some),
                |d| {
                    d.child(ui::icon(
                        "music-2",
                        if size > 40. { 36. } else { 18. },
                        theme_color(0x93969c, 0x909399),
                    ))
                },
            )
    }
}
