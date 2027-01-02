use super::helpers::*;
use crate::platform::LaunchError;
use crate::tools::{set_test_launch_result, take_test_launch};
use crate::{AppWindow, QuickLaunch};
use slint::{ComponentHandle, Model};
use std::path::Path;

fn entry_ids(app: &AppWindow) -> Vec<Vec<String>> {
    let groups = app.global::<QuickLaunch>().get_groups();
    (0..groups.row_count())
        .map(|index| {
            let group = groups.row_data(index).unwrap();
            (0..group.entries.row_count())
                .map(|entry| group.entries.row_data(entry).unwrap().id.to_string())
                .collect()
        })
        .collect()
}

pub(super) fn check(app: &AppWindow, logs: &Path) {
    set_test_launch_result(Ok(()));
    let _ = take_test_launch();
    go(app, "system_shortcuts");
    light_layout(app);
    advance(0);
    let ui = app.global::<QuickLaunch>();
    assert_eq!(ui.get_query(), "");
    assert_eq!(ui.get_status(), "");
    assert!(!ui.get_failed());
    let groups = ui.get_groups();
    assert_eq!(groups.row_count(), 8);
    let ids: Vec<String> = (0..groups.row_count())
        .map(|index| groups.row_data(index).unwrap().id.to_string())
        .collect();
    assert_eq!(
        ids,
        [
            "control",
            "diagnostics",
            "management",
            "network",
            "media",
            "storage",
            "security",
            "input"
        ]
    );
    let counts: Vec<String> = (0..groups.row_count())
        .map(|index| groups.row_data(index).unwrap().count.to_string())
        .collect();
    assert_eq!(counts, ["9", "15", "10", "5", "10", "7", "10", "6"]);
    let all_ids = entry_ids(app);
    assert_eq!(all_ids.iter().map(Vec::len).sum::<usize>(), 72);
    assert_eq!(all_ids[0][0], "control_panel");
    assert_eq!(all_ids[0][1], "god_mode");
    assert_eq!(all_ids[1][0], "system_properties");
    assert_eq!(all_ids[2][0], "compmgmt");
    assert_eq!(all_ids[3][1], "network_sharing");
    assert_eq!(all_ids[6][6], "gpedit");
    let first = groups.row_data(0).unwrap().entries.row_data(0).unwrap();
    assert_eq!(first.name, "经典控制面板");
    assert_eq!(
        first.tip,
        "经典控制面板
control"
    );
    let god = groups.row_data(0).unwrap().entries.row_data(1).unwrap();
    assert_eq!(
        god.tip,
        "超级控制面板
shell:::{ED7BA470-8E54-465E-825C-99712043E01C}"
    );
    let gpedit = groups.row_data(6).unwrap().entries.row_data(6).unwrap();
    assert_eq!(
        gpedit.tip,
        "本地组策略编辑器
gpedit.msc
家庭版可能未安装"
    );
    let initial = snapshot(app, "system_shortcuts-light");
    assert!(
        dark_pixels(&initial, 252, 94, 500, 114) > 20,
        "组标题与计数应显示在卡片上方"
    );

    snapshot(app, "system_shortcuts-ready-light");
    click(app, 350.0, 137.0);
    assert_eq!(
        take_test_launch(),
        Some(("control.exe".into(), vec![])),
        "按钮应只启动目录中的固定目标"
    );
    assert_eq!(ui.get_status(), "", "正常启动不显示底部提示");
    assert!(!ui.get_failed());

    type_into(app, 600.0, 70.0, "sysdm");
    let groups = ui.get_groups();
    assert_eq!(ui.get_query(), "sysdm");
    assert_eq!(groups.row_count(), 1);
    assert_eq!(groups.row_data(0).unwrap().id, "diagnostics");
    assert_eq!(groups.row_data(0).unwrap().entries.row_count(), 1);
    let filtered = groups.row_data(0).unwrap().entries.row_data(0).unwrap();
    assert_eq!(filtered.id, "system_properties");
    assert!(filtered.tip.contains("sysdm.cpl"));
    snapshot(app, "system_shortcuts-filtered-light");
    click(app, 350.0, 137.0);
    assert_eq!(
        take_test_launch(),
        Some(("sysdm.cpl".into(), vec![])),
        "筛选后卡片仍应启动对应固定目标"
    );
    assert_eq!(ui.get_status(), "");
    assert!(!ui.get_failed());

    type_into(app, 600.0, 70.0, "高级 防火墙");
    let groups = ui.get_groups();
    assert_eq!(groups.row_count(), 1);
    assert_eq!(groups.row_data(0).unwrap().entries.row_count(), 1);
    assert_eq!(
        groups.row_data(0).unwrap().entries.row_data(0).unwrap().id,
        "firewall"
    );

    type_into(app, 600.0, 70.0, "REGEDIT");
    let groups = ui.get_groups();
    assert_eq!(groups.row_count(), 1);
    assert_eq!(
        groups.row_data(0).unwrap().entries.row_data(0).unwrap().id,
        "regedit"
    );

    type_into(app, 600.0, 70.0, "cmd /c calc");
    let groups = ui.get_groups();
    assert_eq!(groups.row_count(), 0);
    snapshot(app, "system_shortcuts-empty-light");
    assert_eq!(take_test_launch(), None, "搜索框内容不能触发启动");

    click(app, 1246.0, 70.0);
    let groups = ui.get_groups();
    assert_eq!(ui.get_query(), "", "清空按钮应恢复全部入口");
    assert_eq!(groups.row_count(), 8);
    key(app, "gpedit");
    let groups = ui.get_groups();
    assert_eq!(ui.get_query(), "gpedit", "清空搜索后焦点应留在输入框");
    assert_eq!(groups.row_count(), 1);
    assert_eq!(
        groups.row_data(0).unwrap().entries.row_data(0).unwrap().id,
        "gpedit"
    );

    set_test_launch_result(Err(LaunchError::Missing));
    let before = snapshot(app, "system_shortcuts-gpedit-light");
    click(app, 350.0, 137.0);
    assert_eq!(take_test_launch(), Some(("gpedit.msc".into(), vec![])));
    assert!(ui.get_failed());
    assert!(
        ui.get_status().contains("本地组策略编辑器") && ui.get_status().contains("未安装"),
        "{}",
        ui.get_status()
    );
    transition(
        app,
        &before,
        [252, 640, 1264, 712],
        5,
        "错误状态提示出现",
        [
            "system_shortcuts-error-entering",
            "system_shortcuts-error-light",
        ],
    );

    set_test_launch_result(Err(LaunchError::Denied));
    ui.invoke_launch("secpol".into());
    assert!(ui.get_failed());
    assert!(
        ui.get_status().contains("本地安全策略") && ui.get_status().contains("授权"),
        "{}",
        ui.get_status()
    );
    assert_eq!(take_test_launch(), Some(("secpol.msc".into(), vec![])));

    set_test_launch_result(Err(LaunchError::Failed));
    ui.invoke_launch("regedit".into());
    assert!(ui.get_failed());
    assert!(
        ui.get_status().contains("注册表编辑器") && ui.get_status().contains("组件"),
        "{}",
        ui.get_status()
    );
    assert_eq!(take_test_launch(), Some(("regedit.exe".into(), vec![])));

    set_test_launch_result(Ok(()));
    type_into(app, 600.0, 70.0, "Microsoft.NetworkAndSharingCenter");
    let groups = ui.get_groups();
    assert_eq!(groups.row_count(), 1);
    assert_eq!(
        groups.row_data(0).unwrap().entries.row_data(0).unwrap().id,
        "network_sharing"
    );
    click(app, 350.0, 137.0);
    assert_eq!(
        take_test_launch(),
        Some((
            "control.exe".into(),
            vec!["/name".into(), "Microsoft.NetworkAndSharingCenter".into()]
        )),
        "带固定参数的目标应保留参数且不拼接用户输入"
    );
    assert_eq!(ui.get_status(), "");
    assert!(!ui.get_failed());

    click(app, 1246.0, 70.0);
    let groups = ui.get_groups();
    assert_eq!(ui.get_query(), "");
    assert_eq!(groups.row_count(), 8);

    language(app, 1);
    advance(0);
    let groups = ui.get_groups();
    assert_eq!(groups.row_count(), 8);
    let english = groups.row_data(0).unwrap();
    assert_eq!(english.name, "Control Panel & Programs");
    assert_eq!(
        english.entries.row_data(0).unwrap().name,
        "Classic Control Panel"
    );
    assert_eq!(ui.get_status(), "");
    snapshot(app, "system_shortcuts-en-light");

    dark_and_compact(app, "system_shortcuts");
    snapshot(app, "system_shortcuts-en-compact");
    click(app, 318.0, 137.0);
    assert_eq!(take_test_launch(), Some(("control.exe".into(), vec![])));
    assert_eq!(ui.get_status(), "");
    snapshot(app, "system_shortcuts-en-compact-launched");
    click(app, 365.0, 177.0);
    assert_eq!(
        take_test_launch(),
        Some(("optionalfeatures.exe".into(), vec![])),
        "窄窗口按钮应自动换行并按列对齐"
    );
    assert_eq!(ui.get_status(), "");

    let log = std::fs::read_to_string(logs.join("CasureaTools.log")).unwrap();
    assert!(log.contains("system_shortcuts.launch.started"));
    assert!(log.contains("system_shortcuts.launch.completed"));
    assert!(log.contains("system_shortcuts.launch.failed"));
    assert!(log.contains("entry=\"gpedit\" reason=\"missing\""));
    assert!(!log.contains("cmd /c calc"), "日志不应记录搜索框文本");
    assert!(!log.contains("sysdm"), "日志不应记录搜索词或目标参数");
    assert!(!log.contains("Microsoft.NetworkAndSharingCenter"));

    light_layout(app);
    set_test_launch_result(Ok(()));
    let _ = take_test_launch();
}
