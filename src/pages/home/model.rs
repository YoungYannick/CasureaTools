use crate::DeviceRow;
use crate::platform::system_info::{DeviceKind, HardwareRow, HardwareSnapshot};

struct Presentation {
    label_key: &'static str,
    icon: &'static str,
    widths: [f32; 3],
}

impl DeviceKind {
    // Segoe MDL2 Assets 字形与骨架列宽跟随设备类别，不依赖行的顺序
    fn presentation(self) -> Presentation {
        let (label_key, icon, widths) = match self {
            Self::Cpu => ("home.cpu", "\u{e950}", [0.86, 0.28, 0.54]),
            Self::Board => ("home.board", "\u{e964}", [0.65, 0.45, 0.0]),
            Self::Memory => ("home.memory", "\u{e8f9}", [0.51, 0.40, 0.54]),
            Self::Gpu => ("home.gpu", "\u{f211}", [1.00, 0.24, 0.0]),
            Self::Display => ("home.display", "\u{e7f4}", [0.74, 0.32, 0.54]),
            Self::Disk => ("home.disk", "\u{e967}", [0.93, 0.18, 0.25]),
            Self::Audio => ("home.audio", "\u{e995}", [1.17, 0.0, 0.0]),
            Self::Network => ("home.network", "\u{e839}", [1.04, 0.0, 0.0]),
        };
        Presentation {
            label_key,
            icon,
            widths,
        }
    }

    pub fn key(self) -> &'static str {
        self.presentation().label_key
    }

    fn optional_detail(self) -> bool {
        self == Self::Display
    }
}

impl HardwareRow {
    // 与界面和单行复制共用窄窗口的列裁剪规则
    pub fn copy_text(&self, details: bool, tr: impl Fn(&str) -> String) -> String {
        let mut text = tr(self.kind.key());
        let count = if !details && self.kind.optional_detail() {
            2
        } else {
            3
        };
        for value in &self.values[..count] {
            if !value.is_empty() {
                text.push('\t');
                text.push_str(value);
            }
        }
        text
    }
}

impl From<HardwareRow> for DeviceRow {
    fn from(row: HardwareRow) -> Self {
        let presentation = row.kind.presentation();
        let [first, second, third] = row.values;
        let [skeleton_first, skeleton_second, skeleton_third] = presentation.widths;
        Self {
            label_key: presentation.label_key.into(),
            icon: presentation.icon.into(),
            optional_detail: row.kind.optional_detail(),
            first: first.into(),
            second: second.into(),
            third: third.into(),
            skeleton_first,
            skeleton_second,
            skeleton_third,
        }
    }
}

impl DeviceRow {
    pub fn placeholders() -> Vec<Self> {
        HardwareSnapshot::default()
            .rows(str::to_owned)
            .into_iter()
            .map(Self::from)
            .collect()
    }
}
