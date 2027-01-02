pub(super) struct Entry {
    pub id: &'static str,
    pub name_key: &'static str,
    pub note_key: &'static str,
    pub target: &'static str,
    pub program: &'static str,
    pub args: &'static [&'static str],
}

pub(super) struct Group {
    pub id: &'static str,
    pub name_key: &'static str,
    pub entries: &'static [Entry],
}

const fn item(
    id: &'static str,
    name_key: &'static str,
    note_key: &'static str,
    target: &'static str,
    program: &'static str,
    args: &'static [&'static str],
) -> Entry {
    Entry {
        id,
        name_key,
        note_key,
        target,
        program,
        args,
    }
}

pub(super) static GROUPS: &[Group] = &[
    Group {
        id: "control",
        name_key: "system_shortcuts.group_control",
        entries: &[
            item(
                "control_panel",
                "system_shortcuts.control_panel",
                "",
                "control",
                "control.exe",
                &[],
            ),
            item(
                "god_mode",
                "system_shortcuts.god_mode",
                "",
                "shell:::{ED7BA470-8E54-465E-825C-99712043E01C}",
                "explorer.exe",
                &["shell:::{ED7BA470-8E54-465E-825C-99712043E01C}"],
            ),
            item(
                "appwiz",
                "system_shortcuts.appwiz",
                "",
                "appwiz.cpl",
                "appwiz.cpl",
                &[],
            ),
            item(
                "optional_features",
                "system_shortcuts.optional_features",
                "",
                "optionalfeatures",
                "optionalfeatures.exe",
                &[],
            ),
            item(
                "default_programs",
                "system_shortcuts.default_programs",
                "",
                "control.exe /name Microsoft.DefaultPrograms",
                "control.exe",
                &["/name", "Microsoft.DefaultPrograms"],
            ),
            item(
                "folder_options",
                "system_shortcuts.folder_options",
                "",
                "control folders",
                "control.exe",
                &["folders"],
            ),
            item(
                "fonts",
                "system_shortcuts.fonts",
                "",
                "control fonts",
                "control.exe",
                &["fonts"],
            ),
            item(
                "devices_printers",
                "system_shortcuts.devices_printers",
                "",
                "control printers",
                "control.exe",
                &["printers"],
            ),
            item(
                "power_options",
                "system_shortcuts.power_options",
                "",
                "powercfg.cpl",
                "powercfg.cpl",
                &[],
            ),
        ],
    },
    Group {
        id: "diagnostics",
        name_key: "system_shortcuts.group_diagnostics",
        entries: &[
            item(
                "system_properties",
                "system_shortcuts.system_properties",
                "",
                "sysdm.cpl",
                "sysdm.cpl",
                &[],
            ),
            item(
                "advanced_system",
                "system_shortcuts.advanced_system",
                "",
                "SystemPropertiesAdvanced",
                "SystemPropertiesAdvanced.exe",
                &[],
            ),
            item(
                "system_protection",
                "system_shortcuts.system_protection",
                "",
                "SystemPropertiesProtection",
                "SystemPropertiesProtection.exe",
                &[],
            ),
            item(
                "remote_settings",
                "system_shortcuts.remote_settings",
                "",
                "SystemPropertiesRemote",
                "SystemPropertiesRemote.exe",
                &[],
            ),
            item(
                "winver",
                "system_shortcuts.winver",
                "",
                "winver",
                "winver.exe",
                &[],
            ),
            item(
                "msinfo",
                "system_shortcuts.msinfo",
                "",
                "msinfo32",
                "msinfo32.exe",
                &[],
            ),
            item(
                "dxdiag",
                "system_shortcuts.dxdiag",
                "",
                "dxdiag",
                "dxdiag.exe",
                &[],
            ),
            item(
                "msconfig",
                "system_shortcuts.msconfig",
                "",
                "msconfig",
                "msconfig.exe",
                &[],
            ),
            item(
                "taskmgr",
                "system_shortcuts.taskmgr",
                "",
                "taskmgr",
                "taskmgr.exe",
                &[],
            ),
            item(
                "perfmon",
                "system_shortcuts.perfmon",
                "",
                "perfmon",
                "perfmon.exe",
                &[],
            ),
            item(
                "resmon",
                "system_shortcuts.resmon",
                "",
                "resmon",
                "resmon.exe",
                &[],
            ),
            item(
                "reliability",
                "system_shortcuts.reliability",
                "",
                "perfmon /rel",
                "perfmon.exe",
                &["/rel"],
            ),
            item(
                "memory_diag",
                "system_shortcuts.memory_diag",
                "",
                "mdsched.exe",
                "mdsched.exe",
                &[],
            ),
            item(
                "regedit",
                "system_shortcuts.regedit",
                "",
                "regedit",
                "regedit.exe",
                &[],
            ),
            item(
                "mstsc",
                "system_shortcuts.mstsc",
                "",
                "mstsc",
                "mstsc.exe",
                &[],
            ),
        ],
    },
    Group {
        id: "management",
        name_key: "system_shortcuts.group_management",
        entries: &[
            item(
                "compmgmt",
                "system_shortcuts.compmgmt",
                "",
                "compmgmt.msc",
                "compmgmt.msc",
                &[],
            ),
            item(
                "devmgmt",
                "system_shortcuts.devmgmt",
                "",
                "devmgmt.msc",
                "devmgmt.msc",
                &[],
            ),
            item(
                "diskmgmt",
                "system_shortcuts.diskmgmt",
                "",
                "diskmgmt.msc",
                "diskmgmt.msc",
                &[],
            ),
            item(
                "services",
                "system_shortcuts.services",
                "",
                "services.msc",
                "services.msc",
                &[],
            ),
            item(
                "eventvwr",
                "system_shortcuts.eventvwr",
                "",
                "eventvwr.msc",
                "eventvwr.msc",
                &[],
            ),
            item(
                "taskschd",
                "system_shortcuts.taskschd",
                "",
                "taskschd.msc",
                "taskschd.msc",
                &[],
            ),
            item(
                "fsmgmt",
                "system_shortcuts.fsmgmt",
                "",
                "fsmgmt.msc",
                "fsmgmt.msc",
                &[],
            ),
            item(
                "dcomcnfg",
                "system_shortcuts.dcomcnfg",
                "",
                "dcomcnfg",
                "dcomcnfg.exe",
                &[],
            ),
            item(
                "odbcad32",
                "system_shortcuts.odbcad32",
                "",
                "odbcad32.exe",
                "odbcad32.exe",
                &[],
            ),
            item(
                "wmimgmt",
                "system_shortcuts.wmimgmt",
                "",
                "wmimgmt.msc",
                "wmimgmt.msc",
                &[],
            ),
        ],
    },
    Group {
        id: "network",
        name_key: "system_shortcuts.group_network",
        entries: &[
            item(
                "ncpa",
                "system_shortcuts.ncpa",
                "",
                "ncpa.cpl",
                "ncpa.cpl",
                &[],
            ),
            item(
                "network_sharing",
                "system_shortcuts.network_sharing",
                "",
                "control.exe /name Microsoft.NetworkAndSharingCenter",
                "control.exe",
                &["/name", "Microsoft.NetworkAndSharingCenter"],
            ),
            item(
                "firewall_legacy",
                "system_shortcuts.firewall_legacy",
                "",
                "firewall.cpl",
                "firewall.cpl",
                &[],
            ),
            item(
                "firewall",
                "system_shortcuts.firewall",
                "",
                "wf.msc",
                "wf.msc",
                &[],
            ),
            item(
                "inetcpl",
                "system_shortcuts.inetcpl",
                "",
                "inetcpl.cpl",
                "inetcpl.cpl",
                &[],
            ),
        ],
    },
    Group {
        id: "media",
        name_key: "system_shortcuts.group_media",
        entries: &[
            item(
                "sound",
                "system_shortcuts.sound",
                "",
                "mmsys.cpl",
                "mmsys.cpl",
                &[],
            ),
            item(
                "playback_devices",
                "system_shortcuts.playback_devices",
                "",
                "control mmsys.cpl,,0",
                "control.exe",
                &["mmsys.cpl,,0"],
            ),
            item(
                "recording_devices",
                "system_shortcuts.recording_devices",
                "",
                "control mmsys.cpl,,1",
                "control.exe",
                &["mmsys.cpl,,1"],
            ),
            item(
                "sound_scheme",
                "system_shortcuts.sound_scheme",
                "",
                "control mmsys.cpl,,2",
                "control.exe",
                &["mmsys.cpl,,2"],
            ),
            item(
                "volume_mixer",
                "system_shortcuts.volume_mixer",
                "",
                "sndvol",
                "sndvol.exe",
                &[],
            ),
            item(
                "display",
                "system_shortcuts.display",
                "",
                "desk.cpl",
                "desk.cpl",
                &[],
            ),
            item(
                "screensaver",
                "system_shortcuts.screensaver",
                "",
                "control desk.cpl,,1",
                "control.exe",
                &["desk.cpl,,1"],
            ),
            item(
                "desktop_icons",
                "system_shortcuts.desktop_icons",
                "",
                "rundll32.exe shell32.dll,Control_RunDLL desk.cpl,,0",
                "rundll32.exe",
                &["shell32.dll,Control_RunDLL", "desk.cpl,,0"],
            ),
            item(
                "color_management",
                "system_shortcuts.color_management",
                "",
                "colorcpl.exe",
                "colorcpl.exe",
                &[],
            ),
            item(
                "joy_cpl",
                "system_shortcuts.joy_cpl",
                "",
                "joy.cpl",
                "joy.cpl",
                &[],
            ),
        ],
    },
    Group {
        id: "storage",
        name_key: "system_shortcuts.group_storage",
        entries: &[
            item(
                "cleanmgr",
                "system_shortcuts.cleanmgr",
                "",
                "cleanmgr",
                "cleanmgr.exe",
                &[],
            ),
            item(
                "dfrgui",
                "system_shortcuts.dfrgui",
                "",
                "dfrgui",
                "dfrgui.exe",
                &[],
            ),
            item(
                "rstrui",
                "system_shortcuts.rstrui",
                "",
                "rstrui.exe",
                "rstrui.exe",
                &[],
            ),
            item(
                "backup_restore",
                "system_shortcuts.backup_restore",
                "",
                "control.exe /name Microsoft.BackupAndRestore",
                "control.exe",
                &["/name", "Microsoft.BackupAndRestore"],
            ),
            item(
                "file_history",
                "system_shortcuts.file_history",
                "",
                "control.exe /name Microsoft.FileHistory",
                "control.exe",
                &["/name", "Microsoft.FileHistory"],
            ),
            item(
                "bitlocker",
                "system_shortcuts.bitlocker",
                "",
                "control.exe /name Microsoft.BitLockerDriveEncryption",
                "control.exe",
                &["/name", "Microsoft.BitLockerDriveEncryption"],
            ),
            item(
                "storage_spaces",
                "system_shortcuts.storage_spaces",
                "",
                "control.exe /name Microsoft.StorageSpaces",
                "control.exe",
                &["/name", "Microsoft.StorageSpaces"],
            ),
        ],
    },
    Group {
        id: "security",
        name_key: "system_shortcuts.group_security",
        entries: &[
            item(
                "netplwiz",
                "system_shortcuts.netplwiz",
                "",
                "netplwiz",
                "netplwiz.exe",
                &[],
            ),
            item(
                "userpasswords2",
                "system_shortcuts.userpasswords2",
                "",
                "control userpasswords2",
                "control.exe",
                &["userpasswords2"],
            ),
            item(
                "uac_settings",
                "system_shortcuts.uac_settings",
                "",
                "UserAccountControlSettings",
                "UserAccountControlSettings.exe",
                &[],
            ),
            item(
                "credential_manager",
                "system_shortcuts.credential_manager",
                "",
                "control.exe /name Microsoft.CredentialManager",
                "control.exe",
                &["/name", "Microsoft.CredentialManager"],
            ),
            item(
                "certmgr",
                "system_shortcuts.certmgr",
                "",
                "certmgr.msc",
                "certmgr.msc",
                &[],
            ),
            item(
                "certlm",
                "system_shortcuts.certlm",
                "",
                "certlm.msc",
                "certlm.msc",
                &[],
            ),
            item(
                "gpedit",
                "system_shortcuts.gpedit",
                "system_shortcuts.gpedit_note",
                "gpedit.msc",
                "gpedit.msc",
                &[],
            ),
            item(
                "secpol",
                "system_shortcuts.secpol",
                "system_shortcuts.secpol_note",
                "secpol.msc",
                "secpol.msc",
                &[],
            ),
            item(
                "lusrmgr",
                "system_shortcuts.lusrmgr",
                "system_shortcuts.lusrmgr_note",
                "lusrmgr.msc",
                "lusrmgr.msc",
                &[],
            ),
            item(
                "windows_security",
                "system_shortcuts.windows_security",
                "",
                "windowsdefender:",
                "windowsdefender:",
                &[],
            ),
        ],
    },
    Group {
        id: "input",
        name_key: "system_shortcuts.group_input",
        entries: &[
            item(
                "timedate",
                "system_shortcuts.timedate",
                "",
                "timedate.cpl",
                "timedate.cpl",
                &[],
            ),
            item(
                "intl",
                "system_shortcuts.intl",
                "",
                "intl.cpl",
                "intl.cpl",
                &[],
            ),
            item(
                "mouse",
                "system_shortcuts.mouse",
                "",
                "main.cpl",
                "main.cpl",
                &[],
            ),
            item(
                "keyboard",
                "system_shortcuts.keyboard",
                "",
                "control keyboard",
                "control.exe",
                &["keyboard"],
            ),
            item("osk", "system_shortcuts.osk", "", "osk", "osk.exe", &[]),
            item(
                "charmap",
                "system_shortcuts.charmap",
                "",
                "charmap",
                "charmap.exe",
                &[],
            ),
        ],
    },
];

