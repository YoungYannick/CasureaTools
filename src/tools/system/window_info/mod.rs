use crate::{
    AppWindow, WindowInfoRow, WindowInspector,
    platform::{PickResult, WindowInfo, WindowPicker, inspect_window},
    services::config::LogLevel,
    tools::{Jobs, model, tr},
};
use slint::winit_030::WinitWindowAccessor;
use slint::{ComponentHandle, Model};
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

const WINDOW_KEYS: [&str; 8] = [
    "window_info.handle",
    "window_info.title",
    "window_info.class",
    "window_info.class_atom",
    "window_info.style",
    "window_info.ex_style",
    "window_info.window_id",
    "window_info.thread_id",
];
const PARENT_KEYS: [&str; 3] = [
    "window_info.parent_handle",
    "window_info.parent_title",
    "window_info.parent_class",
];
const PROCESS_KEYS: [&str; 3] = [
    "window_info.process_id",
    "window_info.process_name",
    "window_info.process_path",
];
const MODULE_KEYS: [&str; 3] = [
    "window_info.instance_handle",
    "window_info.module_name",
    "window_info.module_path",
];

struct State {
    picker: Option<WindowPicker>,
    selected: Option<usize>,
    last_info: Option<WindowInfo>,
    last_refresh: Instant,
    timer: slint::Timer,
}

