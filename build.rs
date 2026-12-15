#[cfg(feature = "desktop")]
#[path = "src/product.rs"]
mod product;
#[cfg(feature = "desktop")]
#[path = "src/version.rs"]
mod version;

#[cfg(feature = "desktop")]
use std::{env, fs, path::PathBuf};

#[cfg(feature = "desktop")]
fn embed_locales() {
    const DIRECTORY: &str = "assets/i18n";
    // 监控目录本身，新增、删除和重命名词典时都需要更新清单
    println!("cargo:rerun-if-changed={DIRECTORY}");
    let mut files = fs::read_dir(DIRECTORY)
        .expect("无法读取内置语言目录")
        .map(|entry| entry.expect("无法枚举内置词典").path())
        .filter(|path| {
            path.is_file()
                && path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("toml"))
        })
        .collect::<Vec<_>>();
    files.sort();
    assert!(!files.is_empty(), "内置语言目录中缺少词典");
    let mut sources = String::from("&[\n");
    for path in files {
        let name = path.file_name().unwrap().to_string_lossy();
        let text = fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("无法读取内置词典 {name}，{error}"));
        sources.push_str(&format!("({name:?}, {text:?}),\n"));
    }
    sources.push(']');
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("缺少构建输出目录"));
    fs::write(out.join("locales.rs"), sources).expect("无法写入内置词典清单");
}

#[cfg(feature = "desktop")]
fn input(key: &str) -> String {
    println!("cargo:rerun-if-env-changed={key}");
    let value = std::env::var(key).unwrap_or_default();
    assert!(
        value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b)),
        "无效的 {key}"
    );
    value
}

#[cfg(not(feature = "desktop"))]
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
}

#[cfg(feature = "desktop")]
fn main() {
    embed_locales();
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        // Slint debug 构建会生成较大的初始化栈帧，Windows 默认 1 MiB 无法容纳
        println!("cargo:rustc-link-arg-bins=/STACK:8388608,1048576");
    }
    let tag = input("APP_VERSION");
    let channel = input("APP_CHANNEL");
    let sha = input("APP_COMMIT");
    let run = input("APP_RUN_NUMBER");
    let id = [sha.chars().take(9).collect::<String>(), run]
        .into_iter()
        .filter(|v| !v.is_empty())
        .collect::<Vec<_>>()
        .join(".");
    let (display, digits) = if tag.is_empty() {
        assert_ne!(channel, "release", "正式构建缺少 APP_VERSION");
        let mut digits = [0; 4];
        for (n, part) in digits.iter_mut().zip([
            env!("CARGO_PKG_VERSION_MAJOR"),
            env!("CARGO_PKG_VERSION_MINOR"),
            env!("CARGO_PKG_VERSION_PATCH"),
        ]) {
            *n = part.parse().expect("Cargo 基础版本超出范围");
        }
        let suffix = if id.is_empty() {
            String::new()
        } else {
            format!(".{id}")
        };
        (format!("{}-dev{suffix}", env!("CARGO_PKG_VERSION")), digits)
    } else {
        let (release, d) = version::parse_release(&tag).expect("发布版本错误");
        (release.to_owned(), d)
    };
    println!("cargo:rustc-env=CTS_VERSION={display}");
    println!("cargo:rustc-env=CTS_BUILD={id}");
    println!(
        "cargo:rustc-env=CTS_CHANNEL={}",
        if !tag.is_empty() {
            "release"
        } else if channel == "dev" {
            "dev"
        } else {
            "local"
        }
    );
    println!("cargo:rerun-if-changed=src/product.rs");
    println!("cargo:rerun-if-changed=src/version.rs");
    println!("cargo:rerun-if-changed=assets");
    println!("cargo:rerun-if-changed=src/ui");
    println!("cargo:rerun-if-changed=src/pages");
    println!("cargo:rerun-if-changed=src/tools");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let number = digits
            .into_iter()
            .fold(0u64, |acc, n| (acc << 16) | n as u64);
        winres::WindowsResource::new()
            .set_icon("assets/icons/app.ico")
            .set("CompanyName", "Yannick Young")
            .set("FileDescription", product::NAME)
            .set("ProductName", product::NAME)
            .set("InternalName", env!("CARGO_PKG_NAME"))
            .set("OriginalFilename", concat!(env!("CARGO_PKG_NAME"), ".exe"))
            .set("LegalCopyright", "Copyright (C) 2026 Yannick Young")
            .set("Comments", "A personal desktop toolkit")
            .set("FileVersion", &display)
            .set("ProductVersion", &display)
            .set_version_info(winres::VersionInfo::FILEVERSION, number)
            .set_version_info(winres::VersionInfo::PRODUCTVERSION, number)
            .compile()
            .expect("无法编译 Windows 资源");
    }
    let cfg = slint_build::CompilerConfiguration::new()
        .embed_resources(slint_build::EmbedResourcesKind::EmbedFiles);
    slint_build::compile_with_config("src/ui/app.slint", cfg).expect("界面编译失败");
}
