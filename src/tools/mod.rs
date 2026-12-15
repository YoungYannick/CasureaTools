mod codec;
mod convert;
mod editor;
mod generate;
mod network;
mod text;
mod transform;

pub use crate::services::{
    encoding::{decode, encode},
    jobs::Jobs,
};
use crate::{AppWindow, I18n, Tools};
use slint::{ComponentHandle, ModelRc, SharedString};
use std::{
    io::{Read, Write},
    path::Path,
};

const TEXT_LIMIT: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct Issue {
    key: &'static str,
    args: Vec<(&'static str, String)>,
}
impl Issue {
    pub fn new(key: &'static str) -> Self {
        Self { key, args: vec![] }
    }
    pub fn with(mut self, name: &'static str, value: impl ToString) -> Self {
        self.args.push((name, value.to_string()));
        self
    }
    pub fn text(&self, app: &AppWindow) -> SharedString {
        let mut s = tr(app, self.key).to_string();
        for (name, value) in &self.args {
            s = s.replace(&format!("{{{name}}}"), value);
        }
        s.into()
    }
    fn show(self, app: &AppWindow) {
        app.global::<Tools>().invoke_notice(self.text(app));
    }
}

pub fn tr(app: &AppWindow, key: &str) -> SharedString {
    app.global::<I18n>().invoke_tr(key.into())
}
pub fn model<T: Clone + 'static>(vec: Vec<T>) -> ModelRc<T> {
    ModelRc::new(slint::VecModel::from(vec))
}

pub fn read(path: &Path, limit: usize) -> Result<Vec<u8>, Issue> {
    let mut bytes = Vec::new();
    let file = std::fs::File::open(path).map_err(|_| Issue::new("tool.read"))?;
    if !file.metadata().is_ok_and(|m| m.is_file()) {
        return Err(Issue::new("tool.read"));
    }
    file.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Issue::new("tool.read"))?;
    if bytes.len() > limit {
        Err(Issue::new("tool.limit"))
    } else {
        Ok(bytes)
    }
}

pub fn save(path: &Path, bytes: &[u8]) -> Result<(), Issue> {
    // 在用户选择的目录写完后再替换，写入失败保留原文件
    let err = || Issue::new("tool.write");
    let mut file =
        tempfile::NamedTempFile::new_in(path.parent().ok_or_else(err)?).map_err(|_| err())?;
    file.write_all(bytes)
        .and_then(|_| file.as_file().sync_all())
        .map_err(|_| err())?;
    file.persist(path).map_err(|_| err())?;
    Ok(())
}

pub fn install(app: &AppWindow, jobs: &Jobs) {
    let api = app.global::<Tools>();
    api.set_encodings(model(
        crate::services::encoding::NAMES
            .into_iter()
            .map(Into::into)
            .collect(),
    ));
    let weak = app.as_weak();
    api.on_copy(move |text| {
        if let Some(app) = weak.upgrade() {
            app.invoke_copy(text);
        }
    });
    let weak = app.as_weak();
    api.on_paste(
        move || match arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
            Ok(s) if s.len() <= TEXT_LIMIT => s.into(),
            result => {
                if let Some(app) = weak.upgrade() {
                    Issue::new(if result.is_ok() {
                        "tool.limit"
                    } else {
                        "tool.clipboard"
                    })
                    .show(&app);
                }
                SharedString::default()
            }
        },
    );
    editor::install(app, jobs);
    transform::install(app, jobs);
    convert::timestamp::install(app, jobs);
    convert::radix::install(app, jobs);
    convert::cron::install(app, jobs);
    generate::hash::install(app, jobs);
    generate::password::install(app, jobs);
    generate::uuid::install(app, jobs);
    codec::base64_image::install(app, jobs);
    text::diff::install(app, jobs);
    network::install(app, jobs);
}

// Winit 为同一次拖放逐个发送文件事件，合并后再提交给对应页面
#[derive(Default)]
pub struct Drops {
    timer: slint::Timer,
    paths: std::rc::Rc<std::cell::RefCell<Vec<std::path::PathBuf>>>,
    x: f32,
}
impl Drops {
    pub fn handle(
        &mut self,
        app: &AppWindow,
        jobs: &Jobs,
        event: &slint::winit_030::winit::event::WindowEvent,
    ) {
        use slint::winit_030::winit::event::WindowEvent;
        let path = match event {
            WindowEvent::CursorMoved { position, .. } => {
                self.x = position.x as f32 / app.window().scale_factor();
                return;
            }
            WindowEvent::DroppedFile(path) => path,
            _ => return,
        };
        let page = app.get_page().id;
        let right = self.x > app.get_split_x();
        let paths = self.paths.clone();
        if paths.borrow().len() <= 256 {
            paths.borrow_mut().push(path.clone());
        }
        let jobs = jobs.clone();
        let weak = app.as_weak();
        self.timer.start(
            slint::TimerMode::SingleShot,
            std::time::Duration::from_millis(65),
            move || {
                let files = paths.take();
                let Some(app) = weak.upgrade() else { return };
                if app.get_page().id != page {
                    return;
                }
                let slot = match page.as_str() {
                    "diff" if right => "diff-right",
                    "diff" => "diff-left",
                    "base64_image"
                        if right
                            && files.iter().all(|p| {
                                p.extension().is_some_and(|e| e.eq_ignore_ascii_case("txt"))
                            }) =>
                    {
                        "base64_image-text"
                    }
                    id if right && transform::supports(id) => &format!("{id}-result"),
                    id if transform::supports(id) => id,
                    id => {
                        jobs.dispatch(&app, id, files);
                        return;
                    }
                };
                if page == "diff" && files.len() == 2 {
                    editor::drop_file(&app, &jobs, "diff-left", files[0].clone());
                    editor::drop_file(&app, &jobs, "diff-right", files[1].clone());
                } else if let [path] = files.as_slice() {
                    editor::drop_file(&app, &jobs, slot, path.clone());
                } else {
                    Issue::new("tool.single").show(&app);
                }
            },
        );
    }
}
