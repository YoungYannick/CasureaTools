use crate::tools::{Issue, Jobs, model};
use crate::{AppWindow, Tools, UuidTool};
use slint::{ComponentHandle, Model};
use uuid::Uuid;

const JOB: &str = "uuid";

#[derive(Clone, Copy)]
struct Format {
    upper: bool,
    hyphens: bool,
    braces: bool,
}

impl Format {
    // 原始标识固定为带连字符的小写 UUID，格式变化不触发重新生成
    fn render(self, value: &str) -> String {
        let mut result = String::with_capacity(38);
        if self.braces {
            result.push('{');
        }
        result.extend(value.chars().filter(|ch| self.hyphens || *ch != '-'));
        if self.braces {
            result.push('}');
        }
        if self.upper {
            result.make_ascii_uppercase();
        }
        result
    }
}

fn generate(
    version: i32,
    count: &str,
    ns: &str,
    name: &str,
    mut check: impl FnMut() -> Result<(), Issue>,
) -> Result<Vec<String>, Issue> {
    if version == 1 {
        check()?;
        if name.len() > 1024 * 1024 {
            return Err(Issue::new("tool.limit"));
        }
        let namespace = Uuid::parse_str(ns.trim()).map_err(|_| Issue::new("uuid.bad_namespace"))?;
        let value = Uuid::new_v5(&namespace, name.as_bytes());
        return Ok(vec![value.to_string()]);
    }
    let count = super::quantity(count)?;
    let mut rows = Vec::with_capacity(count);
    for _ in 0..count {
        check()?;
        let value = match version {
            0 => Uuid::new_v4(),
            2 => Uuid::now_v7(),
            _ => return Err(Issue::new("tool.invalid")),
        };
        rows.push(value.to_string());
    }
    Ok(rows)
}

pub fn install(app: &AppWindow, jobs: &Jobs) {
    let ui = app.global::<UuidTool>();
    ui.set_namespace(Uuid::NAMESPACE_DNS.to_string().into());
    ui.set_max_count(super::MAX_COUNT as i32);
    ui.on_render(|value, upper, hyphens, braces| {
        Format {
            upper,
            hyphens,
            braces,
        }
        .render(&value)
        .into()
    });
    ui.on_valid_namespace(|value| Uuid::parse_str(value.trim()).is_ok());
    let weak = app.as_weak();
    ui.on_copy_all(move || {
        let Some(app) = weak.upgrade() else {
            return;
        };
        let ui = app.global::<UuidTool>();
        let format = Format {
            upper: ui.get_upper(),
            hyphens: ui.get_hyphens(),
            braces: ui.get_braces(),
        };
        let values = ui
            .get_rows()
            .iter()
            .map(|v| format.render(&v))
            .collect::<Vec<_>>();
        app.invoke_copy(values.join("\n").into());
    });
    let weak = app.as_weak();
    let worker = jobs.clone();
    ui.on_reset(move || {
        worker.cancel(JOB);
        if let Some(app) = weak.upgrade() {
            app.global::<Tools>().invoke_settings();
            let ui = app.global::<UuidTool>();
            ui.set_busy(false);
            ui.set_rows(Default::default());
            ui.set_error(Default::default());
        }
    });
    let weak = app.as_weak();
    let jobs = jobs.clone();
    ui.on_generate(move || {
        let Some(app) = weak.upgrade() else {
            return;
        };
        let ui = app.global::<UuidTool>();
        ui.invoke_reset();
        let version = ui.get_version();
        let count = ui.get_count().to_string();
        let ns = ui.get_namespace().to_string();
        let name = ui.get_name().to_string();
        ui.set_busy(true);
        jobs.run(
            JOB,
            move |token| generate(version, &count, &ns, &name, || token.check()),
            |app, result| {
                let ui = app.global::<UuidTool>();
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

    #[test]
    fn v5_matches_dns_example_and_keeps_identity_across_styles() {
        let ns = Uuid::NAMESPACE_DNS.to_string();
        assert_eq!(
            generate(1, "1", &ns, "abc", || Err(Issue::new("tool.cancelled")))
                .unwrap_err()
                .key(),
            "tool.cancelled"
        );
        let rows = generate(1, "2", &ns, "www.widgets.com", || Ok(()))
            .ok()
            .unwrap();
        assert_eq!(rows, ["21f7f8de-8051-5b89-8680-0195ef798b6a"]);
        assert_eq!(
            generate(1, "not-a-number", &ns, "www.widgets.com", || Ok(())).unwrap(),
            rows
        );
        let compact = Format {
            upper: true,
            hyphens: false,
            braces: true,
        };
        assert_eq!(
            compact.render(&rows[0]),
            "{21F7F8DE80515B8986800195EF798B6A}"
        );
        assert!(generate(1, "1", "bad", "", || Ok(())).is_err());
    }

    #[test]
    fn random_and_time_based_versions_ignore_v5_fields() {
        for (version, expected) in [(0, 4), (2, 7)] {
            let rows = generate(version, "2", "bad", "", || Ok(())).ok().unwrap();
            assert_ne!(rows[0], rows[1]);
            assert_eq!(
                Uuid::parse_str(&rows[0]).unwrap().get_version_num(),
                expected
            );
        }
    }
}
