use crate::tools::{Issue, Jobs, model};
use crate::{AppWindow, Password, Tools};
use rand::rngs::{OsRng, StdRng};
use rand::{SeedableRng, seq::SliceRandom};
use slint::ComponentHandle;
use std::collections::HashSet;
use std::time::{Duration, Instant};

const JOB: &str = "password";
const MAX_LENGTH: usize = 1024;
const MAX_RULE_BYTES: usize = 4096;
const SIMILAR: &str = "0Oo1lI|";

struct Options {
    length: String,
    count: String,
    groups: [bool; 4],
    special: String,
    exclude: String,
    avoid_similar: bool,
    require_all: bool,
}

impl Options {
    fn read(ui: &Password) -> Self {
        Self {
            length: ui.get_size().into(),
            count: ui.get_count().into(),
            groups: [
                ui.get_upper(),
                ui.get_lower(),
                ui.get_digits(),
                ui.get_symbols(),
            ],
            special: ui.get_special().into(),
            exclude: ui.get_exclude().into(),
            avoid_similar: ui.get_avoid_similar(),
            require_all: ui.get_require_all(),
        }
    }

    fn generate(
        &self,
        mut progress: impl FnMut(usize) -> Result<(), Issue>,
    ) -> Result<Vec<String>, Issue> {
        let length = self
            .length
            .trim()
            .parse::<usize>()
            .ok()
            .filter(|n| (1..=MAX_LENGTH).contains(n))
            .ok_or_else(|| Issue::new("password.bad_length").with("max", MAX_LENGTH))?;
        let count = super::quantity(&self.count)?;
        if self.special.len() > MAX_RULE_BYTES || self.exclude.len() > MAX_RULE_BYTES {
            return Err(Issue::new("password.bad_rules").with("max", MAX_RULE_BYTES));
        }
        let mut excluded: HashSet<_> = self.exclude.chars().collect();
        if self.avoid_similar {
            excluded.extend(SIMILAR.chars());
        }
        let mut required = Vec::new();
        let mut allowed = Vec::new();
        for (enabled, chars) in self.groups.into_iter().zip([
            "ABCDEFGHIJKLMNOPQRSTUVWXYZ",
            "abcdefghijklmnopqrstuvwxyz",
            "0123456789",
            &self.special,
        ]) {
            if !enabled {
                continue;
            }
            let mut group: Vec<_> = chars
                .chars()
                .filter(|c| !excluded.contains(c) && !c.is_control())
                .collect();
            group.sort_unstable();
            group.dedup();
            allowed.extend_from_slice(&group);
            if self.require_all {
                if group.is_empty() {
                    return Err(Issue::new("password.empty_group"));
                }
                required.push(group);
            }
        }
        if allowed.is_empty() {
            return Err(Issue::new("password.empty"));
        }
        if length < required.len() {
            return Err(Issue::new("password.too_short").with("min", required.len()));
        }
        allowed.sort_unstable();
        allowed.dedup();

        // 每批从系统熵源独立播种，按类别抽取必选字符后打乱其位置
        let mut rng = StdRng::from_rng(OsRng).map_err(|_| Issue::new("password.random"))?;
        let mut chars = Vec::with_capacity(length);
        let mut rows = Vec::with_capacity(count);
        for index in 0..count {
            progress(index)?;
            chars.clear();
            for group in &required {
                let Some(character) = group.choose(&mut rng) else {
                    return Err(Issue::new("password.empty_group"));
                };
                chars.push(*character);
            }
            while chars.len() < length {
                let Some(character) = allowed.choose(&mut rng) else {
                    return Err(Issue::new("password.empty"));
                };
                chars.push(*character);
            }
            if !required.is_empty() {
                chars.shuffle(&mut rng);
            }
            rows.push(chars.iter().collect());
        }
        Ok(rows)
    }
}

pub fn install(app: &AppWindow, jobs: &Jobs) {
    let ui = app.global::<Password>();
    ui.set_similar(SIMILAR.into());
    ui.set_max_size(MAX_LENGTH as i32);
    ui.set_max_count(super::MAX_COUNT as i32);
    let weak = app.as_weak();
    let worker = jobs.clone();
    ui.on_reset(move || {
        worker.cancel(JOB);
        if let Some(app) = weak.upgrade() {
            app.global::<Tools>().invoke_settings();
            let ui = app.global::<Password>();
            ui.set_busy(false);
            ui.set_rows(Default::default());
            ui.set_error(Default::default());
        }
    });
    let weak = app.as_weak();
    ui.on_copy_all(move || {
        if let Some(app) = weak.upgrade() {
            app.invoke_copy(super::join_rows(app.global::<Password>().get_rows()));
        }
    });
    let weak = app.as_weak();
    let jobs = jobs.clone();
    ui.on_generate(move || {
        let Some(app) = weak.upgrade() else {
            return;
        };
        let ui = app.global::<Password>();
        ui.invoke_reset();
        ui.set_busy(true);
        ui.set_done(0);
        let options = Options::read(&ui);
        jobs.run(
            JOB,
            move |token| {
                let mut last_update = Instant::now();
                options.generate(|i| {
                    token.check()?;
                    if last_update.elapsed() > Duration::from_millis(100) {
                        last_update = Instant::now();
                        token.update(move |app| app.global::<Password>().set_done(i as i32));
                    }
                    Ok(())
                })
            },
            |app, result| {
                let ui = app.global::<Password>();
                ui.set_busy(false);
                match result {
                    Ok(rows) => ui.set_rows(model(rows.into_iter().map(Into::into).collect())),
                    Err(error) => ui.set_error(error.text(app)),
                }
            },
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(length: usize) -> Options {
        Options {
            length: length.to_string(),
            count: "12".into(),
            groups: [true; 4],
            special: "🪴!".into(),
            exclude: "!".into(),
            avoid_similar: true,
            require_all: true,
        }
    }

    #[test]
    fn honors_unicode_exclusions_and_required_groups() {
        let rows = rules(4).generate(|_| Ok(())).ok().unwrap();
        assert_eq!(rows.len(), 12);
        for row in rows {
            assert_eq!(row.chars().count(), 4);
            assert!(row.contains('🪴') && !row.contains('!'));
            assert!(row.chars().any(|c| c.is_ascii_digit()));
            assert!(row.chars().any(|c| c.is_ascii_uppercase()));
            assert!(row.chars().any(|c| c.is_ascii_lowercase()));
            assert!(!row.contains(|c| SIMILAR.contains(c)));
        }
    }

    #[test]
    fn refuses_impossible_or_excessive_requests() {
        for length in [0, 3, 1025] {
            assert!(rules(length).generate(|_| Ok(())).is_err());
        }
        let mut opts = rules(5);
        opts.exclude = "!🪴".into();
        assert!(opts.generate(|_| Ok(())).is_err());
        opts.require_all = false;
        assert!(opts.generate(|_| Ok(())).is_ok());
        opts.groups = [false; 4];
        assert!(opts.generate(|_| Ok(())).is_err());
        assert!(super::super::quantity("10001").is_err());
    }
}
