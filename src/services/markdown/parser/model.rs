use super::super::ansi::AnsiSpan;
use std::collections::HashMap;
use std::ops::Range;

// 块类型编号与界面模型和已保存的交互状态保持一致
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum BlockType {
    #[default]
    Body,
    Heading,
    Code,
    Quote,
    List,
    Rule,
    Table,
    Callout,
    Details,
    Tab,
    Image,
    Warning,
    Ansi,
    ImageBlocked,
    ImageError,
}

impl BlockType {
    pub(crate) const fn id(self) -> i32 {
        match self {
            Self::Body => 0,
            Self::Heading => 1,
            Self::Code => 2,
            Self::Quote => 3,
            Self::List => 4,
            Self::Rule => 5,
            Self::Table => 6,
            Self::Callout => 7,
            Self::Details => 8,
            Self::Tab => 9,
            Self::Image => 10,
            Self::Warning => 11,
            Self::Ansi => 12,
            Self::ImageBlocked => 13,
            Self::ImageError => 14,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct TableData {
    pub cells: Vec<TableCell>,
    pub columns: i32,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct ImageData {
    pub source: String,
    pub width_request: i32,
    pub height_request: i32,
    pub width_percent: i32,
    pub max_width: i32,
    pub max_height: i32,
    pub max_width_percent: i32,
}

// 解析层内部按类型携带专属数据，避免互斥字段同时出现
#[derive(Debug, Clone, Default)]
pub(crate) enum BlockKind {
    #[default]
    Body,
    Heading,
    Code {
        language: String,
    },
    Quote,
    List,
    Rule,
    Table(TableData),
    Callout,
    Details,
    Tab(Vec<TabButton>),
    Image(ImageData),
    Warning {
        line: String,
    },
    Ansi(Vec<AnsiSpan>),
    ImageBlocked(ImageData),
    ImageError(ImageData),
}

impl BlockKind {
    pub(crate) fn kind_type(&self) -> BlockType {
        match self {
            Self::Body => BlockType::Body,
            Self::Heading => BlockType::Heading,
            Self::Code { .. } => BlockType::Code,
            Self::Quote => BlockType::Quote,
            Self::List => BlockType::List,
            Self::Rule => BlockType::Rule,
            Self::Table(_) => BlockType::Table,
            Self::Callout => BlockType::Callout,
            Self::Details => BlockType::Details,
            Self::Tab(_) => BlockType::Tab,
            Self::Image(_) => BlockType::Image,
            Self::Warning { .. } => BlockType::Warning,
            Self::Ansi(_) => BlockType::Ansi,
            Self::ImageBlocked(_) => BlockType::ImageBlocked,
            Self::ImageError(_) => BlockType::ImageError,
        }
    }

    pub(crate) fn id(&self) -> i32 {
        self.kind_type().id()
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Block {
    pub kind: BlockKind,
    pub level: i32,
    pub align: i32,
    pub indent: i32,
    pub quote: i32,
    pub group: i32,
    pub group_first: bool,
    pub group_last: bool,
    pub text: String,
    pub styled: String,
    pub anchor: String,
    pub link: String,
    pub control: i32,
    pub selected: bool,
    pub raw: String,
    pub source_start: usize,
    pub source_end: usize,
    pub task_range: Option<Range<usize>>,
    pub marker: String,
}

impl Block {
    pub(crate) fn kind_type(&self) -> BlockType {
        self.kind.kind_type()
    }

    // 展示层只读取以下派生数据，缺失时返回空值

    pub(crate) fn source(&self) -> &str {
        match &self.kind {
            BlockKind::Image(data)
            | BlockKind::ImageBlocked(data)
            | BlockKind::ImageError(data) => &data.source,
            BlockKind::Warning { line } => line,
            _ => "",
        }
    }

    pub(crate) fn language(&self) -> &str {
        match &self.kind {
            BlockKind::Code { language } => language,
            _ => "",
        }
    }

    pub(crate) fn image(&self) -> Option<&ImageData> {
        match &self.kind {
            BlockKind::Image(data)
            | BlockKind::ImageBlocked(data)
            | BlockKind::ImageError(data) => Some(data),
            _ => None,
        }
    }

    // 扁平化映射和图片加载期间取出或改写各类型的独占数据

    pub(crate) fn table_mut(&mut self) -> Option<&mut TableData> {
        match &mut self.kind {
            BlockKind::Table(table) => Some(table),
            _ => None,
        }
    }

    pub(crate) fn take_ansi(&mut self) -> Vec<AnsiSpan> {
        match &mut self.kind {
            BlockKind::Ansi(spans) => std::mem::take(spans),
            _ => Vec::new(),
        }
    }

    pub(crate) fn take_table(&mut self) -> TableData {
        match &mut self.kind {
            BlockKind::Table(table) => std::mem::take(table),
            _ => TableData::default(),
        }
    }

    pub(crate) fn take_tabs(&mut self) -> Vec<TabButton> {
        match &mut self.kind {
            BlockKind::Tab(items) => std::mem::take(items),
            _ => Vec::new(),
        }
    }

    pub(crate) fn set_image_blocked(&mut self, source: String) {
        if let BlockKind::Image(data) = &self.kind {
            self.kind = BlockKind::ImageBlocked(ImageData {
                source,
                ..data.clone()
            });
        }
    }

    pub(crate) fn set_image_error(&mut self, reason: &str) {
        if let BlockKind::Image(data) = &self.kind {
            self.kind = BlockKind::ImageError(data.clone());
            self.text = reason.to_owned();
        }
    }

    #[cfg(test)]
    pub(crate) fn ansi(&self) -> &[AnsiSpan] {
        match &self.kind {
            BlockKind::Ansi(spans) => spans,
            _ => &[],
        }
    }

    #[cfg(test)]
    pub(crate) fn table(&self) -> Option<&TableData> {
        match &self.kind {
            BlockKind::Table(table) => Some(table),
            _ => None,
        }
    }

    #[cfg(test)]
    pub(crate) fn tabs(&self) -> &[TabButton] {
        match &self.kind {
            BlockKind::Tab(items) => items,
            _ => &[],
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct TableCell {
    pub styled: String,
    pub raw: String,
    pub header: bool,
    pub alignment: i32,
    pub link: String,
    pub image_source: String,
    pub image_position: Option<usize>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct TabButton {
    pub title: String,
    pub index: i32,
    pub selected: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Failure;

#[derive(Debug, Default)]
pub(crate) struct ViewState {
    pub collapsed: HashMap<i32, bool>,
    pub tabs: HashMap<i32, i32>,
}

#[derive(Debug, Default)]
pub(crate) struct Rendered {
    pub blocks: Vec<Block>,
}
