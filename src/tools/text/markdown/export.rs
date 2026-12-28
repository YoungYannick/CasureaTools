use super::super::super::{Issue, Jobs, TEXT_LIMIT, decode, encode, save, tr};
use super::SharedSession;
use super::images::{clear_slint_image_cache, read_limited};
use crate::services::lock_unpoisoned;
use crate::services::markdown::parser::ViewState;
use crate::tools::network::file_share::path::{open_verified, validate_component};
use crate::{AppWindow, EditorBus, MarkdownTool, Tools};
use slint::ComponentHandle;
use std::path::PathBuf;

pub(super) fn open_path(app: &AppWindow, jobs: &Jobs, session: &SharedSession, path: PathBuf) {
    let encoding = app.global::<MarkdownTool>().get_encoding();
    let shared = session.clone();
    jobs.run(
        "markdown.open",
        move |token| {
            token.check()?;
            let canonical = crate::tools::network::file_share::path::canonical_selection(&path)
                .map_err(|_| Issue::new("tool.read"))?;
            let base = canonical
                .parent()
                .ok_or_else(|| Issue::new("tool.read"))?
                .to_path_buf();
            let name = canonical
                .file_name()
                .and_then(|name| name.to_str())
                .filter(|name| validate_component(name))
                .ok_or_else(|| Issue::new("tool.read"))?;
            let file =
                open_verified(&base, &base.join(name)).map_err(|_| Issue::new("tool.read"))?;
            let bytes = read_limited(file, TEXT_LIMIT).map_err(|_| Issue::new("tool.limit"))?;
            token.check()?;
            let data = if encoding == 0 {
                bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes)
            } else {
                &bytes
            };
            let text = decode(data, encoding)?;
            if text.len() > TEXT_LIMIT {
                return Err(Issue::new("tool.limit"));
            }
            Ok((text, base))
        },
        move |app, result| match result {
            Ok((text, base)) => {
                {
                    let mut current = lock_unpoisoned(&shared);
                    current.base = Some(base);
                    current.remote_allowed.clear();
                    current.view = ViewState::default();
                    lock_unpoisoned(&current.cache).clear();
                }
                clear_slint_image_cache();
                app.global::<EditorBus>()
                    .invoke_deliver("markdown".into(), text.into());
            }
            Err(issue) => issue.show(app),
        },
    );
}

pub(super) fn export(app: &AppWindow, jobs: &Jobs) {
    let tool = app.global::<MarkdownTool>();
    let Some(mut path) = rfd::FileDialog::new()
        .set_title(tr(app, "markdown.export").as_str())
        .set_file_name("document.md")
        .add_filter(tr(app, "markdown.filter"), &["md", "markdown"])
        .save_file()
    else {
        return;
    };
    if path.extension().is_none() {
        path.set_extension("md");
    }
    let text = tool.get_text().to_string();
    let encoding = tool.get_encoding();
    jobs.run(
        "markdown.export",
        move |token| {
            let bytes = encode(&text, encoding)?;
            token.check()?;
            save(&path, &bytes)
        },
        |app, result| match result {
            Ok(()) => app
                .global::<Tools>()
                .invoke_notice(tr(app, "markdown.exported")),
            Err(issue) => issue.show(app),
        },
    );
}
