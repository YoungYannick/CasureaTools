use super::images::{LoadedImage, load_images, slint_image};
use super::{MAX_IMAGES, Session};
use crate::services::markdown::{index_ansi_lines, parser};
use crate::tools::model;
use crate::{
    AppWindow, MarkdownBlock, MarkdownRun, MarkdownTabItem, MarkdownTableCell, MarkdownTool,
};
use slint::{Color, ComponentHandle, StyledText};
use std::collections::HashMap;

pub(super) struct PreparedRun {
    pub(super) text: String,
    pub(super) foreground: Option<[u8; 3]>,
    pub(super) background: Option<[u8; 3]>,
    pub(super) bold: bool,
    pub(super) dim: bool,
    pub(super) italic: bool,
    pub(super) underline: bool,
    pub(super) inverse: bool,
    pub(super) hidden: bool,
    pub(super) strike: bool,
    pub(super) overline: bool,
}

pub(super) struct PreparedTableCell {
    pub(super) styled: String,
    pub(super) raw: String,
    pub(super) header: bool,
    pub(super) alignment: i32,
    pub(super) link: String,
    pub(super) image: Option<LoadedImage>,
    pub(super) image_source: String,
    pub(super) image_blocked: bool,
    pub(super) image_error: bool,
}

pub(super) struct PreparedTabItem {
    pub(super) title: String,
    pub(super) index: i32,
    pub(super) selected: bool,
}

pub(super) struct PreparedBlock {
    pub(super) kind: i32,
    pub(super) level: i32,
    pub(super) align: i32,
    pub(super) indent: i32,
    pub(super) quote: i32,
    pub(super) grouped: bool,
    pub(super) group_first: bool,
    pub(super) group_last: bool,
    pub(super) text: String,
    pub(super) styled: String,
    pub(super) anchor: String,
    pub(super) link: String,
    pub(super) control: i32,
    pub(super) selected: bool,
    pub(super) source: String,
    pub(super) raw: String,
    pub(super) source_start: i32,
    pub(super) source_end: i32,
    pub(super) task_start: i32,
    pub(super) task_end: i32,
    pub(super) marker: String,
    pub(super) language: String,
    pub(super) image: Option<LoadedImage>,
    pub(super) image_width: i32,
    pub(super) image_height: i32,
    pub(super) image_width_request: i32,
    pub(super) image_height_request: i32,
    pub(super) image_width_percent: i32,
    pub(super) image_max_width: i32,
    pub(super) image_max_height: i32,
    pub(super) image_max_width_percent: i32,
    pub(super) run_start: i32,
    pub(super) run_count: i32,
    pub(super) line_start: i32,
    pub(super) line_count: i32,
    pub(super) table_cell_start: i32,
    pub(super) table_cell_count: i32,
    pub(super) table_columns: i32,
    pub(super) table_row_count: i32,
    pub(super) tab_item_start: i32,
    pub(super) tab_item_count: i32,
}

pub(super) struct Prepared {
    pub(super) blocks: Vec<PreparedBlock>,
    pub(super) runs: Vec<PreparedRun>,
    // 每个 ANSI 行在 runs 中的起始位置，行内容本身仍在 runs 中按序排列
    pub(super) ansi_line_starts: Vec<i32>,
    pub(super) table_cells: Vec<PreparedTableCell>,
    pub(super) tab_items: Vec<PreparedTabItem>,
    pub(super) image_failures: Vec<&'static str>,
}

