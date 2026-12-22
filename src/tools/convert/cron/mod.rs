mod schedule;

use crate::{
    AppWindow, Cron, CronOccurrence, Tools,
    tools::{Jobs, model},
};
use chrono::{Datelike, Local};
use schedule::{Dialect, Failure, Field, MAX_BYTES};
use slint::{ComponentHandle, Model, SharedString};

// 规则索引与页面下拉列表的顺序一致，复合列表保留原始片段
fn split_rule(value: &str) -> (i32, &str, &str) {
    if value == "*" {
        (0, "", "")
    } else if value.contains(',') {
        (3, value, "")
    } else if let Some((range, step)) = value.split_once('/') {
        (4, range, step)
    } else if let Some((start, end)) = value.split_once('-') {
        (2, start, end)
    } else {
        (1, value, "")
    }
}

fn join_rule(mode: i32, first: &str, second: &str) -> String {
    match mode {
        0 => "*".into(),
        2 => format!("{first}-{second}"),
        4 => format!("{first}/{second}"),
        _ => first.to_owned(),
    }
}

fn every_parts(style: Dialect) -> Vec<String> {
    let mut parts = vec!["*".to_owned(); style.fields().len()];
    if style.quartz() {
        // Quartz 要求日期与星期恰有一项不指定，其余字段仍全部选择每个值
        parts[3] = "?".into();
    }
    parts
}

fn switched_expression(reset: bool, expression: &str) -> String {
    if reset {
        String::new()
    } else {
        expression.into()
    }
}

fn choose(ui: &Cron<'_>, index: i32) {
    let style = Dialect::from(ui.get_dialect());
    let Some(field) = style.fields().get(index as usize) else {
        return;
    };
    let Some(part) = ui.get_parts().row_data(index as usize) else {
        return;
    };
    let (mode, first, second) = split_rule(&part);
    let (min, max) = field.bounds(style.quartz());
    ui.set_selected(index);
    ui.set_limits(format!("{min}–{max}").into());
    ui.set_mode(mode);
    ui.set_first(first.into());
    ui.set_second(second.into());
}

fn edited_parts(ui: &Cron<'_>, style: Dialect) -> Vec<String> {
    let mut parts: Vec<_> = ui.get_parts().iter().map(|s| s.to_string()).collect();
    let active = ui.get_selected() as usize;
    if parts.len() != style.fields().len() || active >= parts.len() {
        return Vec::new();
    }
    let value = join_rule(ui.get_mode(), &ui.get_first(), &ui.get_second());
    if style.quartz() && matches!(style.fields()[active], Field::Day | Field::Weekday) {
        // Quartz 的日期和星期必须恰有一项不指定，手写表达式不自动纠错
        let other = if active == 3 { 5 } else { 3 };
        if value != "?" {
            parts[other] = "?".into();
        } else if parts[other] == "?" {
            parts[other] = "*".into();
        }
    }
    parts[active] = value;
    ui.set_expression(parts.join(" ").into());
    parts
}

fn refresh(ui: &Cron<'_>, jobs: &Jobs, manual: bool) {
    jobs.cancel("cron");
    ui.set_busy(false);
    ui.set_invalid_field("".into());
    ui.set_issue("".into());
    ui.set_error("".into());
    let style = Dialect::from(ui.get_dialect());
    let oversized = ui.get_expression().len() > MAX_BYTES;
    let empty = ui.get_expression().trim().is_empty();
    let parts = if manual && empty {
        every_parts(style)
    } else if manual && !oversized {
        ui.get_expression()
            .split_whitespace()
            .map(str::to_owned)
            .collect()
    } else if !manual {
        edited_parts(ui, style)
    } else {
        Vec::new()
    };
    if !empty && (ui.get_expression().len() > MAX_BYTES || parts.len() != style.fields().len()) {
        ui.set_times(Default::default());
        ui.set_parts(Default::default());
        ui.set_issue(
            if ui.get_expression().len() > MAX_BYTES {
                "cron.limit"
            } else {
                "cron.count"
            }
            .into(),
        );
        return;
    }
    ui.set_parts(model(parts.iter().map(SharedString::from).collect()));
    if manual {
        choose(ui, ui.get_selected());
    }
    if empty {
        ui.set_times(Default::default());
        return;
    }
    let schedule = match style.parse(&parts) {
        Ok(value) => value,
        Err(failure) => {
            ui.set_times(Default::default());
            let issue = match failure {
                Failure::Count => "cron.count",
                Failure::QuestionMark => "cron.question",
                Failure::Invalid(field) => {
                    ui.set_invalid_field(field.key().into());
                    "cron.invalid"
                }
            };
            ui.set_issue(issue.into());
            return;
        }
    };
    ui.set_busy(true);
    jobs.run(
        "cron",
        move |token| {
            let mut dates = Vec::with_capacity(5);
            for date in schedule.iter_after(Local::now()).take(5) {
                token.check()?;
                dates.push(date);
            }
            Ok(dates)
        },
        |app, result| {
            let ui = app.global::<Cron>();
            ui.set_busy(false);
            match result {
                Err(err) => {
                    ui.set_times(Default::default());
                    ui.set_error(err.text(app));
                }
                Ok(dates) => {
                    ui.set_times(model(
                        dates
                            .into_iter()
                            .map(|date| CronOccurrence {
                                date: date.format("%Y-%m-%d").to_string().into(),
                                weekday: date.weekday().num_days_from_monday() as i32,
                                time: date.format("%H:%M:%S").to_string().into(),
                            })
                            .collect(),
                    ));
                }
            }
        },
    );
}

