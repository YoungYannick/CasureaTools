mod codec;

use crate::tools::Jobs;
use crate::{AppWindow, Gzip, Tools};
use slint::ComponentHandle;

const JOB: &str = "gzip";

pub(crate) fn self_check() -> Result<(), crate::tools::Issue> {
    for encoding in 0..4 {
        for text in ["", "Casurea 中文 + GZip\r\n"] {
            for level in [1, 6, 9] {
                let encoded = codec::process(text, false, encoding, level, || Ok(()))?;
                let decoded = codec::process(&encoded.text, true, encoding, level, || Ok(()))?;
                if decoded.text != text {
                    return Err(crate::tools::Issue::new("tool.failed"));
                }
            }
        }
    }
    Ok(())
}

pub fn install(app: &AppWindow, jobs: &Jobs) {
    let ui = app.global::<Gzip>();
    let weak = app.as_weak();
    let queue = jobs.clone();
    ui.on_reset(move || {
        queue.cancel(JOB);
        let Some(app) = weak.upgrade() else { return };
        let ui = app.global::<Gzip>();
        ui.set_busy(false);
        ui.set_stale(false);
        ui.set_has_result(false);
        ui.set_error(Default::default());
        ui.set_output(Default::default());
    });
    let weak = app.as_weak();
    let queue = jobs.clone();
    ui.on_cancel(move || {
        queue.cancel(JOB);
        let Some(app) = weak.upgrade() else { return };
        let ui = app.global::<Gzip>();
        ui.set_busy(false);
        ui.set_stale(true);
        ui.set_error(crate::tools::tr(&app, "tool.cancelled"));
    });
    let weak = app.as_weak();
    let queue = jobs.clone();
    ui.on_run(move |input, reverse, pending| {
        queue.cancel(JOB);
        let Some(app) = weak.upgrade() else { return };
        app.global::<Tools>().invoke_settings();
        let ui = app.global::<Gzip>();
        ui.set_busy(true);
        ui.set_stale(true);
        ui.set_error(Default::default());
        if pending {
            return;
        }
        let encoding = ui.get_encoding();
        let level = ui.get_level();
        queue.run(
            JOB,
            move |token| codec::process(&input, reverse, encoding, level, || token.check()),
            move |app, result| {
                let ui = app.global::<Gzip>();
                ui.set_busy(false);
                match result {
                    Ok(result) => {
                        ui.set_output(result.text.into());
                        ui.set_plain_bytes(result.plain_bytes.to_string().into());
                        ui.set_gzip_bytes(result.gzip_bytes.to_string().into());
                        ui.set_base64_chars(result.base64_chars.to_string().into());
                        ui.set_ratio(if result.plain_bytes == 0 {
                            "—".into()
                        } else {
                            format!(
                                "{:.1}%",
                                100.0 * result.gzip_bytes as f64 / result.plain_bytes as f64
                            )
                            .into()
                        });
                        ui.set_stale(false);
                        ui.set_has_result(true);
                        ui.set_revision(ui.get_revision().wrapping_add(1));
                    }
                    Err(issue) => ui.set_error(issue.text(app)),
                }
            },
        );
    });
}
