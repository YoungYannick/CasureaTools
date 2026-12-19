mod ansi;
mod parser;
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
    header::{CONTENT_LENGTH, CONTENT_TYPE, LOCATION},
    redirect::Policy,
};
use slint::{Color, ComponentHandle, Image, SharedPixelBuffer, StyledText};
use std::{
    collections::HashSet,
    fs::File,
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

const IMAGE_BLOCKED: i32 = 13;
const IMAGE_ERROR: i32 = 14;

#[derive(Default)]
struct Session {
    base: Option<PathBuf>,
    remote_allowed: HashSet<String>,
    view: ViewState,
}

type SharedSession = Arc<Mutex<Session>>;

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
            let media_type = response
                .headers()
                .get(CONTENT_TYPE)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.split(';').next())
                .map(str::trim)
                .unwrap_or_default();
            if !media_type.starts_with("image/") {
                return Err(FetchError::Failed("markdown.image_type"));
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

fn decode_image(bytes: &[u8]) -> Result<(Vec<u8>, u32, u32), &'static str> {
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
    Ok((pixels.into_raw(), width, height))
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
}

struct PreparedTabItem {
    title: String,
    index: i32,
    selected: bool,
}

struct PreparedBlock {
    kind: i32,
    level: i32,
    indent: i32,
    quote: i32,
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
    image: Option<(Vec<u8>, u32, u32)>,
    image_width: i32,
    image_height: i32,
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
    Loaded(Vec<u8>, u32, u32),
    Blocked(String),
    Failed(&'static str),
}

fn load_image(
    session: &Session,
    source: &str,
    runtime: Option<&tokio::runtime::Handle>,
) -> ImageOutcome {
    if remote_url(source) {
        if !session.remote_allowed.contains(source) {
            return ImageOutcome::Blocked(source.to_owned());
        }
        return match fetch_remote(source, runtime, &session.remote_allowed)
            .and_then(|bytes| decode_image(&bytes).map_err(FetchError::Failed))
        {
            Ok((pixels, width, height)) => ImageOutcome::Loaded(pixels, width, height),
            Err(FetchError::Blocked(target)) => ImageOutcome::Blocked(target),
            Err(FetchError::Failed(reason)) => ImageOutcome::Failed(reason),
        };
    }
    let result = session
        .base
        .as_deref()
        .ok_or("markdown.image_no_base")
        .and_then(|base| local_image(base, source))
        .and_then(|bytes| decode_image(&bytes));
    match result {
        Ok((pixels, width, height)) => ImageOutcome::Loaded(pixels, width, height),
        Err(reason) => ImageOutcome::Failed(reason),
    }
}

fn load_images(
    session: &Session,
    jobs: &[(usize, String)],
    runtime: Option<&tokio::runtime::Handle>,
) -> Vec<ImageOutcome> {
    std::thread::scope(|scope| {
        let mut outcomes = Vec::with_capacity(jobs.len());
        for chunk in jobs.chunks(MAX_IMAGE_CONCURRENCY) {
            let handles = chunk
                .iter()
                .map(|(_, source)| scope.spawn(move || load_image(session, source, runtime)))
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
    let mut images = 0;
    for (index, block) in source_blocks.iter_mut().enumerate() {
        if block.kind != parser::IMAGE {
            continue;
        }
        images += 1;
        if images > MAX_IMAGES {
            block.kind = IMAGE_ERROR;
            block.text = "markdown.image_limit".to_owned();
        } else {
            jobs.push((index, block.source.clone()));
        }
    }

    let runtime = tokio::runtime::Handle::try_current().ok();
    let mut loaded = (0..source_blocks.len()).map(|_| None).collect::<Vec<_>>();
    for ((index, _), outcome) in jobs
        .iter()
        .zip(load_images(session, &jobs, runtime.as_ref()))
    {
        match outcome {
            ImageOutcome::Loaded(pixels, width, height) => {
                loaded[*index] = Some((pixels, width, height));
            }
            ImageOutcome::Blocked(target) => {
                source_blocks[*index].kind = IMAGE_BLOCKED;
                source_blocks[*index].source = target;
            }
            ImageOutcome::Failed(reason) => {
                source_blocks[*index].kind = IMAGE_ERROR;
                source_blocks[*index].text = reason.to_owned();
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
            .map_or((0, 0), |(_, width, height)| (*width as i32, *height as i32));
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
        for cell in block.table_cells {
            table_cells.push(PreparedTableCell {
                styled: cell.styled,
                raw: cell.raw,
                header: cell.header,
                alignment: cell.alignment,
                link: cell.link,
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
            indent: block.indent,
            quote: block.quote,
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
            let image = block
                .image
                .map(|(pixels, width, height)| {
                    Image::from_rgba8(SharedPixelBuffer::clone_from_slice(&pixels, width, height))
                })
                .unwrap_or_default();
            let styled = if block.styled.is_empty() {
                StyledText::from_plain_text(&block.text)
            } else {
                StyledText::from_markdown(&block.styled)
                    .unwrap_or_else(|_| StyledText::from_plain_text(&block.text))
            };
            MarkdownBlock {
                kind: block.kind,
                level: block.level,
                indent: block.indent,
                quote: block.quote,
                text: block.text.into(),
                styled,
                anchor: block.anchor.into(),
                link: block.link.into(),
                control: block.control,
                selected: block.selected,
                source: block.source.into(),
                raw: block.raw.into(),
                source_start: block.source_start,
                source_end: block.source_end,
                marker: block.marker.into(),
                language: block.language.into(),
                image,
                image_width: block.image_width,
                image_height: block.image_height,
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
                }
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
    tool.on_export(move || {
        if let Some(app) = weak.upgrade() {
            export(&app, &reads);
        }
    });
    let shared = session.clone();
    tool.on_reset_session(move || {
        let mut session = shared.lock().unwrap();
        session.base = None;
        session.remote_allowed.clear();
        session.view = ViewState::default();
    });
    let weak = app.as_weak();
    let reads = jobs.clone();
    let shared = session.clone();
    tool.on_toggle(move |control, expanded| {
        shared
            .lock()
            .unwrap()
            .view
            .collapsed
            .insert(control, !expanded);
        if let Some(app) = weak.upgrade() {
            bump_and_render(&app, &reads, &shared);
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
        let (pixels, width, height) = decode_image(&bytes).unwrap();
        assert_eq!((width, height), (1, 1));
        assert_eq!(pixels, [12, 34, 56, 78]);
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