pub fn install(app: &AppWindow, jobs: &Jobs) {
    let ui = app.global::<Cron>();
    let weak = app.as_weak();
    let jobs = jobs.clone();
    ui.on_update(move |manual| {
        if let Some(app) = weak.upgrade() {
            app.global::<Tools>().invoke_settings();
            refresh(&app.global::<Cron>(), &jobs, manual);
        }
    });
    let weak = app.as_weak();
    ui.on_select_field(move |index| {
        if let Some(app) = weak.upgrade() {
            choose(&app.global::<Cron>(), index);
        }
    });
    let weak = app.as_weak();
    ui.on_clear(move || {
        let Some(app) = weak.upgrade() else { return };
        app.global::<Tools>().invoke_settings();
        let ui = app.global::<Cron>();
        ui.set_expression("".into());
        ui.invoke_update(true);
    });
    let weak = app.as_weak();
    ui.on_select_mode(move |mode| {
        let Some(app) = weak.upgrade() else { return };
        app.global::<Tools>().invoke_settings();
        let ui = app.global::<Cron>();
        let style = Dialect::from(ui.get_dialect());
        let Some(field) = style.fields().get(ui.get_selected() as usize) else {
            return;
        };
        let (min, max) = field.bounds(style.quartz());
        let (a, b) = match mode {
            0 => (String::new(), String::new()),
            2 => (min.to_string(), max.to_string()),
            3 => (format!("{min},{max}"), String::new()),
            4 => ("*".into(), "2".into()),
            5 => ("?".into(), String::new()),
            _ => (min.to_string(), String::new()),
        };
        ui.set_mode(if mode == 5 { 1 } else { mode });
        ui.set_first(a.into());
        ui.set_second(b.into());
        ui.invoke_update(false);
    });
    let weak = app.as_weak();
    ui.on_style(move |index, reset| {
        let Some(app) = weak.upgrade() else { return };
        app.global::<Tools>().invoke_settings();
        let ui = app.global::<Cron>();
        ui.set_expression(switched_expression(reset, &ui.get_expression()).into());
        ui.set_dialect(index);
        let style = Dialect::from(index);
        ui.set_fields(model(
            style.fields().iter().map(|f| f.key().into()).collect(),
        ));
        ui.set_selected(if style == Dialect::Unix { 4 } else { 5 });
        ui.invoke_update(true);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visual_rules_preserve_manual_values() {
        for input in [
            "*",
            "0",
            "MON-FRI",
            "MON,WED,FRI",
            "*/5",
            "1-19/2",
            "8,10-14/2",
            "?",
            "LW",
            "7#4",
        ] {
            let (mode, a, b) = split_rule(input);
            assert_eq!(join_rule(mode, a, b), input);
        }
    }

    #[test]
    fn empty_expression_uses_editable_every_value_rules() {
        assert_eq!(every_parts(Dialect::Unix).join(" "), "* * * * *");
        assert_eq!(every_parts(Dialect::WithSeconds).join(" "), "* * * * * *");
        assert_eq!(every_parts(Dialect::Quartz).join(" "), "* * * ? * *");
        assert_eq!(every_parts(Dialect::QuartzYear).join(" "), "* * * ? * * *");
        for style in [
            Dialect::Unix,
            Dialect::WithSeconds,
            Dialect::Quartz,
            Dialect::QuartzYear,
        ] {
            assert!(style.parse(&every_parts(style)).is_ok(), "{style:?}");
        }
    }

    #[test]
    fn initial_dialect_keeps_expression_empty() {
        assert_eq!(switched_expression(true, "manual"), "");
        assert_eq!(switched_expression(false, ""), "");
        assert_eq!(switched_expression(false, "manual"), "manual");
    }
}
