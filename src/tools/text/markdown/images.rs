use super::prepare::{ImageJob, ImageOutcome};
use super::{
    MAX_DISPLAY_EDGE, MAX_IMAGE_ALLOC, MAX_IMAGE_BYTES, MAX_IMAGE_CACHE_BYTES,
    MAX_IMAGE_CONCURRENCY, MAX_IMAGE_EDGE, MAX_IMAGE_PIXELS, MAX_UI_IMAGE_CACHE_BYTES,
    REMOTE_REDIRECTS, REMOTE_TIMEOUT, Session,
};
use crate::services::lock_unpoisoned;
use crate::tools::network::file_share::path::{open_verified, validate_component};
use image::ImageDecoder;
use percent_encoding::percent_decode_str;
use reqwest::{
    Client, StatusCode,
    header::{CONTENT_LENGTH, LOCATION},
    redirect::Policy,
};
use slint::{Image, SharedPixelBuffer};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet, VecDeque},
    hash::{DefaultHasher, Hash, Hasher},
    io::{Cursor, Read},
    path::Path,
    sync::Arc,
};

#[derive(Default)]
pub(super) struct ImageCache {
    entries: HashMap<String, LoadedImage>,
    order: VecDeque<String>,
    bytes: usize,
    reported_failures: HashSet<&'static str>,
}

impl ImageCache {
    pub(super) fn get(&mut self, key: &str) -> Option<LoadedImage> {
        let image = self.entries.get(key).cloned()?;
        if let Some(position) = self.order.iter().position(|entry| entry == key) {
            self.order.remove(position);
        }
        self.order.push_back(key.to_owned());
        Some(image)
    }

    pub(super) fn insert(&mut self, key: String, image: LoadedImage) {
        let size = image.byte_len();
        if size > MAX_IMAGE_CACHE_BYTES {
            return;
        }
        if let Some(previous) = self.entries.remove(&key) {
            self.bytes = self.bytes.saturating_sub(previous.byte_len());
            if let Some(position) = self.order.iter().position(|entry| entry == &key) {
                self.order.remove(position);
            }
        }
        while self.bytes.saturating_add(size) > MAX_IMAGE_CACHE_BYTES {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if let Some(removed) = self.entries.remove(&oldest) {
                self.bytes = self.bytes.saturating_sub(removed.byte_len());
            }
        }
        self.bytes = self.bytes.saturating_add(size);
        self.order.push_back(key.clone());
        self.entries.insert(key, image);
    }

    pub(super) fn unreported_failures(&mut self, failures: &[&'static str]) -> Vec<&'static str> {
        let mut reasons = failures
            .iter()
            .copied()
            .filter(|reason| self.reported_failures.insert(reason))
            .collect::<Vec<_>>();
        reasons.sort_unstable();
        reasons
    }
}

#[derive(Default)]
struct UiImageCache {
    entries: HashMap<u64, (Image, usize)>,
    order: VecDeque<u64>,
    bytes: usize,
}

thread_local! {
    static UI_IMAGE_CACHE: RefCell<UiImageCache> = RefCell::new(UiImageCache::default());
}

pub(super) fn remote_url(source: &str) -> bool {
    source
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("http://"))
        || source
            .get(..8)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("https://"))
}

pub(super) fn safe_components(source: &str) -> Option<Vec<String>> {
    if source.is_empty()
        || source.len() > 2048
        || source.starts_with(['/', '\\'])
        || source.contains(['\\', '?', '#'])
        || source.as_bytes().get(1) == Some(&b':')
    {
        return None;
    }
    let decoded = percent_decode_str(source).decode_utf8().ok()?;
    if decoded.len() > 2048 || decoded.contains(['\\', '?', '#']) {
        return None;
    }
    let components = decoded.split('/').collect::<Vec<_>>();
    if components.len() > 64
        || components
            .iter()
            .any(|component| !validate_component(component))
    {
        return None;
    }
    Some(components.into_iter().map(str::to_owned).collect())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ReadError {
    Io,
    Limit,
}

pub(super) fn read_limited(file: impl Read, limit: usize) -> Result<Vec<u8>, ReadError> {
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ReadError::Io)?;
    (bytes.len() <= limit)
        .then_some(bytes)
        .ok_or(ReadError::Limit)
}

fn local_image(base: &Path, source: &str) -> Result<Vec<u8>, &'static str> {
    let components = safe_components(source).ok_or("markdown.image_path")?;
    let candidate = components
        .iter()
        .fold(base.to_path_buf(), |path, component| path.join(component));
    let file = open_verified(base, &candidate).map_err(|_| "markdown.image_path")?;
    read_limited(file, MAX_IMAGE_BYTES).map_err(|error| match error {
        ReadError::Io => "tool.read",
        ReadError::Limit => "markdown.image_size",
    })
}