pub(super) fn find(id: &str) -> Option<&'static Entry> {
    GROUPS
        .iter()
        .flat_map(|group| group.entries)
        .find(|entry| entry.id == id)
}

pub(super) fn terms(query: &str) -> Vec<String> {
    query.split_whitespace().map(str::to_lowercase).collect()
}

pub(super) fn matches(
    entry: &Entry,
    terms: &[String],
    translate: impl Fn(&'static str) -> String,
) -> bool {
    if terms.is_empty() {
        return true;
    }
    let mut haystack = String::new();
    haystack.push_str(&translate(entry.name_key));
    haystack.push(' ');
    if !entry.note_key.is_empty() {
        haystack.push_str(&translate(entry.note_key));
        haystack.push(' ');
    }
    haystack.push_str(entry.target);
    let haystack = haystack.to_lowercase();
    terms.iter().all(|term| haystack.contains(term))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::locale::default_text;
    use std::collections::BTreeSet;

    fn text(key: &'static str) -> String {
        let value = default_text(key);
        assert_ne!(value, key, "缺少词条 {key}");
        value.to_owned()
    }

    fn filtered(query: &str) -> Vec<&'static str> {
        let terms = terms(query);
        GROUPS
            .iter()
            .flat_map(|group| group.entries)
            .filter(|entry| matches(entry, &terms, text))
            .map(|entry| entry.id)
            .collect()
    }

    #[test]
    fn catalog_has_eight_groups_and_72_unique_entries() {
        assert_eq!(GROUPS.len(), 8);
        let counts: Vec<usize> = GROUPS.iter().map(|group| group.entries.len()).collect();
        assert_eq!(counts, [9, 15, 10, 5, 10, 7, 10, 6]);
        let ids: Vec<&str> = GROUPS
            .iter()
            .flat_map(|group| group.entries)
            .map(|entry| entry.id)
            .collect();
        assert_eq!(ids.len(), 72);
        assert_eq!(ids.iter().copied().collect::<BTreeSet<_>>().len(), 72);
        let targets: Vec<&str> = GROUPS
            .iter()
            .flat_map(|group| group.entries)
            .map(|entry| entry.target)
            .collect();
        assert_eq!(
            targets,
            [
                "control",
                "shell:::{ED7BA470-8E54-465E-825C-99712043E01C}",
                "appwiz.cpl",
                "optionalfeatures",
                "control.exe /name Microsoft.DefaultPrograms",
                "control folders",
                "control fonts",
                "control printers",
                "powercfg.cpl",
                "sysdm.cpl",
                "SystemPropertiesAdvanced",
                "SystemPropertiesProtection",
                "SystemPropertiesRemote",
                "winver",
                "msinfo32",
                "dxdiag",
                "msconfig",
                "taskmgr",
                "perfmon",
                "resmon",
                "perfmon /rel",
                "mdsched.exe",
                "regedit",
                "mstsc",
                "compmgmt.msc",
                "devmgmt.msc",
                "diskmgmt.msc",
                "services.msc",
                "eventvwr.msc",
                "taskschd.msc",
                "fsmgmt.msc",
                "dcomcnfg",
                "odbcad32.exe",
                "wmimgmt.msc",
                "ncpa.cpl",
                "control.exe /name Microsoft.NetworkAndSharingCenter",
                "firewall.cpl",
                "wf.msc",
                "inetcpl.cpl",
                "mmsys.cpl",
                "control mmsys.cpl,,0",
                "control mmsys.cpl,,1",
                "control mmsys.cpl,,2",
                "sndvol",
                "desk.cpl",
                "control desk.cpl,,1",
                "rundll32.exe shell32.dll,Control_RunDLL desk.cpl,,0",
                "colorcpl.exe",
                "joy.cpl",
                "cleanmgr",
                "dfrgui",
                "rstrui.exe",
                "control.exe /name Microsoft.BackupAndRestore",
                "control.exe /name Microsoft.FileHistory",
                "control.exe /name Microsoft.BitLockerDriveEncryption",
                "control.exe /name Microsoft.StorageSpaces",
                "netplwiz",
                "control userpasswords2",
                "UserAccountControlSettings",
                "control.exe /name Microsoft.CredentialManager",
                "certmgr.msc",
                "certlm.msc",
                "gpedit.msc",
                "secpol.msc",
                "lusrmgr.msc",
                "windowsdefender:",
                "timedate.cpl",
                "intl.cpl",
                "main.cpl",
                "control keyboard",
                "osk",
                "charmap",
            ]
        );
        for group in GROUPS {
            assert!(!group.id.is_empty());
            let _ = text(group.name_key);
            for entry in group.entries {
                assert!(!entry.program.is_empty());
                assert!(!entry.args.iter().any(|arg| arg.is_empty()));
                let _ = text(entry.name_key);
                if !entry.note_key.is_empty() {
                    let _ = text(entry.note_key);
                }
                let command = format!("{} {}", entry.program, entry.args.join(" ")).to_lowercase();
                assert!(
                    !command.contains("cmd")
                        && !command.contains("powershell")
                        && !command.contains("wscript"),
                    "{} 不应通过 shell 解释器启动",
                    entry.id
                );
            }
        }
        let god = find("god_mode").unwrap();
        assert_eq!(god.program, "explorer.exe");
        assert_eq!(god.args, ["shell:::{ED7BA470-8E54-465E-825C-99712043E01C}"]);
        let printers = find("devices_printers").unwrap();
        assert_eq!(printers.program, "control.exe");
        assert_eq!(printers.args, ["printers"]);
        let sharing = find("network_sharing").unwrap();
        assert_eq!(sharing.program, "control.exe");
        assert_eq!(sharing.args, ["/name", "Microsoft.NetworkAndSharingCenter"]);
        let desktop = find("desktop_icons").unwrap();
        assert_eq!(desktop.program, "rundll32.exe");
        assert_eq!(desktop.args, ["shell32.dll,Control_RunDLL", "desk.cpl,,0"]);
        let reliability = find("reliability").unwrap();
        assert_eq!(reliability.program, "perfmon.exe");
        assert_eq!(reliability.args, ["/rel"]);
    }

    #[test]
    fn search_matches_names_notes_and_targets() {
        assert_eq!(filtered("").len(), 72);
        assert_eq!(filtered("   ").len(), 72);
        let control = filtered("CONTROL");
        assert!(control.contains(&"control_panel"));
        assert!(control.contains(&"devices_printers"));
        assert!(control.contains(&"network_sharing"));
        assert_eq!(filtered("  sysdm  "), ["system_properties"]);
        assert_eq!(filtered("程序和功能"), ["appwiz"]);
        assert_eq!(filtered("高级 防火墙"), ["firewall"]);
        assert_eq!(filtered("regedit"), ["regedit"]);
        assert_eq!(filtered("家庭版"), ["gpedit", "secpol", "lusrmgr"]);
        assert_eq!(filtered("超级控制面板"), ["god_mode"]);
        assert!(filtered("cmd /c calc").is_empty());
        assert!(filtered("powershell").is_empty());
        assert!(filtered("没有这个入口").is_empty());
    }
}
