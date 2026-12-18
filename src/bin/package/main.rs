//! Windows x64 本机和正式版共用的构建、解压验收及打包入口

mod archive;
mod pe;
#[path = "../../version.rs"]
mod version;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use std::{env, fs};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const TARGET: &str = "x86_64-pc-windows-msvc";
const BIN_NAME: &str = env!("CARGO_PKG_NAME");
const APP: &str = concat!(env!("CARGO_PKG_NAME"), ".exe");

struct Build {
    channel: &'static str,
    version: String,
    source_ref: String,
    commit: String,
    run_number: String,
}

fn input(key: &str) -> String {
    env::var(key).unwrap_or_default()
}

impl Build {
    fn from_args(args: &[String]) -> Result<Self> {
        let mut source_ref = input("APP_REF");
        let commit = input("APP_COMMIT");
        let run_number = input("APP_RUN_NUMBER");
        let (channel, version) = match args {
            [command] if command == "local" => {
                let mut version = format!("{}-dev", env!("CARGO_PKG_VERSION"));
                for part in [
                    commit.chars().take(9).collect::<String>(),
                    run_number.clone(),
                ] {
                    if !part.is_empty() {
                        version.push('.');
                        version.push_str(&part);
                    }
                }
                ("local", version)
            }
            [command, tag] if command == "release" => {
                let (number, _) = version::parse_release(tag)?;
                if source_ref.is_empty() {
                    source_ref = format!("refs/tags/{tag}");
                } else if source_ref != format!("refs/tags/{tag}") {
                    return Err("APP_REF 与发布标签不匹配".into());
                }
                ("release", number.to_owned())
            }
            _ => {
                return Err(
                    "用法：cargo run --locked --bin package -- local 或 release <tag>".into(),
                );
            }
        };
        Ok(Self {
            channel,
            version,
            source_ref,
            commit,
            run_number,
        })
    }

    fn compile(&self, is_static: bool) -> Result<Program> {
        let root = env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| "target".into());
        let (variant, crt) = if is_static {
            ("static", "target-feature=+crt-static")
        } else {
            ("dynamic", "target-feature=-crt-static")
        };
        let dir = root.join(variant);
        let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        // 避免 ring 的 C 目标文件指定默认 MSVCRT，由两个 EXE 分别选择运行库
        let cflags = format!("CFLAGS_{TARGET}");
        let mut flags = env::var_os(&cflags).unwrap_or_default();
        flags.push(" /Zl");
        let status = Command::new(cargo)
            .args([
                "rustc",
                "--locked",
                "--release",
                "--bin",
                BIN_NAME,
                "--target",
                TARGET,
            ])
            .arg("--target-dir")
            .arg(&dir)
            .args(["--", "-C", crt])
            .env(cflags, flags)
            .env("CARGO_BUILD_BUILD_DIR", root.join("portable"))
            .env_remove("CARGO_ENCODED_RUSTFLAGS")
            .env("RUSTFLAGS", "")
            .env("APP_CHANNEL", self.channel)
            .env(
                "APP_VERSION",
                if self.channel == "release" {
                    self.version.as_str()
                } else {
                    ""
                },
            )
            .env("APP_COMMIT", &self.commit)
            .env("APP_RUN_NUMBER", &self.run_number)
            .status()?;
        if !status.success() {
            return Err(format!(
                "{} 构建失败，Cargo 返回 {status}，请修复上方编译错误后重试",
                dir.display()
            )
            .into());
        }
        let exe = fs::read(dir.join(TARGET).join("release").join(APP))?;
        let imports = pe::inspect(&exe, &self.version, is_static)?;
        let dlls = runtime_files(&imports)?;
        Ok(Program { exe, imports, dlls })
    }
}

struct Program {
    exe: Vec<u8>,
    imports: Vec<String>,
    dlls: Vec<(String, Vec<u8>)>,
}

fn output(command: &mut Command) -> Result<String> {
    let result = command.output()?;
    if !result.status.success() {
        return Err(format!(
            "{:?} 执行失败：{}",
            command.get_program(),
            String::from_utf8_lossy(&result.stderr)
        )
        .into());
    }
    Ok(String::from_utf8(result.stdout)?.trim().to_owned())
}

