use crate::platform::system_info::Processor;

const PREFIXES: &[&str] = &[
    "A", "B", "C", "H", "P", "Q", "R", "W", "X", "Z", "CM", "DH", "HM", "NM", "QM", "QS", "RM",
    "TRX", "UM", "WM", "WRX",
];
const GENERIC: &[&str] = &["C200", "C220", "C3000", "C600", "C610"];

pub(super) fn detect(controllers: &[(String, String)], board: &str, cpus: &[Processor]) -> String {
    for (id, name) in controllers {
        let Some(vendor) = vendor(id, name, cpus) else {
            continue;
        };
        if let Some(code) = code(name) {
            return format!("{vendor} {code}");
        }
        if vendor == "Intel"
            && let Some(device) = pci_device(id)
            && let Some(code) = intel_chipset(device)
        {
            return format!("Intel {code}");
        }
        if let Some(code) = code(board) {
            return format!("{vendor} {code}");
        }
    }
    if let Some(vendor) = cpu_vendor(cpus)
        && let Some(code) = code(board)
    {
        return format!("{vendor} {code}");
    }
    String::new()
}

fn vendor(id: &str, name: &str, cpus: &[Processor]) -> Option<&'static str> {
    let name = name.to_ascii_lowercase();
    if id.contains("VEN_8086") || name.contains("intel") {
        Some("Intel")
    } else if id.contains("VEN_1022") || name.contains("amd") {
        Some("AMD")
    } else {
        cpu_vendor(cpus)
    }
}

fn cpu_vendor(cpus: &[Processor]) -> Option<&'static str> {
    cpus.iter().find_map(|cpu| {
        let name = cpu.name.to_ascii_lowercase();
        if name.contains("intel") {
            Some("Intel")
        } else if name.contains("amd") {
            Some("AMD")
        } else {
            None
        }
    })
}

fn pci_device(id: &str) -> Option<u16> {
    let start = id.find("DEV_")? + 4;
    u16::from_str_radix(id.get(start..start + 4)?, 16).ok()
}

fn code(name: &str) -> Option<String> {
    let mut matches = Vec::new();
    for token in name.split(|ch: char| !ch.is_ascii_alphanumeric()) {
        let token = token.to_ascii_uppercase();
        let Some(first_digit) = token.find(|ch: char| ch.is_ascii_digit()) else {
            continue;
        };
        let (prefix, rest) = token.split_at(first_digit);
        if prefix.is_empty()
            || !prefix.bytes().all(|byte| byte.is_ascii_uppercase())
            || !PREFIXES.contains(&prefix)
        {
            continue;
        }
        let digits = rest
            .bytes()
            .take_while(|byte| byte.is_ascii_digit())
            .count();
        if !(2..=4).contains(&digits) {
            continue;
        }
        let suffix = &rest[digits..];
        if suffix.len() > 2 || !suffix.bytes().all(|byte| byte.is_ascii_uppercase()) {
            continue;
        }
        let value = if suffix == "M" && !matches!(token.as_str(), "A70M" | "A60M" | "A50M") {
            format!("{prefix}{}", &rest[..digits])
        } else {
            token.clone()
        };
        matches.push(value);
    }
    matches
        .iter()
        .rev()
        .find(|value| !GENERIC.contains(&value.as_str()))
        .cloned()
}

fn intel_chipset(device: u16) -> Option<&'static str> {
    if (0x8d40..=0x8d4f).contains(&device) {
        return Some("X99");
    }
    INTEL_CHIPSETS
        .iter()
        .find(|(id, _)| *id == device)
        .map(|(_, name)| *name)
}