pub(super) enum ImageOutcome {
    Loaded(LoadedImage),
    Blocked(String),
    Failed(&'static str),
}

enum ImageTarget {
    Block,
    Cell(usize),
}

pub(super) struct ImageJob {
    block: usize,
    pub(super) source: String,
    target: ImageTarget,
}

fn color(value: Option<[u8; 3]>) -> Color {
    value.map_or_else(Color::default, |[red, green, blue]| {
        Color::from_rgb_u8(red, green, blue)
    })
}

pub(super) fn prepare(
    rendered: parser::Rendered,
    session: &Session,
    cancelled: impl Fn() -> bool,
) -> Prepared {
    let mut source_blocks = rendered.blocks;
    let mut jobs = Vec::new();
    let mut cell_outcomes = HashMap::<(usize, usize), ImageOutcome>::new();
    let mut images = 0;
    let mut image_failures = Vec::new();
    for (index, block) in source_blocks.iter_mut().enumerate() {
        match block.kind_type() {
            parser::BlockType::Image if !block.source().is_empty() => {
                images += 1;
                if images > MAX_IMAGES {
                    block.set_image_error("markdown.image_limit");
                    image_failures.push("markdown.image_limit");
                } else {
                    jobs.push(ImageJob {
                        block: index,
                        source: block.source().to_owned(),
                        target: ImageTarget::Block,
                    });
                }
            }
            parser::BlockType::Table => {
                let Some(table) = block.table_mut() else {
                    continue;
                };
                let mut position = 0;
                for cell in &mut table.cells {
                    if cell.image_source.is_empty() {
                        continue;
                    }
                    let current = position;
                    position += 1;
                    images += 1;
                    cell.image_position = Some(current);
                    if images > MAX_IMAGES {
                        image_failures.push("markdown.image_limit");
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
    let outcomes = load_images(session, &jobs, runtime.as_ref(), cancelled);
    for (job, outcome) in jobs.into_iter().zip(outcomes) {
        if let ImageOutcome::Failed(reason) = &outcome {
            image_failures.push(*reason);
        }
        match (job.target, outcome) {
            (ImageTarget::Cell(position), outcome) => {
                cell_outcomes.insert((job.block, position), outcome);
            }
            (ImageTarget::Block, ImageOutcome::Loaded(image)) => {
                loaded[job.block] = Some(image);
            }
            (ImageTarget::Block, ImageOutcome::Blocked(target)) => {
                source_blocks[job.block].set_image_blocked(target);
            }
            (ImageTarget::Block, ImageOutcome::Failed(reason)) => {
                source_blocks[job.block].set_image_error(reason);
            }
        }
    }

    let mut blocks = Vec::with_capacity(source_blocks.len());
    let mut runs = Vec::new();
    let mut ansi_line_starts = Vec::new();
    let mut table_cells = Vec::new();
    let mut tab_items = Vec::new();
    for (index, mut block) in source_blocks.into_iter().enumerate() {
        let image = loaded[index].take();
        let (image_width, image_height) = image
            .as_ref()
            .map_or((0, 0), |image| (image.width as i32, image.height as i32));
        let run_start = runs.len() as i32;
        let line_start = ansi_line_starts.len() as i32;
        let spans = block.take_ansi();
        if block.kind_type() == parser::BlockType::Ansi {
            index_ansi_lines(&mut ansi_line_starts, run_start, &spans);
            for span in &spans {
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
        let run_count = spans.len() as i32;
        let table = block.take_table();
        let table_cell_start = table_cells.len() as i32;
        let table_cell_count = table.cells.len() as i32;
        let table_columns = table.columns;
        let block_index = index;
        for cell in table.cells {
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
        let table_row_count = if table_columns > 0 {
            table_cell_count / table_columns
        } else {
            0
        };
        let tabs = block.take_tabs();
        let tab_item_start = tab_items.len() as i32;
        let tab_item_count = tabs.len() as i32;
        for item in tabs {
            tab_items.push(PreparedTabItem {
                title: item.title,
                index: item.index,
                selected: item.selected,
            });
        }
        let source = block.source().to_owned();
        let language = block.language().to_owned();
        let image_data = block.image();
        let image_width_request = image_data.map_or(0, |data| data.width_request);
        let image_height_request = image_data.map_or(0, |data| data.height_request);
        let image_width_percent = image_data.map_or(0, |data| data.width_percent);
        let image_max_width = image_data.map_or(0, |data| data.max_width);
        let image_max_height = image_data.map_or(0, |data| data.max_height);
        let image_max_width_percent = image_data.map_or(0, |data| data.max_width_percent);
        blocks.push(PreparedBlock {
            kind: block.kind.id(),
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
            source,
            raw: block.raw,
            source_start: block.source_start.min(i32::MAX as usize) as i32,
            source_end: block.source_end.min(i32::MAX as usize) as i32,
            task_start: block
                .task_range
                .as_ref()
                .map_or(-1, |range| range.start.min(i32::MAX as usize) as i32),
            task_end: block
                .task_range
                .as_ref()
                .map_or(-1, |range| range.end.min(i32::MAX as usize) as i32),
            marker: block.marker,
            language,
            image,
            image_width,
            image_height,
            image_width_request,
            image_height_request,
            image_width_percent,
            image_max_width,
            image_max_height,
            image_max_width_percent,
            run_start,
            run_count,
            line_start,
            line_count,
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
        image_failures,
    }
}

pub(super) fn apply_prepared(app: &AppWindow, prepared: Prepared) {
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
                task_start: block.task_start,
                task_end: block.task_end,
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