fn redist_dir() -> Result<PathBuf> {
    let base = env::var_os("ProgramFiles(x86)").ok_or("缺少 ProgramFiles(x86)")?;
    let vswhere = PathBuf::from(base).join("Microsoft Visual Studio/Installer/vswhere.exe");
    let install = output(Command::new(vswhere).args([
        "-latest",
        "-products",
        "*",
        "-requires",
        "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
        "-property",
        "installationPath",
        "-utf8",
    ]))?;
    if install.is_empty() {
        return Err("未安装 Visual Studio x64 C++ 构建工具".into());
    }
    // 仅从 VS 可再分发目录读取桌面 x64 正式库，不使用系统目录中的同名文件
    let root = Path::new(&install).join("VC/Redist/MSVC");
    let mut candidates = Vec::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let Ok(version) = entry
            .file_name()
            .to_string_lossy()
            .split('.')
            .map(str::parse::<u32>)
            .collect::<std::result::Result<Vec<_>, _>>()
        else {
            continue;
        };
        let dir = entry.path().join("x64");
        if !dir.is_dir() {
            continue;
        }
        for child in fs::read_dir(dir)? {
            let child = child?;
            let name = child.file_name();
            let name = name.to_string_lossy();
            if name.starts_with("Microsoft.VC") && name.ends_with(".CRT") && child.path().is_dir() {
                candidates.push((version.clone(), child.path()));
            }
        }
    }
    candidates
        .into_iter()
        .max()
        .map(|(_, dir)| dir)
        .ok_or_else(|| "未找到 Visual Studio x64 可再分发运行库".into())
}

fn runtime_files(imports: &[String]) -> Result<Vec<(String, Vec<u8>)>> {
    let names = imports
        .iter()
        .map(|name| name.to_ascii_lowercase())
        .filter(|name| {
            name.starts_with("vcruntime") || name.starts_with("msvcp") || name.starts_with("concrt")
        })
        .collect::<Vec<_>>();
    if names.is_empty() {
        return Ok(Vec::new());
    }
    let root = redist_dir()?;
    let mut files = Vec::new();
    for name in names {
        let path = root.join(&name);
        let data = fs::read(&path).map_err(|e| format!("读取 {} 失败：{e}", path.display()))?;
        files.push((name, data));
    }
    Ok(files)
}

