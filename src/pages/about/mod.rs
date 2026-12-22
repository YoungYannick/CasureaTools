use crate::services::markdown::parser::{self, ViewState};
use crate::{
    AboutMarkdown, AppWindow, MarkdownBlock, MarkdownRun, MarkdownTabItem, MarkdownTableCell,
};
use slint::{Color, ComponentHandle, Image, ModelRc, SharedString, StyledText, VecModel};
use std::cell::RefCell;
use std::rc::Rc;

const IMAGES: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/about_images.rs"));
const CHANGELOG: &str = include_str!("../../../assets/about/changelog.md");

fn image_key(destination: &str) -> Option<String> {
    let path = destination.split(['?', '#']).next()?;
    let path = percent_encoding::percent_decode_str(path)
        .decode_utf8()
        .ok()?;
    if path.contains([':', '\\']) || path.starts_with('/') {
        return None;
    }
    let mut parts = vec!["about"];
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.is_empty() {
                    return None;
                }
                parts.pop();
            }
            value => parts.push(value),
        }
    }
    Some(parts.join("/"))
}

fn load_image(destination: &str, images: &[(&str, &[u8])]) -> Option<Image> {
    let key = image_key(destination)?;
    let (_, bytes) = images.iter().find(|(name, _)| *name == key)?;
    decode_image(&key, bytes)
}

fn decode_image(key: &str, bytes: &[u8]) -> Option<Image> {
    if key.to_ascii_lowercase().ends_with(".svg") {
        return slint::Image::load_from_svg_data(bytes).ok();
    }
    let format = image::ImageFormat::from_path(key).ok()?;
    let pixels = image::load_from_memory_with_format(bytes, format)
        .ok()?
        .to_rgba8();
    let buffer = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
        pixels.as_raw(),
        pixels.width(),
        pixels.height(),
    );
    Some(Image::from_rgba8(buffer))
}

struct Prepared {
    blocks: Vec<MarkdownBlock>,
    runs: Vec<MarkdownRun>,
    ansi_line_starts: Vec<i32>,
    table_cells: Vec<MarkdownTableCell>,
    tab_items: Vec<MarkdownTabItem>,
}

fn color(value: Option<[u8; 3]>) -> Color {
    value.map_or_else(Color::default, |[red, green, blue]| {
        Color::from_rgb_u8(red, green, blue)
    })
}