const INTEL_CHIPSETS: &[(u16, &str)] = &[
    (0x0684, "H470"),
    (0x0685, "Z490"),
    (0x0687, "Q470"),
    (0x068c, "QM480"),
    (0x068d, "HM470"),
    (0x068e, "WM490"),
    (0x0697, "W480"),
    (0x1b81, "C740"),
    (0x1c44, "Z68"),
    (0x1c46, "P67"),
    (0x1c47, "UM67"),
    (0x1c49, "HM65"),
    (0x1c4a, "H67"),
    (0x1c4b, "HM67"),
    (0x1c4c, "Q65"),
    (0x1c4d, "QS67"),
    (0x1c4e, "Q67"),
    (0x1c4f, "QM67"),
    (0x1c50, "B65"),
    (0x1c52, "C202"),
    (0x1c54, "C204"),
    (0x1c56, "C206"),
    (0x1c58, "B65"),
    (0x1c59, "HM67"),
    (0x1c5a, "Q67"),
    (0x1c5c, "H61"),
    (0x1d40, "X79"),
    (0x1d41, "X79"),
    (0x1e44, "Z77"),
    (0x1e46, "Z75"),
    (0x1e47, "Q77"),
    (0x1e48, "Q75"),
    (0x1e49, "B75"),
    (0x1e4a, "H77"),
    (0x1e53, "C216"),
    (0x1e55, "QM77"),
    (0x1e56, "QS77"),
    (0x1e57, "HM77"),
    (0x1e58, "UM77"),
    (0x1e59, "HM76"),
    (0x1e5b, "UM77"),
    (0x1e5d, "HM75"),
    (0x1e5e, "HM70"),
    (0x1e5f, "NM70"),
    (0x27bc, "NM10"),
    (0x3b02, "P55"),
    (0x3b06, "H55"),
    (0x3b07, "QM57"),
    (0x3b08, "H57"),
    (0x3b09, "HM55"),
    (0x3b0a, "Q57"),
    (0x3b0b, "HM57"),
    (0x3b0f, "QS57"),
    (0x4384, "Q570"),
    (0x4385, "Z590"),
    (0x4386, "H570"),
    (0x4387, "B560"),
    (0x4388, "H510"),
    (0x4389, "WM590"),
    (0x438a, "QM580"),
    (0x438b, "HM570"),
    (0x438c, "C252"),
    (0x438d, "C256"),
    (0x438e, "H310D"),
    (0x438f, "W580"),
    (0x4390, "RM590E"),
    (0x4391, "R580E"),
    (0x7a04, "Z790"),
    (0x7a05, "H770"),
    (0x7a06, "B760"),
    (0x7a0c, "HM770"),
    (0x7a0d, "WM790"),
    (0x7a13, "C266"),
    (0x7a14, "C262"),
    (0x7a83, "Q670"),
    (0x7a84, "Z690"),
    (0x7a85, "H670"),
    (0x7a86, "B660"),
    (0x7a87, "H610"),
    (0x7a88, "W680"),
    (0x7a8a, "W790"),
    (0x7a8c, "HM670"),
    (0x7a8d, "WM690"),
    (0x7f03, "Q870"),
    (0x7f04, "Z890"),
    (0x7f06, "B860"),
    (0x7f07, "H810"),
    (0x7f08, "W880"),
    (0x7f0c, "HM870"),
    (0x7f0d, "WM880"),
    (0x8c44, "Z87"),
    (0x8c46, "Z85"),
    (0x8c49, "HM86"),
    (0x8c4a, "H87"),
    (0x8c4b, "HM87"),
    (0x8c4c, "Q85"),
    (0x8c4e, "Q87"),
    (0x8c4f, "QM87"),
    (0x8c50, "B85"),
    (0x8c52, "C222"),
    (0x8c54, "C224"),
    (0x8c56, "C226"),
    (0x8c5c, "H81"),
    (0x8cc3, "HM97"),
    (0x8cc4, "Z97"),
    (0x8cc5, "QM97"),
    (0x8cc6, "H97"),
    (0xa143, "H110"),
    (0xa144, "H170"),
    (0xa145, "Z170"),
    (0xa146, "Q170"),
    (0xa147, "Q150"),
    (0xa148, "B150"),
    (0xa149, "C236"),
    (0xa14a, "C232"),
    (0xa14d, "QM170"),
    (0xa14e, "HM170"),
    (0xa150, "CM236"),
    (0xa152, "HM175"),
    (0xa153, "QM175"),
    (0xa154, "CM238"),
    (0xa1c1, "C621"),
    (0xa1c2, "C622"),
    (0xa1c3, "C624"),
    (0xa1c4, "C625"),
    (0xa1c5, "C626"),
    (0xa1c6, "C627"),
    (0xa1c7, "C628"),
    (0xa1ca, "C629"),
    (0xa242, "C624"),
    (0xa243, "C627"),
    (0xa244, "C621"),
    (0xa245, "C627"),
    (0xa246, "C628"),
    (0xa2c4, "H270"),
    (0xa2c5, "Z270"),
    (0xa2c6, "Q270"),
    (0xa2c7, "Q250"),
    (0xa2c8, "B250"),
    (0xa2c9, "Z370"),
    (0xa2d2, "X299"),
    (0xa2d3, "C422"),
    (0xa303, "H310"),
    (0xa304, "H370"),
    (0xa305, "Z390"),
    (0xa306, "Q370"),
    (0xa307, "Q360"),
    (0xa308, "B360"),
    (0xa309, "C246"),
    (0xa30a, "C242"),
    (0xa30c, "QM370"),
    (0xa30d, "HM370"),
    (0xa30e, "CM246"),
    (0xa3c8, "B460"),
    (0xa3da, "H410"),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn cpu(name: &str) -> Processor {
        Processor {
            name: name.into(),
            ..Default::default()
        }
    }

    #[test]
    fn reads_chipset_from_controller_name_and_pci_id() {
        let controllers = vec![(
            r"PCI\VEN_8086&DEV_068D&SUBSYS_00000000&REV_00\3&0&0".into(),
            "Intel(R) LPC Controller (HM470) - 068D".into(),
        )];
        assert_eq!(
            detect(&controllers, "OEM Laptop Board", &[cpu("Intel Core i7")]),
            "Intel HM470"
        );
        let controllers = vec![(
            r"PCI\VEN_8086&DEV_7A06&SUBSYS_00000000&REV_00\3&0&0".into(),
            "Intel(R) LPC Controller/eSPI Controller - 7A06".into(),
        )];
        assert_eq!(
            detect(&controllers, "B760M Board", &[cpu("Intel Core i5")]),
            "Intel B760"
        );
    }

    #[test]
    fn falls_back_to_board_model_for_amd_and_avoids_false_matches() {
        let controllers = vec![(
            r"PCI\VEN_1022&DEV_790E&SUBSYS_00000000&REV_51\3&0&0".into(),
            "AMD LPC Controller".into(),
        )];
        assert_eq!(
            detect(&controllers, "B650M Board", &[cpu("AMD Ryzen 7")]),
            "AMD B650"
        );
        assert_eq!(
            detect(&controllers, "X870E Board", &[cpu("AMD Ryzen 9")]),
            "AMD X870E"
        );
        assert_eq!(
            detect(&controllers, "OEM Laptop Board", &[cpu("AMD Ryzen 7")]),
            ""
        );
        assert_eq!(
            code("Intel(R) 6 Series/C200 Series Chipset Family LPC Controller"),
            None
        );
        assert_eq!(
            code("Intel(R) C610/X99 series chipset LPC Controller").as_deref(),
            Some("X99")
        );
        assert_eq!(
            code("Intel(R) C600/X79 series chipset LPC Controller").as_deref(),
            Some("X79")
        );
    }
}
