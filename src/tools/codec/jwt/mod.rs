mod parse;

use crate::services::jobs::Jobs;
use crate::tools::tr;
use crate::{AppWindow, Jwt, Tools};
use parse::{Claim, Claims, JwtError};
use slint::ComponentHandle;

pub fn install(app: &AppWindow, _jobs: &Jobs) {
    clear_decoded(app);
    let weak = app.as_weak();
    app.global::<Jwt>().on_decode(move || {
        if let Some(app) = weak.upgrade() {
            decode(&app);
        }
    });
    let weak = app.as_weak();
    app.global::<Jwt>().on_reencode(move || {
        if let Some(app) = weak.upgrade() {
            reencode(&app);
        }
    });
    let weak = app.as_weak();
    app.global::<Jwt>().on_clear(move || {
        if let Some(app) = weak.upgrade() {
            let ui = app.global::<Jwt>();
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
        }
    });
    let weak = app.as_weak();
    app.global::<Jwt>().on_edited(move || {
        if let Some(app) = weak.upgrade() {
            let ui = app.global::<Jwt>();
            if ui.get_decoded() {
                ui.set_error("".into());
            }
        }
    });
    let weak = app.as_weak();
    app.global::<Jwt>().on_token_edited(move || {
        if let Some(app) = weak.upgrade() {
            let ui = app.global::<Jwt>();
            if ui.get_decoded() {
                clear_decoded(&app);
                ui.set_error("".into());
            }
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

fn error_text(app: &AppWindow, error: &JwtError) -> String {
    let text = |key: &str| tr(app, key).to_string();
    match error {
        JwtError::Segments(count) => text("jwt.segments").replace("{count}", &count.to_string()),
        JwtError::EmptyPart(part) => text("jwt.empty_part").replace("{part}", part),
        JwtError::InvalidChar { part, pos } => text("jwt.invalid_char")
            .replace("{part}", part)
            .replace("{pos}", &pos.to_string()),
        JwtError::InvalidPadding { part, pos } => text("jwt.invalid_padding")
            .replace("{part}", part)
            .replace("{pos}", &pos.to_string()),
        JwtError::InvalidLength { part } => text("jwt.invalid_length").replace("{part}", part),
        JwtError::InvalidUtf8 { part } => text("jwt.invalid_utf8").replace("{part}", part),
        JwtError::InvalidJson { part, line, column } => text("jwt.invalid_json")
            .replace("{part}", part)
            .replace("{line}", &line.to_string())
            .replace("{column}", &column.to_string()),
        JwtError::NotObject { part } => text("jwt.not_object").replace("{part}", part),
    }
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

fn decode(app: &AppWindow) {
    let ui = app.global::<Jwt>();
    let token = ui.get_token();
    if token.trim().is_empty() {
        clear_decoded(app);
        ui.set_error(tr(app, "jwt.empty_token"));
        return;
    }
    match parse::decode(&token) {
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
            ui.set_error(error_text(app, &error).into());
        }
    }
}

fn reencode(app: &AppWindow) {
    let ui = app.global::<Jwt>();
    if !ui.get_decoded() {
        return;
    }
    let header = ui.get_header();
    let payload = ui.get_payload();
    let signature = ui.get_raw_signature();
    match parse::reencode(&header, &payload, &signature) {
        Ok(encoded) => {
            ui.set_token(encoded.token.into());
            ui.set_raw_header(encoded.header_segment.into());
            ui.set_raw_payload(encoded.payload_segment.into());
            apply_claims(app, &encoded.claims);
            ui.set_error("".into());
        }
        Err(error) => {
            ui.set_error(error_text(app, &error).into());
        }
    }
}
