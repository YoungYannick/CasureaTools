use super::{
    Issue, Jobs, TEXT_LIMIT,
    codec::{base64_text, html, url},
    convert::json_yaml,
    model,
};
use crate::{AppWindow, Tools, Transform, TransformAction, TransformOptions, TransformResult};
use slint::{ComponentHandle, Model};

const PAGES: [&str; 4] = ["json_yaml", "html", "url", "base64_text"];

fn process(id: &str, input: &str, options: TransformOptions) -> Result<String, Issue> {
    if input.len() > TEXT_LIMIT {
        return Err(Issue::new("tool.limit"));
    }
    let result = match id {
        "json_yaml" => json_yaml::process(
            input,
            options.reverse,
            options.action == TransformAction::Format,
            options.indent as usize,
            options.compact,
        )?,
        "html" => html::process(input, options.reverse),
        "url" => url::process(input, options.reverse, options.encoding, options.mode)?,
        "base64_text" => base64_text::process(
            input,
            options.reverse,
            options.encoding,
            options.mode == 1,
            options.padding,
            options.columns as usize,
        )?,
        _ => return Err(Issue::new("tool.invalid")),
    };
    if result.len() > TEXT_LIMIT {
        Err(Issue::new("tool.limit"))
    } else {
        Ok(result)
    }
}

pub fn install(app: &AppWindow, jobs: &Jobs) {
    let ui = app.global::<Transform>();
    ui.set_items(model(
        PAGES
            .iter()
            .map(|&id| TransformResult {
                id: id.into(),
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
                    ..Default::default()
                };
                match result {
                    Ok(output) => {
                        item.output = output.into();
                        item.valid = action == TransformAction::Validate;
                        item.formatted = action == TransformAction::Format;
                    }
                    Err(issue) => item.error = issue.text(app),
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
