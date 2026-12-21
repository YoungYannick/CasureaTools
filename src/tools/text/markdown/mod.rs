mod ansi;
mod html;
mod parser;
mod svg;
mod table;

use self::parser::ViewState;
use super::super::{Issue, Jobs, TEXT_LIMIT, decode, encode, model, save, tr};
use crate::services::config::MarkdownSettings;
use crate::tools::network::file_share::path::{open_verified, validate_component};
use crate::{
    AppWindow, EditorBus, MarkdownBlock, MarkdownEdit, MarkdownRun, MarkdownTabItem,
    MarkdownTableCell, MarkdownTool, Tools,
};
use percent_encoding::percent_decode_str;
use reqwest::{
    Client, StatusCode,
    header::{CONTENT_LENGTH, LOCATION},
    redirect::Policy,
};
use slint::{Color, ComponentHandle, Image, SharedPixelBuffer, StyledText};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet, VecDeque},
    fs::File,
    hash::{DefaultHasher, Hash, Hasher},
    io::{Cursor, Read},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

const MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024;
const MAX_IMAGE_EDGE: u32 = 8192;
const MAX_IMAGE_PIXELS: u64 = 32_000_000;
const MAX_IMAGE_ALLOC: u64 = 128 * 1024 * 1024;
const MAX_DISPLAY_EDGE: u32 = 2048;
const MAX_IMAGES: usize = 32;
const MAX_IMAGE_CONCURRENCY: usize = 2;
const REMOTE_TIMEOUT: Duration = Duration::from_secs(15);
const REMOTE_REDIRECTS: usize = 4;
const TABLE_ROWS: usize = 256;
const TABLE_COLUMNS: usize = 64;
const TABLE_CELLS: usize = 16_384;
const MAX_IMAGE_CACHE_BYTES: usize = 64 * 1024 * 1024;
const MAX_UI_IMAGE_CACHE_BYTES: usize = 64 * 1024 * 1024;

const IMAGE_BLOCKED: i32 = 13;
const IMAGE_ERROR: i32 = 14;

#[derive(Default)]
struct Session {
    base: Option<PathBuf>,
    remote_allowed: HashSet<String>,
    view: ViewState,
    cache: SharedImageCache,
}

type SharedSession = Arc<Mutex<Session>>;
type SharedImageCache = Arc<Mutex<ImageCache>>;

#[derive(Default)]
struct ImageCache {
    entries: HashMap<String, LoadedImage>,
    order: VecDeque<String>,
    bytes: usize,
}

impl ImageCache {
    fn get(&mut self, key: &str) -> Option<LoadedImage> {
        let image = self.entries.get(key).cloned()?;
        if let Some(position) = self.order.iter().position(|entry| entry == key) {
            self.order.remove(position);
        }
        self.order.push_back(key.to_owned());
        Some(image)
    }

    fn insert(&mut self, key: String, image: LoadedImage) {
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

    fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
        self.bytes = 0;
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

fn remote_url(source: &str) -> bool {
    source
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("http://"))
        || source
            .get(..8)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("https://"))
}

fn local_anchor(target: &str) -> Option<String> {
    let anchor = target.strip_prefix('#')?;
    percent_decode_str(anchor)
        .decode_utf8()
        .ok()
        .map(|value| value.into_owned())
}

fn safe_components(source: &str) -> Option<Vec<String>> {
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

fn read_limited(file: File, limit: usize) -> Result<Vec<u8>, ()> {
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ())?;
    (bytes.len() <= limit).then_some(bytes).ok_or(())
}

fn local_image(base: &Path, source: &str) -> Result<Vec<u8>, &'static str> {
    let components = safe_components(source).ok_or("markdown.image_path")?;
    let candidate = components
        .iter()
        .fold(base.to_path_buf(), |path, component| path.join(component));
    let file = open_verified(base, &candidate).map_err(|_| "markdown.image_path")?;
    read_limited(file, MAX_IMAGE_BYTES).map_err(|_| "markdown.image_size")
}