enum FetchError {
    Blocked(String),
    Failed(&'static str),
}

pub(super) fn same_origin(left: &reqwest::Url, right: &reqwest::Url) -> bool {
    left.scheme() == right.scheme()
        && left.host_str() == right.host_str()
        && left.port_or_known_default() == right.port_or_known_default()
        && left.username() == right.username()
        && left.password() == right.password()
}

fn fetch_remote(
    source: &str,
    runtime: Option<&tokio::runtime::Handle>,
    allowed: &HashSet<String>,
) -> Result<Vec<u8>, FetchError> {
    let handle = runtime.ok_or(FetchError::Failed("markdown.image_remote"))?;
    let client = Client::builder()
        .redirect(Policy::none())
        .no_proxy()
        .build()
        .map_err(|_| FetchError::Failed("markdown.image_remote"))?;
    handle.block_on(async move {
        let started = std::time::Instant::now();
        let mut current =
            reqwest::Url::parse(source).map_err(|_| FetchError::Failed("markdown.image_remote"))?;
        for redirect in 0..=REMOTE_REDIRECTS {
            if !matches!(current.scheme(), "http" | "https") {
                return Err(FetchError::Failed("markdown.image_remote"));
            }
            let remaining = REMOTE_TIMEOUT
                .checked_sub(started.elapsed())
                .ok_or(FetchError::Failed("markdown.image_remote"))?;
            let mut response = client
                .get(current.clone())
                .timeout(remaining)
                .send()
                .await
                .map_err(|_| FetchError::Failed("markdown.image_remote"))?;
            if response.status().is_redirection() {
                if redirect == REMOTE_REDIRECTS {
                    return Err(FetchError::Failed("markdown.image_remote"));
                }
                let location = response
                    .headers()
                    .get(LOCATION)
                    .and_then(|value| value.to_str().ok())
                    .ok_or(FetchError::Failed("markdown.image_remote"))?;
                let next = current
                    .join(location)
                    .map_err(|_| FetchError::Failed("markdown.image_remote"))?;
                if current.scheme() == "https" && next.scheme() != "https" {
                    return Err(FetchError::Failed("markdown.image_remote"));
                }
                if !matches!(next.scheme(), "http" | "https") {
                    return Err(FetchError::Failed("markdown.image_remote"));
                }
                if !same_origin(&current, &next) && !allowed.contains(next.as_str()) {
                    return Err(FetchError::Blocked(next.to_string()));
                }
                current = next;
                continue;
            }
            if response.status() != StatusCode::OK {
                return Err(FetchError::Failed("markdown.image_remote"));
            }
            if response
                .headers()
                .get(CONTENT_LENGTH)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.parse::<u64>().ok())
                .is_some_and(|length| length > MAX_IMAGE_BYTES as u64)
            {
                return Err(FetchError::Failed("markdown.image_size"));
            }
            let mut bytes = Vec::new();
            while let Some(chunk) = response
                .chunk()
                .await
                .map_err(|_| FetchError::Failed("markdown.image_remote"))?
            {
                if bytes.len().saturating_add(chunk.len()) > MAX_IMAGE_BYTES {
                    return Err(FetchError::Failed("markdown.image_size"));
                }
                bytes.extend_from_slice(&chunk);
            }
            return Ok(bytes);
        }
        Err(FetchError::Failed("markdown.image_remote"))
    })
}

pub(super) fn decode_image(bytes: &[u8]) -> Result<LoadedImage, &'static str> {
    if super::svg::detect(bytes) {
        let decoded = super::svg::decode(bytes)?;
        return Ok(LoadedImage::raster(
            decoded.pixels,
            decoded.width,
            decoded.height,
        ));
    }
    let reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| "markdown.image_decode")?;
    let format = reader.format().ok_or("markdown.image_decode")?;
    if !matches!(
        format,
        image::ImageFormat::Png
            | image::ImageFormat::Jpeg
            | image::ImageFormat::Gif
            | image::ImageFormat::WebP
            | image::ImageFormat::Bmp
            | image::ImageFormat::Ico
            | image::ImageFormat::Tiff
            | image::ImageFormat::Tga
            | image::ImageFormat::Qoi
    ) {
        return Err("markdown.image_decode");
    }
    let mut reader = reader;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_EDGE);
    limits.max_image_height = Some(MAX_IMAGE_EDGE);
    limits.max_alloc = Some(MAX_IMAGE_ALLOC);
    reader.limits(limits.clone());
    let mut decoder = reader.into_decoder().map_err(|_| "markdown.image_decode")?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > MAX_IMAGE_PIXELS {
        return Err("markdown.image_pixels");
    }
    limits
        .reserve(decoder.total_bytes())
        .map_err(|_| "markdown.image_pixels")?;
    decoder
        .set_limits(limits)
        .map_err(|_| "markdown.image_pixels")?;
    let decoded =
        image::DynamicImage::from_decoder(decoder).map_err(|_| "markdown.image_decode")?;
    let display = if decoded.width().max(decoded.height()) > MAX_DISPLAY_EDGE {
        decoded.thumbnail(MAX_DISPLAY_EDGE, MAX_DISPLAY_EDGE)
    } else {
        decoded
    };
    let pixels = display.to_rgba8();
    let (width, height) = pixels.dimensions();
    Ok(LoadedImage::raster(pixels.into_raw(), width, height))
}

