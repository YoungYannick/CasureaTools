use super::{
    Issue, Jobs, TEXT_LIMIT,
    codec::{base64_text, html, url},
    convert::structured_data::{self, Action, Format},
    model, tr,
};
use crate::{AppWindow, Tools, Transform, TransformAction, TransformOptions, TransformResult};
use slint::{ComponentHandle, Model};

const PAGES: [&str; 4] = ["structured_data", "html", "url", "base64_text"];

fn process(
    id: &str,
    input: &str,
    options: TransformOptions,
) -> Result<(String, Option<Format>), Issue> {
    if input.len() > TEXT_LIMIT {
        return Err(Issue::new("tool.limit"));
    }
    let (result, detected) = match id {
        "structured_data" => {
            let output_format = Format::from_index(options.output_format)
                .ok_or_else(|| Issue::new("tool.invalid"))?;
            let action = match options.action {
                TransformAction::Validate => Action::Validate,
                TransformAction::Format => Action::Format,
                _ => Action::Convert,
            };
            let outcome = structured_data::process(
                input,
                output_format,
                action,
                options.indent as usize,
                options.compact,
            )?;
            (outcome.output, Some(outcome.detected))
        }
        "html" => (html::process(input, options.reverse), None),
        "url" => (
            url::process(input, options.reverse, options.encoding, options.mode)?,
            None,
        ),
        "base64_text" => (
            base64_text::process(
                input,
                options.reverse,
                options.encoding,
                options.mode == 1,
                options.padding,
                options.columns as usize,
            )?,
            None,
        ),
        _ => return Err(Issue::new("tool.invalid")),
    };
    if result.len() > TEXT_LIMIT {
        Err(Issue::new("tool.limit"))
    } else {
        Ok((result, detected))
    }
}

pub fn install(app: &AppWindow, jobs: &Jobs) {
    let ui = app.global::<Transform>();
    ui.set_items(model(
        PAGES
            .iter()
            .map(|&id| TransformResult {
                id: id.into(),
                detected_format: -1,
                ..Default::default()
            })
            .collect(),
    ));
    let weak = app.as_weak();
    let queue = jobs.clone();
    ui.on_run(move |index, text, options| {
        let Some(app) = weak.upgrade() else { return };
        app.global::<Tools>().invoke_settings();
        let index = index as usize;
        let Some(&id) = PAGES.get(index) else { return };
        let action = options.action;
        let items = app.global::<Transform>().get_items();
        if action == TransformAction::Reset {
            queue.cancel(id);
            items.set_row_data(
                index,
                TransformResult {
                    id: id.into(),
                    detected_format: -1,
                    ..Default::default()
                },
            );
            return;
        }
        // 等待输入和计算时保留上次显示的内容，过期任务不能再交付结果
        if let Some(mut item) = items.row_data(index)
            && !item.busy
        {
            item.busy = true;
            items.set_row_data(index, item);
        }
        if action == TransformAction::Pending {
            queue.cancel(id);
            return;
        }
        let input = text.to_string();
        queue.run(
            id,
            move |_| process(id, &input, options),
            move |app, result| {
                let mut item = TransformResult {
                    id: id.into(),
                    checked: action == TransformAction::Validate,
                    detected_format: -1,
                    ..Default::default()
                };
                match result {
                    Ok((output, detected)) => {
                        item.output = output.into();
                        item.valid = action == TransformAction::Validate;
                        item.formatted = action == TransformAction::Format;
                        item.converted = action == TransformAction::Convert;
                        item.detected_format = detected.map(Format::index).unwrap_or(-1);
                        item.status = if action == TransformAction::Validate {
                            tr(app, "codec.valid")
                        } else if action == TransformAction::Format {
                            tr(app, "document.formatted")
                                .to_string()
                                .replace("{source}", detected.map(Format::name).unwrap_or_default())
                                .into()
                        } else {
                            Default::default()
                        };
                    }
                    Err(issue) => {
                        item.error = issue.text(app);
                        item.error_line = issue.line();
                    }
                }
                app.global::<Transform>()
                    .get_items()
                    .set_row_data(index, item);
            },
        );
    });
}

pub(super) fn supports(id: &str) -> bool {
    PAGES.contains(&id)
}
