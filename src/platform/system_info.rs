use sysinfo::{CpuRefreshKind, System};

const UNKNOWN: &str = "—";

#[derive(Clone, Debug, Default)]
pub struct HardwareSnapshot {
    pub model: String,
    pub os: String,
    pub os_version: String,
    pub os_arch: u8,
    pub(super) cpus: Vec<Processor>,
    pub(super) board: String,
    pub(super) chipset: String,
    pub(super) memory_bytes: u64,
    pub(super) modules: Vec<MemoryModule>,
    pub(super) graphics: Vec<Graphics>,
    pub(super) displays: Vec<Display>,
    pub(super) disks: Vec<Disk>,
    pub(super) audio: Vec<String>,
    pub(super) network: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Processor {
    pub name: String,
    pub base_mhz: u32,
    pub cores: usize,
    pub threads: usize,
}

#[derive(Clone, Debug, Default)]
pub(super) struct MemoryModule {
    pub capacity: u64,
    pub generation: String,
    pub rate: u32,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Graphics {
    pub name: String,
    pub dedicated: u64,
    pub shared: bool,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Display {
    pub name: String,
    pub inches: Option<f64>,
    pub mode: String,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Disk {
    pub name: String,
    pub media: &'static str,
    pub capacity: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceKind {
    Cpu,
    Board,
    Memory,
    Gpu,
    Display,
    Disk,
    Audio,
    Network,
}

#[derive(Clone, Debug)]
pub struct HardwareRow {
    pub kind: DeviceKind,
    pub values: [String; 3],
}

/// 运行时间独立刷新，不重复查询硬件
pub fn uptime_seconds() -> u64 {
    System::uptime().unwrap_or_default()
}

/// 仅在后台任务中调用，保留原始值以支持切换语言时就地重绘
pub fn collect() -> HardwareSnapshot {
    let mut info = HardwareSnapshot {
        os: System::long_os_version()
            .or_else(|_| System::name())
            .unwrap_or_default(),
        os_arch: if usize::BITS >= 64 { 64 } else { 32 },
        ..Default::default()
    };
    if let Ok(mut system) = System::new() {
        system.refresh_cpu_list(CpuRefreshKind::nothing());
        system.refresh_memory();
        info.memory_bytes = system.total_memory();
        info.cpus.push(Processor {
            name: system
                .cpus()
                .first()
                .map(|cpu| clean(cpu.brand()))
                .unwrap_or_default(),
            cores: System::physical_core_count().unwrap_or_default(),
            threads: system.cpus().len(),
            ..Default::default()
        });
    }
    #[cfg(windows)]
    super::windows::populate(&mut info);
    info.model = value(&info.model);
    info.os = value(&info.os);
    info
}

pub(super) fn clean(text: &str) -> String {
    let text = text
        .trim_matches('\0')
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    match text.trim_end_matches('.').to_ascii_lowercase().as_str() {
        ""
        | "default string"
        | "to be filled by o.e.m"
        | "base board product name"
        | "system product name"
        | "system manufacturer"
        | "not applicable"
        | "n/a"
        | "unknown"
        | "not specified"
        | "none"
        | "invalid"
        | "o.e.m" => String::new(),
        _ => text,
    }
}

fn value(text: &str) -> String {
    if text.is_empty() { UNKNOWN } else { text }.to_owned()
}

fn capacity(bytes: u64, base: u64) -> String {
    if bytes == 0 {
        return UNKNOWN.into();
    }
    let mut size = bytes as f64;
    let mut unit = "B";
    for next in ["KB", "MB", "GB", "TB", "PB"] {
        if size < base as f64 * 0.9995 {
            break;
        }
        size /= base as f64;
        unit = next;
    }
    format!("{} {unit}", format!("{size:.1}").trim_end_matches(".0"))
}

fn module_summary(modules: &[MemoryModule]) -> String {
    let mut groups: Vec<(u64, usize)> = Vec::new();
    for module in modules.iter().filter(|module| module.capacity > 0) {
        if let Some((_, count)) = groups.iter_mut().find(|(size, _)| *size == module.capacity) {
            *count += 1;
        } else {
            groups.push((module.capacity, 1));
        }
    }
    if groups.len() == 1 && groups[0].1 == 1 {
        return capacity(groups[0].0, 1024);
    }
    groups
        .iter()
        .map(|(size, count)| format!("{count} × {}", capacity(*size, 1024)))
        .collect::<Vec<_>>()
        .join(" + ")
}

fn unique_nonempty(items: impl Iterator<Item = String>) -> String {
    let mut seen = Vec::new();
    for item in items {
        if !item.is_empty() && !seen.contains(&item) {
            seen.push(item);
        }
    }
    seen.join(" / ")
}

impl HardwareSnapshot {
    pub fn os_display(&self, tr: impl Fn(&str) -> String) -> String {
        if self.os.is_empty() || self.os == UNKNOWN {
            return self.os.clone();
        }
        let mut text = self.os.clone();
        if !self.os_version.is_empty() {
            text.push(' ');
            text.push_str(&self.os_version);
        }
        if self.os_arch != 0 {
            let key = if self.os_arch >= 64 {
                "home.bit64"
            } else {
                "home.bit32"
            };
            text.push_str(&format!(" ({})", tr(key)));
        }
        text
    }

    pub fn rows(&self, tr: impl Fn(&str) -> String) -> Vec<HardwareRow> {
        let mut rows = Vec::new();
        let mut push = |kind, values| rows.push(HardwareRow { kind, values });

        for cpu in &self.cpus {
            let frequency = if cpu.base_mhz == 0 {
                UNKNOWN.into()
            } else {
                format!("{:.2} GHz", cpu.base_mhz as f64 / 1000.0)
            };
            let mut counts = Vec::new();
            if cpu.cores > 0 {
                counts.push(format!("{} {}", cpu.cores, tr("home.cores")));
            }
            if cpu.threads > 0 {
                counts.push(format!("{} {}", cpu.threads, tr("home.threads")));
            }
            push(
                DeviceKind::Cpu,
                [value(&cpu.name), frequency, value(&counts.join(" "))],
            );
        }
        if self.cpus.is_empty() {
            push(
                DeviceKind::Cpu,
                [UNKNOWN.into(), UNKNOWN.into(), UNKNOWN.into()],
            );
        }
        push(
            DeviceKind::Board,
            [value(&self.board), value(&self.chipset), String::new()],
        );

        let total = if self.modules.is_empty() || self.modules.iter().any(|m| m.capacity == 0) {
            self.memory_bytes
        } else {
            self.modules
                .iter()
                .fold(0u64, |total, m| total.saturating_add(m.capacity))
        };
        let generations = unique_nonempty(self.modules.iter().map(|m| m.generation.clone()));
        let rates = unique_nonempty(
            self.modules
                .iter()
                .filter(|m| m.rate > 0)
                .map(|m| format!("{} MHz", m.rate)),
        );
        let modules = module_summary(&self.modules);
        let description = format!("{}  {generations}", capacity(total, 1024));
        push(
            DeviceKind::Memory,
            [
                description.trim_end().into(),
                value(&rates),
                value(&modules),
            ],
        );

        for gpu in &self.graphics {
            let size = if gpu.shared {
                tr("home.shared")
            } else {
                capacity(gpu.dedicated, 1024)
            };
            push(DeviceKind::Gpu, [value(&gpu.name), size, String::new()]);
        }
        if self.graphics.is_empty() {
            push(
                DeviceKind::Gpu,
                [UNKNOWN.into(), UNKNOWN.into(), String::new()],
            );
        }

        for display in &self.displays {
            let size = display.inches.map(|size| {
                format!(
                    "{} {}",
                    format!("{size:.1}").trim_end_matches(".0"),
                    tr("home.inch")
                )
            });
            push(
                DeviceKind::Display,
                [
                    value(&display.name),
                    size.unwrap_or_else(|| UNKNOWN.into()),
                    display.mode.clone(),
                ],
            );
        }
        if self.displays.is_empty() {
            push(
                DeviceKind::Display,
                [UNKNOWN.into(), UNKNOWN.into(), String::new()],
            );
        }

        for disk in &self.disks {
            push(
                DeviceKind::Disk,
                [
                    value(&disk.name),
                    value(disk.media),
                    capacity(disk.capacity, 1000),
                ],
            );
        }
        if self.disks.is_empty() {
            push(
                DeviceKind::Disk,
                [UNKNOWN.into(), UNKNOWN.into(), UNKNOWN.into()],
            );
        }

        for (kind, names) in [
            (DeviceKind::Audio, &self.audio),
            (DeviceKind::Network, &self.network),
        ] {
            for name in names {
                push(kind, [value(name), String::new(), String::new()]);
            }
            if names.is_empty() {
                push(kind, [UNKNOWN.into(), String::new(), String::new()]);
            }
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_devices_are_distinct_but_memory_is_summed() {
        let snapshot = HardwareSnapshot {
            modules: vec![
                MemoryModule {
                    capacity: 16 << 30,
                    generation: "DDR5".into(),
                    rate: 4800
                };
                2
            ],
            network: vec!["USB NIC".into(), "USB NIC".into()],
            ..Default::default()
        };
        let rows = snapshot.rows(str::to_owned);
        assert_eq!(rows.len(), 9);
        assert_eq!(rows[2].values, ["32 GB  DDR5", "4800 MHz", "2 × 16 GB"]);
        assert_eq!(rows[3].values[1], UNKNOWN);
        assert_eq!(rows[7].values[0], rows[8].values[0]);
    }

    #[test]
    fn groups_memory_modules_and_formats_os() {
        let snapshot = HardwareSnapshot {
            os: "Windows 11 专业版".into(),
            os_version: "24H2".into(),
            os_arch: 64,
            modules: vec![
                MemoryModule {
                    capacity: 8 << 30,
                    generation: "DDR4".into(),
                    rate: 4800,
                };
                4
            ],
            ..Default::default()
        };
        let tr = |key: &str| match key {
            "home.bit64" => "64 位".to_owned(),
            "home.bit32" => "32 位".to_owned(),
            _ => key.to_owned(),
        };
        let rows = snapshot.rows(str::to_owned);
        assert_eq!(rows[2].values, ["32 GB  DDR4", "4800 MHz", "4 × 8 GB"]);
        assert_eq!(snapshot.os_display(tr), "Windows 11 专业版 24H2 (64 位)");
        let mixed = HardwareSnapshot {
            modules: vec![
                MemoryModule {
                    capacity: 8 << 30,
                    generation: "DDR4".into(),
                    rate: 4800,
                },
                MemoryModule {
                    capacity: 8 << 30,
                    generation: "DDR4".into(),
                    rate: 4800,
                },
                MemoryModule {
                    capacity: 16 << 30,
                    generation: "DDR4".into(),
                    rate: 4800,
                },
            ],
            ..Default::default()
        };
        assert_eq!(
            mixed.rows(str::to_owned)[2].values[2],
            "2 × 8 GB + 1 × 16 GB"
        );
        let mut os = HardwareSnapshot {
            os: "Windows 10".into(),
            os_version: "22H2".into(),
            os_arch: 32,
            ..Default::default()
        };
        assert_eq!(os.os_display(tr), "Windows 10 22H2 (32 位)");
        os.os = UNKNOWN.into();
        assert_eq!(os.os_display(tr), UNKNOWN);
    }
}
