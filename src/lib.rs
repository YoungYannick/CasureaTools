#![cfg(feature = "desktop")]

#[path = "pages/about/mod.rs"]
mod about;
mod app;
#[path = "pages/home/model.rs"]
mod home;
mod platform;
mod product;
mod services;
mod tools;

slint::include_modules!();

#[cfg(test)]
mod preview;

pub fn run() {
    if let Err(error) = app::run() {
        services::log::log_application_failure();
        if std::env::args().any(|arg| arg == "--self-check") {
            std::process::exit(1);
        }
        let _ = rfd::MessageDialog::new()
            .set_title(product::NAME)
            .set_description(
                services::locale::default_text("startup.failed")
                    .replace("{error}", &error.to_string()),
            )
            .set_buttons(rfd::MessageButtons::Ok)
            .show();
    }
}