enum FetchError {
    Blocked(String),
    Failed(&'static str),
}

fn same_origin(left: &reqwest::Url, right: &reqwest::Url) -> bool {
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
        .timeout(REMOTE_TIMEOUT)
        .build()
        .map_err(|_| FetchError::Failed("markdown.image_remote"))?;
    handle.block_on(async move {
        let mut current =
            reqwest::Url::parse(source).map_err(|_| FetchError::Failed("markdown.image_remote"))?;
        for redirect in 0..=REMOTE_REDIRECTS {
            if !matches!(current.scheme(), "http" | "https") {
                return Err(FetchError::Failed("markdown.image_remote"));
            }
            let mut response = client
                .get(current.clone())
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

fn decode_image(bytes: &[u8]) -> Result<LoadedImage, &'static str> {
    if svg::detect(bytes) {
        let decoded = svg::decode(bytes)?;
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
    reader.limits(limits);
    let decoded = reader.decode().map_err(|_| "markdown.image_decode")?;
    if u64::from(decoded.width()).saturating_mul(u64::from(decoded.height())) > MAX_IMAGE_PIXELS {
        return Err("markdown.image_pixels");
    }
    let display = if decoded.width().max(decoded.height()) > MAX_DISPLAY_EDGE {
        decoded.thumbnail(MAX_DISPLAY_EDGE, MAX_DISPLAY_EDGE)
    } else {
        decoded
    };
    let pixels = display.to_rgba8();
    let (width, height) = pixels.dimensions();
    Ok(LoadedImage::raster(pixels.into_raw(), width, height))
}

fn color(value: Option<[u8; 3]>) -> Color {
    value.map_or_else(Color::default, |[red, green, blue]| {
        Color::from_rgb_u8(red, green, blue)
    })
}

struct PreparedRun {
    text: String,
    foreground: Option<[u8; 3]>,
    background: Option<[u8; 3]>,
    bold: bool,
    dim: bool,
    italic: bool,
    underline: bool,
    inverse: bool,
    hidden: bool,
    strike: bool,
    overline: bool,
}

struct PreparedTableCell {
    styled: String,
    raw: String,
    header: bool,
    alignment: i32,
    link: String,
    image: Option<LoadedImage>,
    image_source: String,
    image_blocked: bool,
    image_error: bool,
}

#[derive(Clone)]
struct LoadedImage {
    data: Arc<[u8]>,
    width: u32,
    height: u32,
    key: u64,
}

impl LoadedImage {
    fn raster(pixels: Vec<u8>, width: u32, height: u32) -> Self {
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

fn slint_image(loaded: &LoadedImage) -> Image {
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

fn clear_slint_image_cache() {
    UI_IMAGE_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        cache.entries.clear();
        cache.order.clear();
        cache.bytes = 0;
    });
}

struct PreparedTabItem {
    title: String,
    index: i32,
    selected: bool,
}

struct PreparedBlock {
    kind: i32,
    level: i32,
    align: i32,
    indent: i32,
    quote: i32,
    grouped: bool,
    group_first: bool,
    group_last: bool,
    text: String,
    styled: String,
    anchor: String,
    link: String,
    control: i32,
    selected: bool,
    source: String,
    raw: String,
    source_start: i32,
    source_end: i32,
    marker: String,
    language: String,
    image: Option<LoadedImage>,
    image_width: i32,
    image_height: i32,
    image_width_request: i32,
    image_height_request: i32,
    image_width_percent: i32,
    image_max_width: i32,
    image_max_height: i32,
    image_max_width_percent: i32,
    run_start: i32,
    run_count: i32,
    line_start: i32,
    line_count: i32,
    table_cell_start: i32,
    table_cell_count: i32,
    table_columns: i32,
    table_row_count: i32,
    tab_item_start: i32,
    tab_item_count: i32,
}

struct Prepared {
    blocks: Vec<PreparedBlock>,
    runs: Vec<PreparedRun>,
    // 每个 ANSI 行在 runs 中的起始位置，行内容本身仍在 runs 中按序排列
    ansi_line_starts: Vec<i32>,
    table_cells: Vec<PreparedTableCell>,
    tab_items: Vec<PreparedTabItem>,
}

enum ImageOutcome {
    Loaded(LoadedImage),
    Blocked(String),
    Failed(&'static str),
}

enum ImageTarget {
    Block,
    Cell(usize),
}

struct ImageJob {
    block: usize,
    source: String,
    target: ImageTarget,
}

fn load_image(
    session: &Session,
    source: &str,
    runtime: Option<&tokio::runtime::Handle>,
) -> ImageOutcome {
    if let Some(cached) = session.cache.lock().unwrap().get(source) {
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
            session
                .cache
                .lock()
                .unwrap()
                .insert(source.to_owned(), image.clone());
            ImageOutcome::Loaded(image)
        }
        outcome => outcome,
    }
}

fn load_images(
    session: &Session,
    jobs: &[ImageJob],
    runtime: Option<&tokio::runtime::Handle>,
) -> Vec<ImageOutcome> {
    std::thread::scope(|scope| {
        let mut outcomes = Vec::with_capacity(jobs.len());
        for chunk in jobs.chunks(MAX_IMAGE_CONCURRENCY) {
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

fn prepare(rendered: parser::Rendered, session: &Session) -> Prepared {
    let mut source_blocks = rendered.blocks;
    let mut jobs = Vec::new();
    let mut cell_outcomes = HashMap::<(usize, usize), ImageOutcome>::new();
    let mut images = 0;
    for (index, block) in source_blocks.iter_mut().enumerate() {
        match block.kind {
            parser::IMAGE if !block.source.is_empty() => {
                images += 1;
                if images > MAX_IMAGES {
                    block.kind = IMAGE_ERROR;
                    block.text = "markdown.image_limit".to_owned();
                } else {
                    jobs.push(ImageJob {
                        block: index,
                        source: block.source.clone(),
                        target: ImageTarget::Block,
                    });
                }
            }
            parser::TABLE => {
                let mut position = 0;
                for cell in &mut block.table_cells {
                    if cell.image_source.is_empty() {
                        continue;
                    }
                    let current = position;
                    position += 1;
                    images += 1;
                    cell.image_position = Some(current);
                    if images > MAX_IMAGES {
                        cell_outcomes.insert(
                            (index, current),
                            ImageOutcome::Failed("markdown.image_limit"),
                        );
                    } else {
                        jobs.push(ImageJob {
                            block: index,
                            source: cell.image_source.clone(),
                            target: ImageTarget::Cell(current),
                        });
                    }
                }
            }
            _ => {}
        }
    }

    let runtime = tokio::runtime::Handle::try_current().ok();
    let mut loaded = (0..source_blocks.len()).map(|_| None).collect::<Vec<_>>();
    let outcomes = load_images(session, &jobs, runtime.as_ref());
    for (job, outcome) in jobs.into_iter().zip(outcomes) {
        match (job.target, outcome) {
            (ImageTarget::Cell(position), outcome) => {
                cell_outcomes.insert((job.block, position), outcome);
            }
            (ImageTarget::Block, ImageOutcome::Loaded(image)) => {
                loaded[job.block] = Some(image);
            }
            (ImageTarget::Block, ImageOutcome::Blocked(target)) => {
                source_blocks[job.block].kind = IMAGE_BLOCKED;
                source_blocks[job.block].source = target;
            }
            (ImageTarget::Block, ImageOutcome::Failed(reason)) => {
                source_blocks[job.block].kind = IMAGE_ERROR;
                source_blocks[job.block].text = reason.to_owned();
            }
        }
    }

    let mut blocks = Vec::with_capacity(source_blocks.len());
    let mut runs = Vec::new();
    let mut ansi_line_starts = Vec::new();
    let mut table_cells = Vec::new();
    let mut tab_items = Vec::new();
    for (index, block) in source_blocks.into_iter().enumerate() {
        let image = loaded[index].take();
        let (image_width, image_height) = image
            .as_ref()
            .map_or((0, 0), |image| (image.width as i32, image.height as i32));
        let run_start = runs.len() as i32;
        let line_start = ansi_line_starts.len() as i32;
        if block.kind == parser::ANSI {
            ansi_line_starts.push(runs.len() as i32);
            for span in &block.ansi {
                if span.text.contains('\n') {
                    ansi_line_starts.push(runs.len() as i32);
                }
                runs.push(PreparedRun {
                    text: span.text.clone(),
                    foreground: span.foreground,
                    background: span.background,
                    bold: span.bold,
                    dim: span.dim,
                    italic: span.italic,
                    underline: span.underline,
                    inverse: span.inverse,
                    hidden: span.hidden,
                    strike: span.strike,
                    overline: span.overline,
                });
            }
            ansi_line_starts.push(runs.len() as i32);
        } else {
            for span in &block.ansi {
                runs.push(PreparedRun {
                    text: span.text.clone(),
                    foreground: span.foreground,
                    background: span.background,
                    bold: span.bold,
                    dim: span.dim,
                    italic: span.italic,
                    underline: span.underline,
                    inverse: span.inverse,
                    hidden: span.hidden,
                    strike: span.strike,
                    overline: span.overline,
                });
            }
        }
        let line_count = (ansi_line_starts.len() as i32 - line_start).saturating_sub(1);
        let run_count = block.ansi.len() as i32;
        let table_cell_start = table_cells.len() as i32;
        let table_cell_count = block.table_cells.len() as i32;
        let block_index = index;
        for cell in block.table_cells {
            let outcome = cell
                .image_position
                .and_then(|position| cell_outcomes.remove(&(block_index, position)));
            let (image, image_source, image_blocked, image_error) = match outcome {
                Some(ImageOutcome::Loaded(image)) => (Some(image), cell.image_source, false, false),
                Some(ImageOutcome::Blocked(target)) => (None, target, true, false),
                Some(ImageOutcome::Failed(_)) => (None, cell.image_source, false, true),
                None => (None, cell.image_source, false, false),
            };
            table_cells.push(PreparedTableCell {
                styled: cell.styled,
                raw: cell.raw,
                header: cell.header,
                alignment: cell.alignment,
                link: cell.link,
                image,
                image_source,
                image_blocked,
                image_error,
            });
        }
        let table_row_count = if block.table_columns > 0 {
            table_cell_count / block.table_columns
        } else {
            0
        };
        let tab_item_start = tab_items.len() as i32;
        let tab_item_count = block.tab_items.len() as i32;
        for item in block.tab_items {
            tab_items.push(PreparedTabItem {
                title: item.title,
                index: item.index,
                selected: item.selected,
            });
        }
        blocks.push(PreparedBlock {
            kind: block.kind,
            level: block.level,
            align: block.align,
            indent: block.indent,
            quote: block.quote,
            grouped: block.group != 0,
            group_first: block.group_first,
            group_last: block.group_last,
            text: block.text,
            styled: block.styled,
            anchor: block.anchor,
            link: block.link,
            control: block.control,
            selected: block.selected,
            source: block.source,
            raw: block.raw,
            source_start: block.source_start.min(i32::MAX as usize) as i32,
            source_end: block.source_end.min(i32::MAX as usize) as i32,
            marker: block.marker,
            language: block.language,
            image,
            image_width,
            image_height,
            image_width_request: block.image_width_request,
            image_height_request: block.image_height_request,
            image_width_percent: block.image_width_percent,
            image_max_width: block.image_max_width,
            image_max_height: block.image_max_height,
            image_max_width_percent: block.image_max_width_percent,
            run_start,
            run_count,
            line_start,
            line_count,
            table_cell_start,
            table_cell_count,
            table_columns: block.table_columns,
            table_row_count,
            tab_item_start,
            tab_item_count,
        });
    }
    Prepared {
        blocks,
        runs,
        ansi_line_starts,
        table_cells,
        tab_items,
    }
}

fn apply_prepared(app: &AppWindow, prepared: Prepared) {
    let runs = prepared
        .runs
        .into_iter()
        .map(|run| MarkdownRun {
            text: run.text.into(),
            foreground: color(run.foreground),
            background: color(run.background),
            has_foreground: run.foreground.is_some(),
            has_background: run.background.is_some(),
            bold: run.bold,
            dim: run.dim,
            italic: run.italic,
            underline: run.underline,
            inverse: run.inverse,
            hidden: run.hidden,
            strike: run.strike,
            overline: run.overline,
        })
        .collect();
    let table_cells = prepared
        .table_cells
        .into_iter()
        .map(|cell| {
            let cell_image = cell.image.as_ref().map(slint_image).unwrap_or_default();
            let has_image = cell.image.is_some();
            let styled = if cell.styled.is_empty() {
                StyledText::from_plain_text("")
            } else {
                StyledText::from_markdown(&cell.styled)
                    .unwrap_or_else(|_| StyledText::from_plain_text(""))
            };
            MarkdownTableCell {
                styled,
                raw: cell.raw.into(),
                header: cell.header,
                alignment: cell.alignment,
                link: cell.link.into(),
                image: cell_image,
                has_image,
                image_source: cell.image_source.into(),
                image_blocked: cell.image_blocked,
                image_error: cell.image_error,
            }
        })
        .collect();
    let tab_items = prepared
        .tab_items
        .into_iter()
        .map(|item| MarkdownTabItem {
            title: item.title.into(),
            index: item.index,
            selected: item.selected,
        })
        .collect();
    let blocks = prepared
        .blocks
        .into_iter()
        .map(|block| {
            let image = block.image.as_ref().map(slint_image).unwrap_or_default();
            let styled = if block.styled.is_empty() {
                StyledText::from_plain_text(&block.text)
            } else {
                StyledText::from_markdown(&block.styled)
                    .unwrap_or_else(|_| StyledText::from_plain_text(&block.text))
            };
            MarkdownBlock {
                kind: block.kind,
                level: block.level,
                align: block.align,
                indent: block.indent,
                quote: block.quote,
                grouped: block.grouped,
                group_first: block.group_first,
                group_last: block.group_last,
                text: block.text.into(),
                styled,
                anchor: block.anchor.into(),
                link: block.link.into(),
                control: block.control,
                selected: block.selected,
                checked: block.marker == "☑",
                source: block.source.into(),
                raw: block.raw.into(),
                source_start: block.source_start,
                source_end: block.source_end,
                marker: block.marker.into(),
                language: block.language.into(),
                image,
                image_width: block.image_width,
                image_height: block.image_height,
                image_width_request: block.image_width_request,
                image_height_request: block.image_height_request,
                image_width_percent: block.image_width_percent,
                image_max_width: block.image_max_width,
                image_max_height: block.image_max_height,
                image_max_width_percent: block.image_max_width_percent,
                run_start: block.run_start,
                run_count: block.run_count,
                line_start: block.line_start,
                line_count: block.line_count,
                table_cell_start: block.table_cell_start,
                table_cell_count: block.table_cell_count,
                table_columns: block.table_columns,
                table_row_count: block.table_row_count,
                tab_item_start: block.tab_item_start,
                tab_item_count: block.tab_item_count,
            }
        })
        .collect();
    let tool = app.global::<MarkdownTool>();
    tool.set_runs(model(runs));
    tool.set_ansi_line_starts(model(prepared.ansi_line_starts));
    tool.set_table_cells(model(table_cells));
    tool.set_tab_items(model(tab_items));
    tool.set_blocks(model(blocks));
}

fn request_render(app: &AppWindow, jobs: &Jobs, session: &SharedSession) {
    let tool = app.global::<MarkdownTool>();
    let source = tool.get_text().to_string();
    let forum = tool.get_forum();
    let ansi = tool.get_ansi();
    let revision = tool.get_revision();
    let snapshot = {
        let session = session.lock().unwrap();
        Session {
            base: session.base.clone(),
            remote_allowed: session.remote_allowed.clone(),
            view: ViewState {
                collapsed: session.view.collapsed.clone(),
                tabs: session.view.tabs.clone(),
            },
            cache: session.cache.clone(),
        }
    };
    tool.set_parsing(true);
    tool.set_issue(Default::default());
    let weak = app.as_weak();
    jobs.run(
        "markdown.preview",
        move |token| {
            token.check()?;
            let rendered = parser::parse(&source, forum, ansi, &snapshot.view)
                .map_err(|_| Issue::new("markdown.too_complex"))?;
            token.check()?;
            Ok(prepare(rendered, &snapshot))
        },
        move |_app, result| {
            let Some(app) = weak.upgrade() else { return };
            let tool = app.global::<MarkdownTool>();
            if tool.get_revision() != revision
                || tool.get_forum() != forum
                || tool.get_ansi() != ansi
            {
                return;
            }
            tool.set_parsing(false);
            match result {
                Ok(prepared) => apply_prepared(&app, prepared),
                Err(issue) => tool.set_issue(issue.text(&app)),
            }
        },
    );
}

fn bump_and_render(app: &AppWindow, jobs: &Jobs, session: &SharedSession) {
    let tool = app.global::<MarkdownTool>();
    tool.set_revision(tool.get_revision().wrapping_add(1));
    tool.set_issue(Default::default());
    request_render(app, jobs, session);
}

fn syntax_replacement(
    app: &AppWindow,
    text: &str,
    anchor: i32,
    cursor: i32,
    kind: i32,
) -> MarkdownEdit {
    let start = text.floor_char_boundary((anchor.min(cursor).max(0) as usize).min(text.len()));
    let end = text.floor_char_boundary((anchor.max(cursor).max(0) as usize).min(text.len()));
    let selected = &text[start..end];
    let placeholder = || {
        if selected.is_empty() {
            tr(app, "markdown.placeholder").to_string()
        } else {
            selected.to_owned()
        }
    };
    let wrapped = |left: &str, right: &str| format!("{left}{}{right}", placeholder());
    let prefixed = |prefix: &str| {
        let body = if selected.is_empty() {
            tr(app, "markdown.placeholder").to_string()
        } else {
            selected.to_owned()
        };
        body.split('\n')
            .map(|line| format!("{prefix}{line}"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let replacement = match kind {
        0 => prefixed("# "),
        1 => wrapped("**", "**"),
        2 => wrapped("*", "*"),
        3 => wrapped("~~", "~~"),
        4 => wrapped("`", "`"),
        5 => format!(
            "[{}](https://)",
            if selected.is_empty() {
                tr(app, "markdown.placeholder")
            } else {
                selected.into()
            }
        ),
        6 => format!(
            "![{}](images/example.png)",
            if selected.is_empty() {
                tr(app, "markdown.placeholder")
            } else {
                selected.into()
            }
        ),
        7 => prefixed("> "),
        8 => prefixed("- "),
        9 => prefixed("1. "),
        10 => prefixed("- [ ] "),
        11 => format!(
            "| {} | {} |\n| --- | --- |\n| {} | {} |",
            tr(app, "markdown.insert_column_one"),
            tr(app, "markdown.insert_column_two"),
            placeholder(),
            placeholder()
        ),
        12 => "\n---\n".to_owned(),
        13 => format!("> [!NOTE]\n> {}", placeholder()),
        14 => format!("> [!TIP]\n> {}", placeholder()),
        15 => format!("> [!IMPORTANT]\n> {}", placeholder()),
        16 => format!("> [!WARNING]\n> {}", placeholder()),
        17 => format!("> [!CRITICAL]\n> {}", placeholder()),
        18 => format!(
            "::: details {}\n{}\n:::",
            tr(app, "markdown.details"),
            placeholder()
        ),
        19 => {
            let placeholder = placeholder();
            let snippet = format!(
                ":::: tabs\n::: tab-item {}\n{}\n:::\n::: tab-item {}\n{}\n:::\n::::",
                tr(app, "markdown.insert_tab_one"),
                placeholder,
                tr(app, "markdown.insert_tab_two"),
                placeholder
            );
            if let Some(insertion) = parser::tabs_insertion(text, start, end, &snippet) {
                return MarkdownEdit {
                    start: insertion.start as i32,
                    end: insertion.end as i32,
                    replacement: insertion.text.into(),
                    anchor: insertion.anchor as i32,
                    cursor: insertion.cursor as i32,
                };
            }
            snippet
        }
        20 => format!("```ansi\n\\x1b[1;32m{}\\x1b[0m\n```", placeholder()),
        _ => String::new(),
    };
    let cursor = start + replacement.len();
    MarkdownEdit {
        start: start as i32,
        end: end as i32,
        replacement: replacement.into(),
        anchor: start as i32,
        cursor: cursor as i32,
    }
}

fn invalid_edit(key: &str) -> MarkdownEdit {
    MarkdownEdit {
        start: -1,
        end: -1,
        replacement: key.into(),
        anchor: -1,
        cursor: -1,
    }
}

fn separated_insertion(text: &str, position: usize, replacement: String) -> MarkdownEdit {
    let position = text
        .floor_char_boundary(position.min(text.len()))
        .min(text.len());
    let before = &text[..position];
    let after = &text[position..];
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let before_double = before.ends_with("\n\n") || before.ends_with("\r\n\r\n");
    let before_single = before.ends_with('\n');
    let after_double = after.starts_with("\n\n") || after.starts_with("\r\n\r\n");
    let after_single = after.starts_with('\n') || after.starts_with("\r\n");
    let leading = if position == 0 || before_double {
        ""
    } else if before_single {
        newline
    } else {
        if text.contains("\r\n") {
            "\r\n\r\n"
        } else {
            "\n\n"
        }
    };
    let trailing = if position == text.len() || after_double {
        ""
    } else if after_single {
        newline
    } else {
        if text.contains("\r\n") {
            "\r\n\r\n"
        } else {
            "\n\n"
        }
    };
    let anchor = position + leading.len();
    let cursor = anchor + replacement.len();
    MarkdownEdit {
        start: position as i32,
        end: position as i32,
        replacement: format!("{leading}{replacement}{trailing}").into(),
        anchor: anchor as i32,
        cursor: cursor as i32,
    }
}

fn preview_insertion(app: &AppWindow, text: &str, position: i32, kind: i32) -> MarkdownEdit {
    let position = text
        .floor_char_boundary((position.max(0) as usize).min(text.len()))
        .min(text.len());
    let edit = syntax_replacement(app, text, position as i32, position as i32, kind);
    if edit.start != position as i32 || edit.end != position as i32 {
        return edit;
    }
    separated_insertion(text, position, edit.replacement.to_string())
}

fn table_size(rows: &str, columns: &str) -> Result<(usize, usize), &'static str> {
    let parse = |value: &str| {
        let value = value.trim();
        (!value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| value.parse::<usize>().ok())
            .flatten()
    };
    let rows = parse(rows).filter(|rows| (1..=TABLE_ROWS).contains(rows));
    let columns = parse(columns).filter(|columns| (1..=TABLE_COLUMNS).contains(columns));
    let (Some(rows), Some(columns)) = (rows, columns) else {
        return Err("markdown.table_range");
    };
    if rows.saturating_mul(columns) > TABLE_CELLS {
        return Err("markdown.table_limit");
    }
    Ok((rows, columns))
}

fn table_insertion(
    app: &AppWindow,
    text: &str,
    start: i32,
    end: i32,
    rows: &str,
    columns: &str,
) -> MarkdownEdit {
    let (rows, columns) = match table_size(rows, columns) {
        Ok(size) => size,
        Err(key) => return invalid_edit(key),
    };
    let heading = tr(app, "markdown.table_column");
    let headers = (1..=columns)
        .map(|column| heading.replace("{number}", &column.to_string()))
        .collect::<Vec<_>>();
    let empty = (0..columns)
        .map(|_| String::new())
        .collect::<Vec<_>>()
        .join(" | ");
    let mut lines = vec![
        format!("| {} |", headers.join(" | ")),
        format!("| {} |", vec!["---"; columns].join(" | ")),
    ];
    lines.extend((1..rows).map(|_| format!("| {empty} |")));
    let start = text
        .floor_char_boundary((start.max(0) as usize).min(text.len()))
        .min(text.len());
    let end = text
        .floor_char_boundary((end.max(0) as usize).min(text.len()))
        .min(text.len());
    let (start, end) = (start.min(end), start.max(end));
    let replacement = lines.join("\n");
    if start == end {
        return separated_insertion(text, start, replacement);
    }
    let cursor = start.saturating_add(replacement.len());
    MarkdownEdit {
        start: start as i32,
        end: end as i32,
        replacement: replacement.into(),
        anchor: start as i32,
        cursor: cursor as i32,
    }
}

fn table_replacement(
    text: &str,
    start: i32,
    end: i32,
    row: i32,
    column: i32,
    action: i32,
    value: &str,
) -> MarkdownEdit {
    let (Ok(start), Ok(end), Ok(row), Ok(column)) = (
        usize::try_from(start),
        usize::try_from(end),
        usize::try_from(row),
        usize::try_from(column),
    ) else {
        return invalid_edit("tool.invalid");
    };
    let Some(edit) = table::edit(text, start, end, row, column, action, value) else {
        return invalid_edit("tool.invalid");
    };
    let cursor = edit.start.saturating_add(edit.replacement.len());
    MarkdownEdit {
        start: edit.start as i32,
        end: edit.end as i32,
        replacement: edit.replacement.into(),
        anchor: edit.start as i32,
        cursor: cursor as i32,
    }
}

fn toggle_task_edit(text: &str, start: i32, end: i32, checked: bool) -> MarkdownEdit {
    let (Ok(start), Ok(end)) = (usize::try_from(start), usize::try_from(end)) else {
        return invalid_edit("tool.invalid");
    };
    if start > end
        || end > text.len()
        || !text.is_char_boundary(start)
        || !text.is_char_boundary(end)
    {
        return invalid_edit("tool.invalid");
    }
    let line_start = text[..start].rfind('\n').map_or(0, |index| index + 1);
    let line_end = text[start..]
        .find('\n')
        .map_or(text.len(), |offset| start + offset);
    let line = &text[line_start..line_end];
    let marker = if checked {
        line.find("[x]").or_else(|| line.find("[X]"))
    } else {
        line.find("[ ]")
    };
    let Some(marker) = marker else {
        return invalid_edit("tool.invalid");
    };
    let start = line_start + marker;
    let end = start + 3;
    MarkdownEdit {
        start: start as i32,
        end: end as i32,
        replacement: if checked { "[ ]" } else { "[x]" }.into(),
        anchor: start as i32,
        cursor: end as i32,
    }
}

fn open_path(app: &AppWindow, jobs: &Jobs, session: &SharedSession, path: PathBuf) {
    let encoding = app.global::<MarkdownTool>().get_encoding();
    let shared = session.clone();
    jobs.run(
        "markdown.open",
        move |token| {
            token.check()?;
            let canonical = crate::tools::network::file_share::path::canonical_selection(&path)
                .map_err(|_| Issue::new("tool.read"))?;
            let base = canonical
                .parent()
                .ok_or_else(|| Issue::new("tool.read"))?
                .to_path_buf();
            let name = canonical
                .file_name()
                .and_then(|name| name.to_str())
                .filter(|name| validate_component(name))
                .ok_or_else(|| Issue::new("tool.read"))?;
            let file =
                open_verified(&base, &base.join(name)).map_err(|_| Issue::new("tool.read"))?;
            let bytes = read_limited(file, TEXT_LIMIT).map_err(|_| Issue::new("tool.limit"))?;
            token.check()?;
            let data = if encoding == 0 {
                bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes)
            } else {
                &bytes
            };
            let text = decode(data, encoding)?;
            if text.len() > TEXT_LIMIT {
                return Err(Issue::new("tool.limit"));
            }
            Ok((text, base))
        },
        move |app, result| match result {
            Ok((text, base)) => {
                {
                    let mut current = shared.lock().unwrap();
                    current.base = Some(base);
                    current.remote_allowed.clear();
                    current.view = ViewState::default();
                    current.cache.lock().unwrap().clear();
                }
                clear_slint_image_cache();
                app.global::<EditorBus>()
                    .invoke_deliver("markdown".into(), text.into());
            }
            Err(issue) => issue.show(app),
        },
    );
}

fn export(app: &AppWindow, jobs: &Jobs) {
    let tool = app.global::<MarkdownTool>();
    let Some(mut path) = rfd::FileDialog::new()
        .set_file_name("document.md")
        .add_filter(tr(app, "markdown.filter"), &["md", "markdown"])
        .save_file()
    else {
        return;
    };
    if path.extension().is_none() {
        path.set_extension("md");
    }
    let text = tool.get_text().to_string();
    let encoding = tool.get_encoding();
    jobs.run(
        "markdown.export",
        move |token| {
            let bytes = encode(&text, encoding)?;
            token.check()?;
            save(&path, &bytes)
        },
        |app, result| match result {
            Ok(()) => app
                .global::<Tools>()
                .invoke_notice(tr(app, "markdown.exported")),
            Err(issue) => issue.show(app),
        },
    );
}

pub(crate) fn install(app: &AppWindow, jobs: &Jobs, preferences: &MarkdownSettings) {
    let session = SharedSession::new(Mutex::new(Session::default()));
    let tool = app.global::<MarkdownTool>();
    tool.set_view(preferences.view as i32);
    tool.set_forum(preferences.forum);
    tool.set_ansi(preferences.ansi);
    tool.set_encoding(0);

    tool.on_byte_length(move |text| text.len() as i32);
    let weak = app.as_weak();
    tool.on_syntax(move |anchor, cursor, kind| {
        weak.upgrade().map_or_else(
            || {
                let start = anchor.min(cursor).max(0);
                MarkdownEdit {
                    start,
                    end: start,
                    replacement: "".into(),
                    anchor: start,
                    cursor: start,
                }
            },
            |app| {
                syntax_replacement(
                    &app,
                    app.global::<MarkdownTool>().get_text().as_str(),
                    anchor,
                    cursor,
                    kind,
                )
            },
        )
    });
    let weak = app.as_weak();
    tool.on_insert_at(move |position, kind| {
        weak.upgrade().map_or_else(
            || invalid_edit("tool.invalid"),
            |app| {
                preview_insertion(
                    &app,
                    app.global::<MarkdownTool>().get_text().as_str(),
                    position,
                    kind,
                )
            },
        )
    });
    let weak = app.as_weak();
    tool.on_create_table(move |start, end, rows, columns| {
        weak.upgrade().map_or_else(
            || invalid_edit("tool.invalid"),
            |app| {
                table_insertion(
                    &app,
                    app.global::<MarkdownTool>().get_text().as_str(),
                    start,
                    end,
                    rows.as_str(),
                    columns.as_str(),
                )
            },
        )
    });
    let weak = app.as_weak();
    tool.on_edit_table(move |start, end, row, column, action, value| {
        weak.upgrade().map_or_else(
            || invalid_edit("tool.invalid"),
            |app| {
                table_replacement(
                    app.global::<MarkdownTool>().get_text().as_str(),
                    start,
                    end,
                    row,
                    column,
                    action,
                    value.as_str(),
                )
            },
        )
    });
    let weak = app.as_weak();
    let reads = jobs.clone();
    tool.on_invalidate(move || {
        if let Some(app) = weak.upgrade() {
            reads.cancel("markdown.preview");
            let tool = app.global::<MarkdownTool>();
            tool.set_parsing(false);
            tool.set_revision(tool.get_revision().wrapping_add(1));
            tool.set_issue(Default::default());
        }
    });
    let weak = app.as_weak();
    let reads = jobs.clone();
    let shared = session.clone();
    tool.on_render(move || {
        if let Some(app) = weak.upgrade() {
            request_render(&app, &reads, &shared);
        }
    });
    let weak = app.as_weak();
    let reads = jobs.clone();
    let export_weak = weak.clone();
    let export_reads = reads.clone();
    tool.on_export(move || {
        if let Some(app) = export_weak.upgrade() {
            export(&app, &export_reads);
        }
    });
    let shared = session.clone();
    let reset_shared = shared.clone();
    tool.on_reset_session(move || {
        let mut session = reset_shared.lock().unwrap();
        session.base = None;
        session.remote_allowed.clear();
        session.view = ViewState::default();
        session.cache.lock().unwrap().clear();
        clear_slint_image_cache();
    });
    let toggle_task_weak = weak.clone();
    tool.on_toggle_task(move |start, end, checked| {
        let text = toggle_task_weak.upgrade().map_or_else(String::new, |app| {
            app.global::<MarkdownTool>().get_text().to_string()
        });
        if text.is_empty() {
            return invalid_edit("tool.invalid");
        }
        toggle_task_edit(&text, start, end, checked)
    });
    let toggle_weak = weak.clone();
    let toggle_reads = reads.clone();
    let toggle_shared = shared.clone();
    tool.on_toggle(move |control, expanded| {
        toggle_shared
            .lock()
            .unwrap()
            .view
            .collapsed
            .insert(control, !expanded);
        if let Some(app) = toggle_weak.upgrade() {
            bump_and_render(&app, &toggle_reads, &toggle_shared);
        }
    });
    let weak = app.as_weak();
    let reads = jobs.clone();
    let shared = session.clone();
    tool.on_select_tab(move |control, index| {
        shared.lock().unwrap().view.tabs.insert(control, index);
        if let Some(app) = weak.upgrade() {
            bump_and_render(&app, &reads, &shared);
        }
    });
    let weak = app.as_weak();
    tool.on_follow_link(move |target| {
        let Some(app) = weak.upgrade() else { return };
        let target = target.to_string();
        if let Some(anchor) = local_anchor(&target) {
            let tool = app.global::<MarkdownTool>();
            tool.set_target_anchor(anchor.into());
            tool.set_anchor_request(tool.get_anchor_request().wrapping_add(1));
            return;
        }
        let valid = reqwest::Url::parse(&target)
            .ok()
            .is_some_and(|url| matches!(url.scheme(), "http" | "https"));
        if valid {
            if open::that(&target).is_err() {
                app.global::<Tools>()
                    .invoke_notice(tr(&app, "markdown.link_failed"));
            }
        } else {
            app.global::<Tools>()
                .invoke_notice(tr(&app, "markdown.link_blocked"));
        }
    });
    let weak = app.as_weak();
    let reads = jobs.clone();
    let shared = session.clone();
    tool.on_allow_image(move |source| {
        if !remote_url(&source) {
            return;
        }
        shared
            .lock()
            .unwrap()
            .remote_allowed
            .insert(source.to_string());
        if let Some(app) = weak.upgrade() {
            bump_and_render(&app, &reads, &shared);
        }
    });
    let shared = session.clone();
    let dispatch = jobs.clone();
    jobs.on_files("markdown", move |app, paths| {
        if let [path] = paths.as_slice() {
            open_path(app, &dispatch, &shared, path.clone());
        } else {
            Issue::new("tool.single").show(app);
        }
    });
}

pub(crate) fn sync_preferences(app: &AppWindow, preferences: &MarkdownSettings) {
    let tool = app.global::<MarkdownTool>();
    tool.set_view(preferences.view as i32);
    tool.set_forum(preferences.forum);
    tool.set_ansi(preferences.ansi);
}

pub(crate) fn update_preferences(app: &AppWindow, preferences: &mut MarkdownSettings) {
    let tool = app.global::<MarkdownTool>();
    if (0..=2).contains(&tool.get_view()) {
        preferences.view = tool.get_view() as u8;
    }
    preferences.forum = tool.get_forum();
    preferences.ansi = tool.get_ansi();
}

pub(crate) fn self_check() -> Result<(), Issue> {
    let _ = parser::parse(
        "# 自检\n\n> [!NOTE]\n> **Markdown**\n\n```ansi\n\\x1b[31mANSI\\x1b[0m\n```",
        true,
        true,
        &ViewState::default(),
    )
    .map_err(|_| Issue::new("markdown.self_check"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_resources_reject_absolute_traversal_and_encoded_separators() {
        assert!(safe_components("images/a%20b.png").is_some());
        for invalid in [
            "",
            "../secret.png",
            "a/../../secret.png",
            "/absolute.png",
            "C:/absolute.png",
            "..\\secret.png",
            "%2e%2e/secret.png",
            "a%5cb.png",
            "file:///secret.png",
        ] {
            assert!(safe_components(invalid).is_none(), "{invalid}");
        }
    }

    #[test]
    fn remote_requests_require_an_explicit_http_source() {
        assert!(remote_url("https://example.org/a.png"));
        assert!(remote_url("HTTP://example.org/a.png"));
        assert!(!remote_url("file:///a.png"));
        assert!(!remote_url("data:image/png;base64,AA=="));
        assert!(!remote_url("javascript:alert(1)"));
    }

    #[test]
    fn redirect_origin_compares_scheme_host_port_and_credentials() {
        let base = reqwest::Url::parse("https://example.org/a.png").unwrap();
        assert!(same_origin(
            &base,
            &reqwest::Url::parse("https://example.org/other.png").unwrap()
        ));
        assert!(same_origin(
            &base,
            &reqwest::Url::parse("https://example.org:443/other.png").unwrap()
        ));
        assert!(!same_origin(
            &base,
            &reqwest::Url::parse("http://example.org/a.png").unwrap()
        ));
        assert!(!same_origin(
            &base,
            &reqwest::Url::parse("https://cdn.example.org/a.png").unwrap()
        ));
        assert!(!same_origin(
            &base,
            &reqwest::Url::parse("https://example.org:8443/a.png").unwrap()
        ));
        assert!(!same_origin(
            &base,
            &reqwest::Url::parse("https://user:pass@example.org/a.png").unwrap()
        ));
    }

    #[test]
    fn local_anchors_decode_utf8_fragments() {
        assert_eq!(local_anchor("#%E6%A0%87%E9%A2%98").as_deref(), Some("标题"));
        assert_eq!(local_anchor("#章节").as_deref(), Some("章节"));
        assert!(local_anchor("https://example.org/#section").is_none());
    }

    #[test]
    fn invalid_image_payloads_are_reported_without_panicking() {
        assert!(decode_image(b"not an image").is_err());
    }

    #[test]
    fn ansi_blocks_record_every_line_range() {
        let source = "```ansi\n\\x1b[31m红\\x1b[0m\n\\x1b[32m绿\\x1b[0m\n```\n";
        let rendered = parser::parse(source, false, true, &parser::ViewState::default()).unwrap();
        let prepared = prepare(rendered, &Session::default());
        let block = prepared
            .blocks
            .iter()
            .find(|block| block.kind == parser::ANSI)
            .unwrap();
        assert_eq!(block.line_count, 2);
        let first = block.line_start as usize;
        let starts = &prepared.ansi_line_starts[first..first + 3];
        assert_eq!(starts, [0, 1, 3]);
        assert!(
            prepared.runs
                [block.run_start as usize..block.run_start as usize + block.run_count as usize]
                .iter()
                .any(|run| run.text == "\n")
        );
    }

    #[test]
    fn valid_png_images_decode_to_rgba_pixels() {
        let mut bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(&[12, 34, 56, 78]).unwrap();
        }
        let image = decode_image(&bytes).unwrap();
        assert_eq!((image.width, image.height), (1, 1));
        assert_eq!(&*image.data, [12, 34, 56, 78]);
    }

    #[test]
    fn ico_images_decode_to_rgba_pixels() {
        let image = decode_image(include_bytes!("../../../../assets/icons/app.ico")).unwrap();
        assert!(image.width > 0 && image.height > 0);
        assert_eq!(
            image.data.len(),
            image.width as usize * image.height as usize * 4
        );
    }

    #[test]
    fn svg_images_decode_to_static_rgba_pixels() {
        let image = decode_image(
            br##"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="2"><rect width="2" height="2" fill="rgba(255,0,0,0.5)"/></svg>"##,
        )
        .unwrap();
        assert_eq!(image.data.len(), 2 * 2 * 4);
        assert!(image.data[0] > 200);
        assert!(image.data[3].abs_diff(128) <= 2);

        let animated_markup = decode_image(
            br##"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="2"><rect width="2" height="2" fill="red"><animate attributeName="opacity" values="1;0;1" dur="1s" repeatCount="indefinite"/></rect></svg>"##,
        )
        .unwrap();
        assert_eq!(animated_markup.data.len(), 2 * 2 * 4);
    }

    #[test]
    fn task_toggle_edits_only_the_checkbox_marker() {
        let unchecked = "- [ ] 未完成\n";
        let edit = toggle_task_edit(unchecked, 2, unchecked.len() as i32 - 1, false);
        assert_eq!(
            (edit.start, edit.end, edit.replacement.as_str()),
            (2, 5, "[x]")
        );
        let checked = "- [X] 已完成\n";
        let edit = toggle_task_edit(checked, 2, checked.len() as i32 - 1, true);
        assert_eq!(
            (edit.start, edit.end, edit.replacement.as_str()),
            (2, 5, "[ ]")
        );
    }

    #[test]
    fn failed_table_images_leave_the_table_and_alt_text_intact() {
        let rendered = parser::parse(
            "| 名称 | 图片 |\n| --- | --- |\n| A | ![替代](missing.png) |\n",
            false,
            false,
            &parser::ViewState::default(),
        )
        .unwrap();
        let prepared = prepare(rendered, &Session::default());
        assert_eq!(prepared.blocks.len(), 1);
        assert_eq!(prepared.blocks[0].kind, parser::TABLE);
        assert!(prepared.table_cells[3].image.is_none());
        assert_eq!(prepared.table_cells[3].styled, "替代");
        assert!(prepared.table_cells[3].image_error);
    }

    #[test]
    fn blocked_table_images_keep_their_source_for_authorization() {
        let source = "https://example.org/picture.png";
        let rendered = parser::parse(
            &format!("| 图片 |\n| --- |\n| ![替代]({source}) |\n"),
            false,
            false,
            &parser::ViewState::default(),
        )
        .unwrap();
        let prepared = prepare(rendered, &Session::default());
        let cell = &prepared.table_cells[1];
        assert!(cell.image.is_none());
        assert!(cell.image_blocked);
        assert_eq!(cell.image_source, source);
        assert_eq!(cell.styled, "替代");
    }

    #[test]
    fn image_cache_reuses_decoded_images_without_base_or_runtime() {
        let session = Session::default();
        let source = "https://example.org/cached.png";
        session.cache.lock().unwrap().insert(
            source.to_owned(),
            LoadedImage::raster(vec![1, 2, 3, 4], 1, 1),
        );
        let ImageOutcome::Loaded(loaded) = load_image(&session, source, None) else {
            panic!("缓存命中应直接返回已解码图片");
        };
        assert_eq!((loaded.width, loaded.height), (1, 1));
        assert_eq!(&*loaded.data, [1, 2, 3, 4]);
        assert!(matches!(
            load_image(&session, "https://example.org/other.png", None),
            ImageOutcome::Blocked(_)
        ));
    }

    #[test]
    fn table_dimensions_are_strict_and_bounded() {
        assert_eq!(table_size("3", "4"), Ok((3, 4)));
        assert_eq!(table_size(" 1 ", "64"), Ok((1, 64)));
        for invalid in [
            ("0", "2"),
            ("257", "2"),
            ("2", "65"),
            ("2x", "2"),
            ("", "2"),
        ] {
            assert_eq!(
                table_size(invalid.0, invalid.1),
                Err("markdown.table_range")
            );
        }
        assert_eq!(table_size("256", "64"), Ok((256, 64)));
    }

    #[test]
    fn separated_insertion_adds_blank_lines_and_preserves_crlf() {
        let edit = separated_insertion("# A", 3, "# B".to_owned());
        assert_eq!(edit.replacement.as_str(), "\n\n# B");
        assert_eq!((edit.start, edit.end), (3, 3));
        let edit = separated_insertion("# A\r\nbody", 5, "# B".to_owned());
        assert_eq!(edit.replacement.as_str(), "\r\n# B\r\n\r\n");
        assert_eq!((edit.anchor, edit.cursor), (7, 10));
    }
}