fn prepare(source: &str, images: &[(&str, &[u8])], state: &ViewState) -> Prepared {
    let Ok(rendered) = parser::parse(source, true, true, state) else {
        return Prepared {
            blocks: Vec::new(),
            runs: Vec::new(),
            ansi_line_starts: Vec::new(),
            table_cells: Vec::new(),
            tab_items: Vec::new(),
        };
    };
    let mut runs = Vec::new();
    let mut ansi_line_starts = Vec::new();
    let mut table_cells = Vec::new();
    let mut tab_items = Vec::new();
    let mut blocks = Vec::with_capacity(rendered.blocks.len());
    for mut block in rendered.blocks {
        let line_start = ansi_line_starts.len() as i32;
        let spans = block.take_ansi();
        if block.kind_type() == parser::BlockType::Ansi {
            ansi_line_starts.push(runs.len() as i32);
            for span in &spans {
                if span.text.contains('\n') {
                    ansi_line_starts.push(runs.len() as i32);
                }
                push_run(&mut runs, span);
            }
            ansi_line_starts.push(runs.len() as i32);
        }
        let table = block.take_table();
        let table_cell_start = table_cells.len() as i32;
        let table_columns = table.columns;
        for cell in table.cells {
            let image = if cell.image_source.is_empty() {
                None
            } else {
                load_image(&cell.image_source, images)
            };
            let has_image = image.is_some();
            let styled = if cell.styled.is_empty() {
                StyledText::from_plain_text("")
            } else {
                StyledText::from_markdown(&cell.styled)
                    .unwrap_or_else(|_| StyledText::from_plain_text(""))
            };
            table_cells.push(MarkdownTableCell {
                styled,
                raw: cell.raw.into(),
                header: cell.header,
                alignment: cell.alignment,
                link: cell.link.into(),
                image: image.unwrap_or_default(),
                has_image,
                image_source: cell.image_source.into(),
                image_blocked: false,
                image_error: false,
            });
        }
        let table_cell_count = table_cells.len() as i32 - table_cell_start;
        let table_row_count = if table_columns > 0 {
            table_cell_count / table_columns
        } else {
            0
        };
        let tabs = block.take_tabs();
        let tab_item_start = tab_items.len() as i32;
        let tab_item_count = tabs.len() as i32;
        tab_items.extend(tabs.into_iter().map(|item| MarkdownTabItem {
            title: item.title.into(),
            index: item.index,
            selected: item.selected,
        }));
        let image = match &block.kind {
            parser::BlockKind::Image(data) if !data.source.is_empty() => {
                load_image(&data.source, images)
            }
            _ => None,
        };
        let (image_width, image_height) = image.as_ref().map_or((0, 0), |image| {
            (image.size().width as i32, image.size().height as i32)
        });
        let source = block.source().to_owned();
        let language = block.language().to_owned();
        let image_data = block.image();
        let image_width_request = image_data.map_or(0, |data| data.width_request);
        let image_height_request = image_data.map_or(0, |data| data.height_request);
        let image_width_percent = image_data.map_or(0, |data| data.width_percent);
        let image_max_width = image_data.map_or(0, |data| data.max_width);
        let image_max_height = image_data.map_or(0, |data| data.max_height);
        let image_max_width_percent = image_data.map_or(0, |data| data.max_width_percent);
        let styled = if block.styled.is_empty() {
            StyledText::from_plain_text(&block.text)
        } else {
            StyledText::from_markdown(&block.styled)
                .unwrap_or_else(|_| StyledText::from_plain_text(&block.text))
        };
        blocks.push(MarkdownBlock {
            kind: block.kind.id(),
            level: block.level,
            align: block.align,
            indent: block.indent,
            quote: block.quote,
            grouped: block.group != 0,
            group_first: block.group_first,
            group_last: block.group_last,
            text: block.text.into(),
            styled,
            anchor: block.anchor.into(),
            link: block.link.into(),
            control: block.control,
            selected: block.selected,
            checked: block.marker == "☑",
            source: source.into(),
            raw: block.raw.into(),
            source_start: block.source_start as i32,
            source_end: block.source_end as i32,
            marker: block.marker.into(),
            language: language.into(),
            image: image.unwrap_or_default(),
            image_width,
            image_height,
            image_width_request,
            image_height_request,
            image_width_percent,
            image_max_width,
            image_max_height,
            image_max_width_percent,
            run_start: 0,
            run_count: 0,
            line_start,
            line_count: (ansi_line_starts.len() as i32 - line_start).saturating_sub(1),
            table_cell_start,
            table_cell_count,
            table_columns,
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

fn push_run(runs: &mut Vec<MarkdownRun>, span: &crate::services::markdown::AnsiSpan) {
    runs.push(MarkdownRun {
        text: span.text.clone().into(),
        foreground: color(span.foreground),
        background: color(span.background),
        has_foreground: span.foreground.is_some(),
        has_background: span.background.is_some(),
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

fn refresh(app: &AppWindow, state: &Rc<RefCell<ViewState>>) {
    refresh_source(app, CHANGELOG, &state.borrow());
}

fn refresh_source(app: &AppWindow, source: &str, state: &ViewState) {
    let prepared = prepare(source, IMAGES, state);
    let markdown = app.global::<AboutMarkdown>();
    markdown.set_blocks(ModelRc::new(VecModel::from(prepared.blocks)));
    markdown.set_runs(ModelRc::new(VecModel::from(prepared.runs)));
    markdown.set_ansi_line_starts(ModelRc::new(VecModel::from(prepared.ansi_line_starts)));
    markdown.set_table_cells(ModelRc::new(VecModel::from(prepared.table_cells)));
    markdown.set_tab_items(ModelRc::new(VecModel::from(prepared.tab_items)));
}

#[cfg(test)]
pub(crate) fn preview(app: &AppWindow, source: Option<&str>) {
    refresh_source(app, source.unwrap_or(CHANGELOG), &ViewState::default());
}

fn local_anchor(url: &str) -> Option<SharedString> {
    let anchor = url.strip_prefix('#')?;
    let anchor = percent_encoding::percent_decode_str(anchor)
        .decode_utf8()
        .ok()?;
    Some(anchor.as_ref().into())
}

pub(crate) fn install(app: &AppWindow) {
    let state = Rc::new(RefCell::new(ViewState::default()));
    refresh(app, &state);
    let markdown = app.global::<AboutMarkdown>();
    markdown.on_open_link(|url| {
        if let Some(anchor) = local_anchor(&url) {
            return anchor;
        }
        let scheme = url.split(':').next().unwrap_or_default();
        if ["https", "http", "mailto"]
            .iter()
            .any(|allowed| scheme.eq_ignore_ascii_case(allowed))
        {
            let _ = open::that_detached(url.as_str());
        }
        SharedString::default()
    });
    {
        let weak = app.as_weak();
        let state = state.clone();
        markdown.on_toggle(move |control, collapsed| {
            state.borrow_mut().collapsed.insert(control, collapsed);
            if let Some(app) = weak.upgrade() {
                refresh(&app, &state);
            }
        });
    }
    {
        let weak = app.as_weak();
        markdown.on_select_tab(move |control, tab| {
            state.borrow_mut().tabs.insert(control, tab);
            if let Some(app) = weak.upgrade() {
                refresh(&app, &state);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_paths_and_anchors_remain_local() {
        assert_eq!(
            image_key("./images/a%20b.png#preview").as_deref(),
            Some("about/images/a b.png")
        );
        assert_eq!(
            image_key("../icons/app.ico").as_deref(),
            Some("icons/app.ico")
        );
        for path in [
            "../../outside.png",
            "%2e%2e/%2e%2e/outside.png",
            "C:/a.png",
            "//host/a.png",
            "https://example.com/a.png",
        ] {
            assert!(image_key(path).is_none(), "{path}");
        }
        assert_eq!(local_anchor("#%E6%96%B0%E5%A2%9E").unwrap(), "新增");
    }

    #[test]
    fn missing_and_remote_images_keep_their_content() {
        for destination in ["missing.png", "https://example.com/picture.png"] {
            let prepared = prepare(
                &format!("![替代文字]({destination})"),
                IMAGES,
                &ViewState::default(),
            );
            assert_eq!(prepared.blocks[0].kind, parser::BlockType::Image.id());
            assert_eq!(prepared.blocks[0].text, "替代文字");
            assert_eq!(prepared.blocks[0].source, destination);
            assert_eq!(prepared.blocks[0].image_width, 0);
        }
    }

    #[test]
    fn embedded_image_bytes_render_without_a_runtime_file() {
        let bytes = include_bytes!("../../../assets/icons/app-mark.png");
        let prepared = prepare(
            "![标志](../icons/mark.png)",
            &[("icons/mark.png", bytes)],
            &ViewState::default(),
        );
        assert_eq!(prepared.blocks.len(), 1);
        assert_eq!(prepared.blocks[0].text, "标志");
        assert_eq!(prepared.blocks[0].image_width, 1024);
        assert_eq!(prepared.blocks[0].image_height, 1024);
        assert_eq!(prepared.blocks[0].image.size().width, 1024);
    }

    #[test]
    fn readonly_changelog_fixes_forum_and_ansi_enabled() {
        let prepared = prepare(
            "> [!NOTE]\n> 提示正文\n\n```ansi\n\\x1b[31m红\\x1b[0m\n```",
            IMAGES,
            &ViewState::default(),
        );
        assert!(
            prepared
                .blocks
                .iter()
                .any(|block| block.kind == parser::BlockType::Callout.id())
        );
        let ansi = prepared
            .blocks
            .iter()
            .find(|block| block.kind == parser::BlockType::Ansi.id())
            .unwrap();
        assert!(ansi.line_count > 0);
        assert!(prepared.runs.iter().any(|run| run.has_foreground));
    }
}