#[derive(Clone)]
pub(super) struct LoadedImage {
    pub(super) data: Arc<[u8]>,
    pub(super) width: u32,
    pub(super) height: u32,
    key: u64,
}

impl LoadedImage {
    pub(super) fn raster(pixels: Vec<u8>, width: u32, height: u32) -> Self {
        let key = image_key(1, &pixels, width, height);
        Self {
            data: pixels.into(),
            width,
            height,
            key,
        }
    }

    fn byte_len(&self) -> usize {
        self.data.len()
    }
}

fn image_key(kind: u8, bytes: &[u8], width: u32, height: u32) -> u64 {
    let mut hasher = DefaultHasher::new();
    kind.hash(&mut hasher);
    width.hash(&mut hasher);
    height.hash(&mut hasher);
    bytes.hash(&mut hasher);
    hasher.finish()
}

fn rgba_image(data: &[u8], width: u32, height: u32) -> Image {
    Image::from_rgba8(SharedPixelBuffer::clone_from_slice(data, width, height))
}

pub(super) fn slint_image(loaded: &LoadedImage) -> Image {
    UI_IMAGE_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        let existing = cache
            .entries
            .get(&loaded.key)
            .map(|(image, _)| image.clone());
        if let Some(existing) = existing {
            if let Some(position) = cache.order.iter().position(|key| key == &loaded.key) {
                cache.order.remove(position);
            }
            cache.order.push_back(loaded.key);
            return existing;
        }
        let image = rgba_image(&loaded.data, loaded.width, loaded.height);
        let size = loaded.byte_len();
        if size <= MAX_UI_IMAGE_CACHE_BYTES {
            while cache.bytes.saturating_add(size) > MAX_UI_IMAGE_CACHE_BYTES {
                let Some(oldest) = cache.order.pop_front() else {
                    break;
                };
                if let Some((_, removed_size)) = cache.entries.remove(&oldest) {
                    cache.bytes = cache.bytes.saturating_sub(removed_size);
                }
            }
            cache.bytes = cache.bytes.saturating_add(size);
            cache.order.push_back(loaded.key);
            cache.entries.insert(loaded.key, (image.clone(), size));
        }
        image
    })
}

pub(super) fn clear_slint_image_cache() {
    UI_IMAGE_CACHE.with(|cache| {
        *cache.borrow_mut() = UiImageCache::default();
    });
}

pub(super) fn load_image(
    session: &Session,
    source: &str,
    runtime: Option<&tokio::runtime::Handle>,
) -> ImageOutcome {
    if let Some(cached) = lock_unpoisoned(&session.cache).get(source) {
        return ImageOutcome::Loaded(cached);
    }
    let result = if remote_url(source) {
        if !session.remote_allowed.contains(source) {
            return ImageOutcome::Blocked(source.to_owned());
        }
        match fetch_remote(source, runtime, &session.remote_allowed)
            .and_then(|bytes| decode_image(&bytes).map_err(FetchError::Failed))
        {
            Ok(image) => ImageOutcome::Loaded(image),
            Err(FetchError::Blocked(target)) => ImageOutcome::Blocked(target),
            Err(FetchError::Failed(reason)) => ImageOutcome::Failed(reason),
        }
    } else {
        match session
            .base
            .as_deref()
            .ok_or("markdown.image_no_base")
            .and_then(|base| local_image(base, source))
            .and_then(|bytes| decode_image(&bytes))
        {
            Ok(image) => ImageOutcome::Loaded(image),
            Err(reason) => ImageOutcome::Failed(reason),
        }
    };
    match result {
        ImageOutcome::Loaded(image) => {
            lock_unpoisoned(&session.cache).insert(source.to_owned(), image.clone());
            ImageOutcome::Loaded(image)
        }
        outcome => outcome,
    }
}

pub(super) fn load_images(
    session: &Session,
    jobs: &[ImageJob],
    runtime: Option<&tokio::runtime::Handle>,
    cancelled: impl Fn() -> bool,
) -> Vec<ImageOutcome> {
    std::thread::scope(|scope| {
        let mut outcomes = Vec::with_capacity(jobs.len());
        for chunk in jobs.chunks(MAX_IMAGE_CONCURRENCY) {
            if cancelled() {
                break;
            }
            let handles = chunk
                .iter()
                .map(|job| scope.spawn(move || load_image(session, &job.source, runtime)))
                .collect::<Vec<_>>();
            for handle in handles {
                outcomes.push(
                    handle
                        .join()
                        .unwrap_or(ImageOutcome::Failed("markdown.image_decode")),
                );
            }
        }
        outcomes
    })
}