fn verify_zip(path: &Path, files: &[(&str, &[u8])]) -> Result<(Value, Value)> {
    let dir = tempfile::tempdir_in(path.parent().ok_or("缺少打包目录")?)?;
    // 用 Windows 自带的独立解压器校验中央目录，路径通过环境变量传递
    output(Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command",
            "$ErrorActionPreference = 'Stop'\nAdd-Type -AssemblyName System.IO.Compression.FileSystem\n[IO.Compression.ZipFile]::ExtractToDirectory($env:CTS_ZIP, $env:CTS_CHECK)"])
        .env("CTS_ZIP", path).env("CTS_CHECK", dir.path()))?;
    for &(name, content) in files {
        let target = dir.path().join(name);
        let ok = if name.ends_with('/') {
            target.is_dir()
        } else {
            fs::read(&target)? == content
        };
        if !ok {
            return Err(format!("{} 解压后内容不符", target.display()).into());
        }
    }
    let mut child = Command::new(dir.path().join(APP))
        .arg("--self-check")
        .current_dir(dir.path())
        .spawn()?;
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            if !status.success() {
                return Err(format!("{} 自检失败：{status}", path.display()).into());
            }
            break;
        }
        if start.elapsed() > Duration::from_secs(60) {
            child.kill()?;
            child.wait()?;
            return Err(format!("{} 自检超时", path.display()).into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let image_checks: Value = serde_json::from_slice(&fs::read(
        dir.path().join("data/work/image-capabilities.json"),
    )?)?;
    let formats = [
        "JPEG", "PNG", "WebP", "BMP", "ICO", "GIF", "TIFF", "TGA", "QOI",
    ];
    let verified = image_checks["passed"] == true
        && image_checks["ico_layers"] == true
        && image_checks["formats"].as_array().is_some_and(|entries| {
            entries.len() == formats.len()
                && formats.iter().all(|format| {
                    entries.iter().any(|entry| {
                        entry["format"] == *format
                            && entry["read"] == true
                            && entry["write"] == true
                            && entry["reopen"] == true
                            && entry["alpha_verified"] == true
                            && entry["metadata_verified"] == true
                    })
                })
        });
    if !verified {
        return Err(format!("{} 图片格式读写自检清单不完整", path.display()).into());
    }
    let api_checks: Value = serde_json::from_slice(&fs::read(
        dir.path().join("data/work/api-capabilities.json"),
    )?)?;
    let api_fields = [
        "passed",
        "single_file_workspace",
        "visible_default_headers",
        "literal_auth",
        "http_round_trip",
        "session_only_tabs",
    ];
    if !api_fields.iter().all(|field| api_checks[*field] == true)
        || dir.path().join("data/api").exists()
    {
        return Err(format!(
            "{} API 工作台自检清单不完整或污染实际工作区",
            path.display()
        )
        .into());
    }
    Ok((image_checks, api_checks))
}

fn package(stage: &Path, key: &str, kind: &str, program: &Program) -> Result<Value> {
    let name = format!("{BIN_NAME}-{key}-windows-x64-{kind}.zip");
    let path = stage.join(&name);
    let mut files = vec![(APP, program.exe.as_slice()), ("data/locales/", &[])];
    files.extend(
        program
            .dlls
            .iter()
            .map(|(name, bytes)| (name.as_str(), bytes.as_slice())),
    );
    println!("正在打包并验证 {name}");
    archive::write_zip(&path, &files)?;
    let (image_checks, api_checks) = verify_zip(&path, &files)?;
    let bytes = fs::read(&path)?;
    Ok(json!({
        "name": name, "kind": kind, "size": bytes.len(), "sha256": format!("{:x}", Sha256::digest(&bytes)),
        "files": files.iter().map(|(name, _)| *name).collect::<Vec<_>>(),
        "imports": program.imports,
        "crt": if kind.starts_with("static-") { "static" } else { "dynamic" },
        "checks": { "pe_x64_gui": true, "version": true, "crt": true, "extraction": true, "self_check": true, "image_round_trip": true, "strings_unicode": true, "gzip_round_trip": true, "lorem_counts": true, "ssh_key_round_trip": true,
            "api_single_file_workspace": api_checks["single_file_workspace"],
            "api_visible_default_headers": api_checks["visible_default_headers"],
            "api_literal_auth": api_checks["literal_auth"],
            "api_http_round_trip": api_checks["http_round_trip"],
            "api_session_only_tabs": api_checks["session_only_tabs"] },
        "image_capabilities": image_checks,
        "api_capabilities": api_checks,
    }))
}

fn main() -> Result<()> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    let build = Build::from_args(&args)?;
    env::set_current_dir(env!("CARGO_MANIFEST_DIR"))?;
    let key = if build.channel == "local" {
        "local"
    } else {
        &build.version
    };
    let dist = env::current_dir()?.join("dist");
    fs::create_dir_all(&dist)?;
    let stage = tempfile::tempdir_in(&dist)?;
    let static_program = build.compile(true)?;
    let dynamic_program = build.compile(false)?;
    let packages = [
        package(stage.path(), key, "static-portable", &static_program)?,
        package(stage.path(), key, "dynamic-portable", &dynamic_program)?,
    ];
    let mut sums = String::new();
    let mut names = Vec::new();
    for entry in &packages {
        let name = entry["name"].as_str().ok_or("缺少包名")?;
        let sha = entry["sha256"].as_str().ok_or("缺少校验和")?;
        sums.push_str(&format!("{sha}  {name}\n"));
        names.push(name);
    }
    let toolchain = output(Command::new("rustc").arg("--version"))?;
    let manifest = json!({
        "channel": build.channel, "version": build.version, "commit": build.commit,
        "source_ref": build.source_ref, "run_id": input("APP_RUN_ID"),
        "run_attempt": input("APP_RUN_ATTEMPT"), "run_number": build.run_number,
        "toolchain": toolchain, "target": TARGET, "packages": packages,
        "feature_differences": [], "desktop_test": "not_run",
    });
    fs::write(
        stage.path().join("manifest.json"),
        serde_json::to_vec_pretty(&manifest)?,
    )?;
    fs::write(stage.path().join("SHA256SUMS"), sums)?;
    // 整组自检通过后才替换同名产物，保留其他版本和无关文件
    names.extend(["SHA256SUMS", "manifest.json"]);
    for name in names {
        fs::rename(stage.path().join(name), dist.join(name))?;
    }
    // 仅清理当前版本过去生成的单文件包
    let obsolete = dist.join(format!("{BIN_NAME}-{key}-windows-x64-static-single.zip"));
    if let Err(error) = fs::remove_file(obsolete)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        return Err(error.into());
    }
    println!(
        "静态和动态便携包均通过解压启动自检，输出目录 {}",
        dist.display()
    );
    Ok(())
}
