pub(crate) mod api;
mod asn_cidr;
#[cfg(test)]
mod checks;
pub(crate) mod connections;
pub(crate) mod file_share;
mod open_port;
mod proxy_check;
mod results;
mod subnet;
#[cfg(test)]
pub(crate) use checks::verify_logging_lifecycle;

use super::Jobs;
use crate::AppWindow;
use crate::services::{config::FileShareSettings, locale::LanguageCatalog, path_service::Paths};

#[cfg(test)]
pub(crate) fn install_results(app: &AppWindow, jobs: &Jobs) {
    results::install(app, jobs);
}

pub(super) fn install(
    app: &AppWindow,
    jobs: &Jobs,
    settings: &FileShareSettings,
    paths: &Paths,
    language: LanguageCatalog,
) -> file_share::Session {
    // 沿用 Windows MSVC 构建环境，不增加 CMake 和 NASM 依赖
    #[expect(
        deprecated,
        reason = "ring 仍提供常规 TLS 证书验证，暂不支持后量子算法"
    )]
    let _ = rustls::crypto::ring::default_provider().install_default();
    proxy_check::install(app, jobs);
    results::install(app, jobs);
    asn_cidr::install(app, jobs);
    open_port::install(app, jobs);
    connections::install(app, jobs);
    subnet::install(app, jobs);
    file_share::install(app, jobs, settings, paths, language)
}
