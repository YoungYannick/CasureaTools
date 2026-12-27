mod calc;

use crate::services::jobs::Jobs;
use crate::tools::{model, tr};
use crate::{AppWindow, Subnet, SubnetField, Tools};
use calc::{Family, SubnetError, SubnetInfo, calculate};
use slint::ComponentHandle;

pub fn install(app: &AppWindow, _jobs: &Jobs) {
    present(app);
    let weak = app.as_weak();
    app.global::<Subnet>().on_changed(move || {
        if let Some(app) = weak.upgrade() {
            present(&app);
        }
    });
    let weak = app.as_weak();
    app.global::<Subnet>().on_copy(move |text| {
        if let Some(app) = weak.upgrade() {
            app.global::<Tools>().invoke_copy(text);
        }
    });
}

fn field(
    app: &AppWindow,
    label: &str,
    value: impl Into<slint::SharedString>,
    note: impl Into<slint::SharedString>,
) -> SubnetField {
    SubnetField {
        label: tr(app, label),
        value: value.into(),
        note: note.into(),
    }
}

fn build_fields(app: &AppWindow, info: &SubnetInfo) -> Vec<SubnetField> {
    let family = if info.family == Family::V4 {
        "IPv4"
    } else {
        "IPv6"
    };
    let kind = format!("{family} · {}", tr(app, info.kind));
    let prefix = format!("/{}", info.prefix);
    let mut fields = Vec::new();
    match info.family {
        Family::V4 => {
            fields.push(field(app, "subnet.network", info.network.as_str(), ""));
            fields.push(field(
                app,
                "subnet.broadcast",
                info.broadcast.clone().unwrap_or_default(),
                "",
            ));
            fields.push(field(
                app,
                "subnet.mask",
                info.mask.clone().unwrap_or_default(),
                "",
            ));
            fields.push(field(
                app,
                "subnet.wildcard",
                info.wildcard.clone().unwrap_or_default(),
                "",
            ));
            fields.push(field(
                app,
                "subnet.host_range",
                format!("{} – {}", info.first, info.last),
                "",
            ));
            fields.push(field(
                app,
                "subnet.usable",
                info.usable.as_str(),
                info.usable_note.as_str(),
            ));
            fields.push(field(
                app,
                "subnet.total",
                info.total.as_str(),
                info.total_note.as_str(),
            ));
            fields.push(field(app, "subnet.prefix", prefix, ""));
            fields.push(field(app, "subnet.kind", kind, ""));
        }
        Family::V6 => {
            fields.push(field(app, "subnet.network", info.network.as_str(), ""));
            fields.push(field(app, "subnet.first", info.first.as_str(), ""));
            fields.push(field(app, "subnet.last", info.last.as_str(), ""));
            fields.push(field(app, "subnet.prefix", prefix, ""));
            fields.push(field(
                app,
                "subnet.total",
                info.total.as_str(),
                info.total_note.as_str(),
            ));
            fields.push(field(
                app,
                "subnet.usable",
                info.usable.as_str(),
                info.usable_note.as_str(),
            ));
            fields.push(field(app, "subnet.kind", kind, ""));
        }
    }
    fields
}

fn present(app: &AppWindow) {
    let ui = app.global::<Subnet>();
    let full = ui.get_full_groups();
    let input = ui.get_input();
    match calculate(&input, full) {
        Ok(info) => {
            ui.set_family(if info.family == Family::V6 { 1 } else { 0 });
            ui.set_error("".into());
            ui.set_has_result(true);
            let fields = build_fields(app, &info);
            ui.set_fields(model(fields));
        }
        Err(SubnetError::Empty) => {
            ui.set_family(0);
            ui.set_error("".into());
            ui.set_has_result(false);
            ui.set_fields(Default::default());
        }
        Err(error) => {
            let mut text = tr(app, error.key()).to_string();
            if let Some(max) = error.max() {
                text = text.replace("{max}", &max.to_string());
            }
            ui.set_family(0);
            ui.set_error(text.into());
            ui.set_has_result(false);
            ui.set_fields(Default::default());
        }
    }
}