fn rows(keys: &[&'static str], values: impl IntoIterator<Item = String>) -> Vec<WindowInfoRow> {
    keys.iter()
        .copied()
        .zip(values)
        .map(|(key, value)| WindowInfoRow {
            key: key.into(),
            value: value.into(),
        })
        .collect()
}

fn empty() -> [Vec<WindowInfoRow>; 4] {
    [
        rows(
            &WINDOW_KEYS,
            std::iter::repeat_n(String::new(), WINDOW_KEYS.len()),
        ),
        rows(
            &PARENT_KEYS,
            std::iter::repeat_n(String::new(), PARENT_KEYS.len()),
        ),
        rows(
            &PROCESS_KEYS,
            std::iter::repeat_n(String::new(), PROCESS_KEYS.len()),
        ),
        rows(
            &MODULE_KEYS,
            std::iter::repeat_n(String::new(), MODULE_KEYS.len()),
        ),
    ]
}

fn set_rows(ui: &WindowInspector, sections: [Vec<WindowInfoRow>; 4]) {
    let [window, parent, process, module] = sections;
    ui.set_window_rows(model(window));
    ui.set_parent_rows(model(parent));
    ui.set_process_rows(model(process));
    ui.set_module_rows(model(module));
}

fn present(app: &AppWindow, info: WindowInfo) {
    let ui = app.global::<WindowInspector>();
    set_rows(
        &ui,
        [
            rows(
                &WINDOW_KEYS,
                [
                    info.handle,
                    info.title,
                    info.class_name,
                    info.class_atom,
                    info.style,
                    info.ex_style,
                    info.window_id,
                    info.thread_id,
                ],
            ),
            rows(
                &PARENT_KEYS,
                [info.parent_handle, info.parent_title, info.parent_class],
            ),
            rows(
                &PROCESS_KEYS,
                [info.process_id, info.process_name, info.process_path],
            ),
            rows(
                &MODULE_KEYS,
                [info.instance_handle, info.module_name, info.module_path],
            ),
        ],
    );
    ui.set_has_selection(true);
    ui.set_message(info.message.unwrap_or_default().into());
}

fn clear(app: &AppWindow, message: &'static str) {
    let ui = app.global::<WindowInspector>();
    set_rows(&ui, empty());
    ui.set_has_selection(false);
    ui.set_message(message.into());
}

fn copy_all(app: &AppWindow) {
    let ui = app.global::<WindowInspector>();
    let mut lines = Vec::new();
    for rows in [
        ui.get_window_rows(),
        ui.get_parent_rows(),
        ui.get_process_rows(),
        ui.get_module_rows(),
    ] {
        for row in rows.iter().filter(|row| !row.value.is_empty()) {
            lines.push(format!(
                "{}\t{}",
                tr(app, row.key.as_str()),
                row.value.as_str()
            ));
        }
    }
    if !lines.is_empty() {
        app.invoke_copy(lines.join("\n").into());
    }
}

pub(super) fn install(app: &AppWindow, jobs: &Jobs) {
    let ui = app.global::<WindowInspector>();
    set_rows(&ui, empty());
    ui.set_picking(false);
    ui.set_has_selection(false);
    ui.set_message("".into());

    let shared = Rc::new(RefCell::new(State {
        picker: None,
        selected: None,
        last_info: None,
        last_refresh: Instant::now(),
        timer: slint::Timer::default(),
    }));
    let weak = app.as_weak();
    let state = shared.clone();
    let logger = jobs.clone();
    ui.on_pick(move || {
        let Some(app) = weak.upgrade() else { return };
        let mut state = state.borrow_mut();
        if state.picker.is_some() {
            return;
        }
        let picker = app
            .window()
            .with_winit_window(WindowPicker::start)
            .and_then(Result::ok);
        if let Some(picker) = picker {
            logger.log(LogLevel::Info, "window_info.pick.started", &[]);
            state.picker = Some(picker);
            let ui = app.global::<WindowInspector>();
            ui.set_picking(true);
            ui.set_message("window_info.picking".into());
        } else {
            logger.log(
                LogLevel::Warn,
                "window_info.pick.failed",
                &[("reason", "window_info.capture")],
            );
            app.global::<WindowInspector>()
                .set_message("window_info.capture".into());
        }
    });
    let weak = app.as_weak();
    ui.on_copy_all(move || {
        if let Some(app) = weak.upgrade() {
            copy_all(&app);
        }
    });

    let weak = app.as_weak();
    let state = shared.clone();
    let logger = jobs.clone();
    ui.on_cancel_or_clear(move || {
        let Some(app) = weak.upgrade() else { return };
        let mut state = state.borrow_mut();
        let ui = app.global::<WindowInspector>();
        if let Some(mut picker) = state.picker.take() {
            picker.cancel();
            logger.log(LogLevel::Info, "window_info.pick.cancelled", &[]);
            ui.set_picking(false);
            ui.set_message("".into());
            return;
        }
        let was_refreshing = state.selected.take().is_some();
        state.last_info = None;
        state.last_refresh = Instant::now();
        if was_refreshing {
            logger.log(LogLevel::Info, "window_info.inspect.cleared", &[]);
        }
        clear(&app, "");
    });

    let weak = app.as_weak();
    let state = shared.clone();
    let logger = jobs.clone();
    shared.borrow().timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(50),
        move || {
            let Some(app) = weak.upgrade() else { return };
            let ui = app.global::<WindowInspector>();
            let top_only = ui.get_top_only();
            let hexadecimal = ui.get_hexadecimal();
            let mut state = state.borrow_mut();
            if let Some(picker) = state.picker.as_mut() {
                match picker.poll(top_only) {
                    PickResult::Picking => {}
                    PickResult::Cancelled => {
                        logger.log(LogLevel::Info, "window_info.pick.cancelled", &[]);
                        state.picker = None;
                        let ui = app.global::<WindowInspector>();
                        ui.set_picking(false);
                        ui.set_message("".into());
                    }
                    PickResult::Finished(Some(handle)) => {
                        state.picker = None;
                        state.selected = Some(handle);
                        state.last_refresh = Instant::now();
                        let ui = app.global::<WindowInspector>();
                        ui.set_picking(false);
                        match inspect_window(handle, hexadecimal) {
                            Ok(info) => {
                                logger.log(LogLevel::Info, "window_info.pick.completed", &[]);
                                if let Some(reason) = info.message {
                                    logger.log(
                                        LogLevel::Warn,
                                        "window_info.inspect.partial",
                                        &[("reason", reason)],
                                    );
                                }
                                state.last_info = Some(info.clone());
                                present(&app, info);
                            }
                            Err(message) => {
                                logger.log(
                                    LogLevel::Warn,
                                    "window_info.pick.failed",
                                    &[("reason", message)],
                                );
                                state.selected = None;
                                state.last_info = None;
                                clear(&app, message);
                            }
                        }
                    }
                    PickResult::Finished(None) => {
                        logger.log(
                            LogLevel::Warn,
                            "window_info.pick.failed",
                            &[("reason", "window_info.no_target")],
                        );
                        state.picker = None;
                        let ui = app.global::<WindowInspector>();
                        ui.set_picking(false);
                        ui.set_message("window_info.no_target".into());
                    }
                }
                return;
            }
            if state.last_refresh.elapsed() < Duration::from_secs(1) {
                return;
            }
            state.last_refresh = Instant::now();
            let Some(handle) = state.selected else {
                return;
            };
            match inspect_window(handle, hexadecimal) {
                Ok(info) => {
                    if state.last_info.as_ref() != Some(&info) {
                        if let Some(reason) = info.message
                            && state.last_info.as_ref().and_then(|last| last.message)
                                != Some(reason)
                        {
                            logger.log(
                                LogLevel::Warn,
                                "window_info.inspect.partial",
                                &[("reason", reason)],
                            );
                        }
                        state.last_info = Some(info.clone());
                        present(&app, info);
                    }
                }
                Err(message) => {
                    logger.log(
                        LogLevel::Warn,
                        "window_info.inspect.failed",
                        &[("reason", message)],
                    );
                    state.selected = None;
                    state.last_info = None;
                    clear(&app, message);
                }
            }
        },
    );
}
