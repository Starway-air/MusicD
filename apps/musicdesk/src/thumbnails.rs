//! Visible rows request bounded thumbnails. Original cover data is never kept for the whole library.
use crate::*;
use gpui::{prelude::*, *};
use std::{collections::HashMap, io::Cursor, path::PathBuf};
static LOADS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);

#[derive(Default)]
pub(crate) struct ThumbnailCache {
    entries: HashMap<String, (Option<Arc<Image>>, u64)>,
    tick: u64,
}

impl ThumbnailCache {
    pub(crate) const MAX_ENTRIES: usize = 128;

    pub(crate) fn contains_key(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }

    pub(crate) fn get(&mut self, key: &str) -> Option<Option<Arc<Image>>> {
        let (image, order) = self.entries.get_mut(key)?;
        self.tick = self.tick.saturating_add(1);
        *order = self.tick;
        Some(image.clone())
    }

    pub(crate) fn insert(
        &mut self,
        key: String,
        image: Option<Arc<Image>>,
        is_local: bool,
    ) -> bool {
        if image.is_none() && !is_local {
            return false;
        }
        if !self.entries.contains_key(&key)
            && self.entries.len() >= Self::MAX_ENTRIES
            && let Some(evict) = self
                .entries
                .iter()
                .min_by_key(|(_, (_, order))| *order)
                .map(|(k, _)| k.clone())
        {
            self.entries.remove(&evict);
        }
        self.tick = self.tick.saturating_add(1);
        self.entries.insert(key, (image, self.tick));
        true
    }

    pub(crate) fn retain_some(&mut self) {
        self.entries.retain(|_, (image, _)| image.is_some());
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
}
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
                    let image = image.map(|(image, dimensions)| {
                        this.thumbnail_dimensions.insert(id.clone(), dimensions);
                        image
                    });
                    if !this.thumbnail_cache.insert(id, image, is_local) {
                        cx.notify();
                        return;
                    }
                    this.thumbnail_dimensions
                        .retain(|k, _| this.thumbnail_cache.contains_key(k));
                    cx.notify();
                });
            })
            .detach();
        }
        let cached_image = self.thumbnail_cache.get(&key).flatten();
        let has_image = cached_image.is_some();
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
            .when_some(cached_image, |d, image| {
                d.child(img(image).size_full().object_fit(ObjectFit::Cover))
            })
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
            .when(!has_image, |d| {
                d.child(ui::icon(
                    "music-2",
                    if size > 40. { 36. } else { 18. },
                    theme_color(0x93969c, 0x909399),
                ))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{ThumbnailCache, dimensions, thumbnail};
    use gpui::{Image, ImageFormat};
    use std::{io::Cursor, sync::Arc};

    fn test_image() -> Arc<Image> {
        let mut png = Vec::new();
        image::DynamicImage::new_rgba8(2, 2)
            .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("encode png");
        Arc::new(Image::from_bytes(ImageFormat::Png, png))
    }

    #[test]
    fn remote_failures_are_not_cached_while_local_empty_covers_are_prunable() {
        let mut cache = ThumbnailCache::default();
        assert!(!cache.insert("remote:bad:80".into(), None, false));
        assert!(!cache.contains_key("remote:bad:80"));

        assert!(cache.insert("local:missing:80".into(), None, true));
        assert!(cache.insert("local:ok:80".into(), Some(test_image()), true));
        assert_eq!(cache.len(), 2);

        cache.retain_some();
        assert!(!cache.contains_key("local:missing:80"));
        assert!(cache.contains_key("local:ok:80"));
    }

    #[test]
    fn lru_evicts_least_recently_used_entry_at_capacity() {
        let mut cache = ThumbnailCache::default();
        let img = test_image();
        for i in 0..ThumbnailCache::MAX_ENTRIES {
            assert!(cache.insert(format!("k{i}"), Some(img.clone()), true));
        }
        assert_eq!(cache.len(), ThumbnailCache::MAX_ENTRIES);

        // Refresh k0 so k1 becomes the least recently used entry.
        assert!(cache.get("k0").flatten().is_some());
        assert!(cache.insert("k_new".into(), Some(img), true));

        assert_eq!(cache.len(), ThumbnailCache::MAX_ENTRIES);
        assert!(cache.contains_key("k0"));
        assert!(!cache.contains_key("k1"));
        assert!(cache.contains_key("k_new"));
    }

    #[test]
    fn dimensions_and_thumbnail_handle_valid_and_invalid_bytes() {
        let mut png = Vec::new();
        image::DynamicImage::new_rgba8(120, 60)
            .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("encode png");
        assert_eq!(dimensions(&png), Some((120, 60)));
        let (_, original) = thumbnail(&png, 40).expect("thumbnail created");
        assert_eq!(original, (120, 60));

        assert!(dimensions(b"not an image").is_none());
        assert!(thumbnail(b"not an image", 40).is_none());
    }
}
