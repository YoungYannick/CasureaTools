mod parse;

use crate::services::jobs::Jobs;
use crate::tools::{Issue, tr};
use crate::{AppWindow, Jwt, Tools};
use parse::{Claim, Claims, JwtError};
use slint::ComponentHandle;
use std::time::Duration;

const JOB: &str = "jwt";

fn issue(error: JwtError) -> Issue {
    match error {
        JwtError::Segments(count) => Issue::new("jwt.segments").with("count", count),
        JwtError::EmptyPart(part) => Issue::new("jwt.empty_part").with("part", part),
        JwtError::InvalidChar { part, pos } => Issue::new("jwt.invalid_char")
            .with("part", part)
            .with("pos", pos),
        JwtError::InvalidPadding { part, pos } => Issue::new("jwt.invalid_padding")
            .with("part", part)
            .with("pos", pos),
        JwtError::InvalidLength { part } => Issue::new("jwt.invalid_length").with("part", part),
        JwtError::InvalidUtf8 { part } => Issue::new("jwt.invalid_utf8").with("part", part),
        JwtError::InvalidJson { part, line, column } => Issue::new("jwt.invalid_json")
            .with("part", part)
            .with("line", line)
            .with("column", column),
        JwtError::NotObject { part } => Issue::new("jwt.not_object").with("part", part),
        JwtError::TooLong { part } => Issue::new("jwt.too_long").with("part", part),
    }
}

pub fn install(app: &AppWindow, jobs: &Jobs) {
    clear_decoded(app);
    let weak = app.as_weak();
    let queue = jobs.clone();
    app.global::<Jwt>().on_decode(move || {
        let Some(app) = weak.upgrade() else { return };
        let ui = app.global::<Jwt>();
        let token = ui.get_token().to_string();
        if token.trim().is_empty() {
            queue.cancel(JOB);
            ui.set_busy(false);
            clear_decoded(&app);
            ui.set_error(tr(&app, "jwt.empty_token"));
            return;
        }
        ui.set_busy(true);
        ui.set_error("".into());
        queue.run_with_timeout(
            JOB,
            Duration::from_secs(5),
            move |guard| {
                let decoded = parse::decode(&token).map_err(issue)?;
                guard.check()?;
                Ok(decoded)
            },
            move |app, result| {
                let ui = app.global::<Jwt>();
                ui.set_busy(false);
                match result {
                    Ok(decoded) => {
                        ui.set_header(decoded.header.into());
                        ui.set_payload(decoded.payload.into());
                        ui.set_raw_header(decoded.raw_header.into());
                        ui.set_raw_payload(decoded.raw_payload.into());
                        ui.set_raw_signature(decoded.signature.into());
                        apply_claims(app, &decoded.claims);
                        ui.set_error("".into());
                        ui.set_decoded(true);
                    }
                    Err(error) => {
                        clear_decoded(app);
                        ui.set_error(error.text(app));
                    }
                }
            },
        );
    });
    let weak = app.as_weak();
    let queue = jobs.clone();
    app.global::<Jwt>().on_reencode(move || {
        let Some(app) = weak.upgrade() else { return };
        let ui = app.global::<Jwt>();
        if !ui.get_decoded() {
            return;
        }
        let header = ui.get_header().to_string();
        let payload = ui.get_payload().to_string();
        let signature = ui.get_raw_signature().to_string();
        ui.set_busy(true);
        ui.set_error("".into());
        queue.run_with_timeout(
            JOB,
            Duration::from_secs(5),
            move |guard| {
                let encoded = parse::reencode(&header, &payload, &signature).map_err(issue)?;
                guard.check()?;
                Ok(encoded)
            },
            move |app, result| {
                let ui = app.global::<Jwt>();
                ui.set_busy(false);
                match result {
                    Ok(encoded) => {
                        ui.set_token(encoded.token.into());
                        ui.set_raw_header(encoded.header_segment.into());
                        ui.set_raw_payload(encoded.payload_segment.into());
                        apply_claims(app, &encoded.claims);
                        ui.set_error("".into());
                    }
                    Err(error) => {
                        ui.set_error(error.text(app));
                    }
                }
            },
        );
    });
    let weak = app.as_weak();
    let queue = jobs.clone();
    app.global::<Jwt>().on_clear(move || {
        queue.cancel(JOB);
        let Some(app) = weak.upgrade() else { return };
        let ui = app.global::<Jwt>();
        ui.set_busy(false);
        ui.set_token("".into());
        ui.set_header("".into());
        ui.set_payload("".into());
        ui.set_raw_header("".into());
        ui.set_raw_payload("".into());
        ui.set_raw_signature("".into());
        ui.set_iat("".into());
        ui.set_nbf("".into());
        ui.set_exp("".into());
        ui.set_error("".into());
        ui.set_decoded(false);
    });
    let weak = app.as_weak();
    let queue = jobs.clone();
    app.global::<Jwt>().on_edited(move || {
        queue.cancel(JOB);
        let Some(app) = weak.upgrade() else { return };
        let ui = app.global::<Jwt>();
        ui.set_busy(false);
        if ui.get_decoded() {
            ui.set_error("".into());
        }
    });
    let weak = app.as_weak();
    let queue = jobs.clone();
    app.global::<Jwt>().on_token_edited(move || {
        queue.cancel(JOB);
        let Some(app) = weak.upgrade() else { return };
        let ui = app.global::<Jwt>();
        ui.set_busy(false);
        if ui.get_decoded() {
            clear_decoded(&app);
            ui.set_error("".into());
        }
    });
    let weak = app.as_weak();
    app.global::<Jwt>().on_copy(move |text| {
        if let Some(app) = weak.upgrade() {
            app.global::<Tools>().invoke_copy(text);
        }
    });
}

fn claim_text(claim: &Claim) -> String {
    match claim {
        Claim::Missing => String::new(),
        Claim::Time { utc, local } => format!("{utc} · {local}"),
        Claim::Raw(text) => text.clone(),
    }
}

fn apply_claims(app: &AppWindow, claims: &Claims) {
    let ui = app.global::<Jwt>();
    ui.set_iat(claim_text(&claims.iat).into());
    ui.set_nbf(claim_text(&claims.nbf).into());
    ui.set_exp(claim_text(&claims.exp).into());
}

fn clear_decoded(app: &AppWindow) {
    let ui = app.global::<Jwt>();
    ui.set_header("".into());
    ui.set_payload("".into());
    ui.set_raw_header("".into());
    ui.set_raw_payload("".into());
    ui.set_raw_signature("".into());
    ui.set_iat("".into());
    ui.set_nbf("".into());
    ui.set_exp("".into());
    ui.set_decoded(false);
}
