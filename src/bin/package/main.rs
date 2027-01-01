//! Windows x64 和 ARM64 本机与正式版共用的构建、解压验收及打包入口

mod archive;
mod pe;
#[path = "../../version.rs"]
mod version;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use std::{env, fs};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const BIN_NAME: &str = env!("CARGO_PKG_NAME");
const APP: &str = concat!(env!("CARGO_PKG_NAME"), ".exe");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Arch {
    X64,
    Arm64,
}

impl Arch {
    const ALL: [Self; 2] = [Self::X64, Self::Arm64];

    fn parse(value: &str) -> Option<Self> {
        match value {
            "x64" => Some(Self::X64),
            "arm64" => Some(Self::Arm64),
            _ => None,
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::X64 => "x64",
            Self::Arm64 => "arm64",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::X64 => "x64",
            Self::Arm64 => "ARM64",
        }
    }

    fn target(self) -> &'static str {
        match self {
            Self::X64 => "x86_64-pc-windows-msvc",
            Self::Arm64 => "aarch64-pc-windows-msvc",
        }
    }

    fn machine(self) -> u16 {
        match self {
            Self::X64 => pe::MACHINE_X64,
            Self::Arm64 => pe::MACHINE_ARM64,
        }
    }

    fn omit_default_lib(self) -> &'static str {
        // ARM64 下 ring 改用 clang，MSVC 的 /Zl 在 clang 中对应 -fms-omit-default-lib
        match self {
            Self::X64 => "/Zl",
            Self::Arm64 => "-fms-omit-default-lib",
        }
    }

    fn package_key(self) -> &'static str {
        match self {
            Self::X64 => "windows-x64",
            Self::Arm64 => "windows-arm64",
        }
    }

    fn redist_platform(self) -> &'static str {
        match self {
            Self::X64 => "x64",
            Self::Arm64 => "arm64",
        }
    }

    fn vswhere_component(self) -> &'static str {
        match self {
            Self::X64 => "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
            Self::Arm64 => "Microsoft.VisualStudio.Component.VC.Tools.ARM64",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum CommandKind {
    Local,
    Release(String),
}

#[derive(Debug, PartialEq, Eq)]
struct Selection {
    command: CommandKind,
    archs: Vec<Arch>,
}

fn usage() -> &'static str {
    "用法：cargo run --locked --no-default-features --bin package -- [local | release <tag>] [--arch x64|arm64]"
}

fn parse_selection(args: &[String]) -> Result<Selection> {
    let mut command = Vec::new();
    let mut archs = Vec::new();
    let mut explicit_arch = false;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "--arch" {
            if explicit_arch {
                return Err("--arch 只能指定一次，请分别构建 x64 与 arm64".into());
            }
            let value = iter
                .next()
                .ok_or_else(|| format!("--arch 缺少架构值，{}", usage()))?;
            archs.push(Arch::parse(value).ok_or_else(|| {
                format!(
                    "未知架构值 {value}，--arch 只接受 x64 或 arm64，{}",
                    usage()
                )
            })?);
            explicit_arch = true;
        } else if let Some(value) = arg.strip_prefix("--arch=") {
            if explicit_arch {
                return Err("--arch 只能指定一次，请分别构建 x64 与 arm64".into());
            }
            archs.push(Arch::parse(value).ok_or_else(|| {
                format!(
                    "未知架构值 {value}，--arch 只接受 x64 或 arm64，{}",
                    usage()
                )
            })?);
            explicit_arch = true;
        } else if arg.starts_with("--") {
            return Err(format!("未知参数 {arg}，{}", usage()).into());
        } else {
            command.push(arg.as_str());
        }
    }
    if !explicit_arch {
        archs.extend(Arch::ALL);
    }
    let command = match command.as_slice() {
        [command] if *command == "local" => CommandKind::Local,
        [command, tag] if *command == "release" => CommandKind::Release((*tag).to_owned()),
        _ => return Err(usage().into()),
    };
    Ok(Selection { command, archs })
}

struct Build {
    channel: &'static str,
    version: String,
    source_ref: String,
    commit: String,
    run_number: String,
    archs: Vec<Arch>,
}

fn input(key: &str) -> String {
    env::var(key).unwrap_or_default()
}

fn rustc_program() -> OsString {
    env::var_os("RUSTC").unwrap_or_else(|| "rustc".into())
}

fn target_root() -> PathBuf {
    env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| "target".into())
}

fn native_arm64_host() -> bool {
    env::consts::ARCH == "aarch64"
        || ["PROCESSOR_ARCHITECTURE", "PROCESSOR_ARCHITEW6432"]
            .iter()
            .any(|key| env::var(key).is_ok_and(|value| value.eq_ignore_ascii_case("ARM64")))
}

impl Build {
    fn from_args(args: &[String]) -> Result<Self> {
        let selection = parse_selection(args)?;
        let mut source_ref = input("APP_REF");
        let commit = input("APP_COMMIT");
        let run_number = input("APP_RUN_NUMBER");
        let (channel, version) = match selection.command {
            CommandKind::Local => {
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
            CommandKind::Release(tag) => {
                let (number, _) = version::parse_release(&tag)?;
                if source_ref.is_empty() {
                    source_ref = format!("refs/tags/{tag}");
                } else if source_ref != format!("refs/tags/{tag}") {
                    return Err("APP_REF 与发布标签不匹配".into());
                }
                ("release", number.to_owned())
            }
        };
        Ok(Self {
            channel,
            version,
            source_ref,
            commit,
            run_number,
            archs: selection.archs,
        })
    }

    fn check_environment(&self, arch: Arch) -> Result<()> {
        if arch == Arch::Arm64 && !native_arm64_host() {
            return Err(format!(
                "ARM64 便携包需要在原生 Windows ARM64 环境构建并运行自检，当前主机架构为 {}，请改用 ARM64 设备或运行器，或显式传入 --arch x64 构建本机架构",
                env::consts::ARCH
            )
            .into());
        }
        let libdir = output(Command::new(rustc_program()).args([
            "--print",
            "target-libdir",
            "--target",
            arch.target(),
        ]))?;
        if !Path::new(&libdir).is_dir() {
            return Err(format!(
                "未安装 {} 的 Rust 标准库，请先执行 rustup target add {}",
                arch.label(),
                arch.target()
            )
            .into());
        }
        visual_studio_install(arch)?;
        Ok(())
    }

    fn compile(&self, arch: Arch, is_static: bool) -> Result<Program> {
        let arch_root = target_root().join(arch.key());
        let (variant, crt) = if is_static {
            ("static", "target-feature=+crt-static")
        } else {
            ("dynamic", "target-feature=-crt-static")
        };
        let dir = arch_root.join(variant);
        let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        // 避免 ring 的 C 目标文件指定默认 MSVCRT，由两个 EXE 分别选择运行库
        let cflags = format!("CFLAGS_{}", arch.target());
        let mut flags = env::var_os(&cflags).unwrap_or_default();
        flags.push(" ");
        flags.push(arch.omit_default_lib());
        let status = Command::new(cargo)
            .args([
                "rustc",
                "--locked",
                "--release",
                "--bin",
                BIN_NAME,
                "--target",
                arch.target(),
            ])
            .arg("--target-dir")
            .arg(&dir)
            .args(["--", "-C", crt])
            .env(cflags, flags)
            .env("CARGO_BUILD_BUILD_DIR", arch_root.join("portable"))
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
        let exe = fs::read(dir.join(arch.target()).join("release").join(APP))?;
        let imports = pe::inspect(&exe, &self.version, is_static, arch.machine())?;
        let dlls = runtime_files(arch, &imports)?;
        Ok(Program { exe, imports, dlls })
    }

    fn package_arch(&self, arch: Arch) -> Result<()> {
        let work = target_root().join(arch.key()).join("work");
        fs::create_dir_all(&work)?;
        let stage = tempfile::tempdir_in(&work)?;
        let static_program = self.compile(arch, true)?;
        let dynamic_program = self.compile(arch, false)?;
        let key = if self.channel == "local" {
            "local"
        } else {
            self.version.as_str()
        };
        let packages = [
            package(arch, stage.path(), key, "static-portable", &static_program)?,
            package(
                arch,
                stage.path(),
                key,
                "dynamic-portable",
                &dynamic_program,
            )?,
        ];
        let mut sums = String::new();
        let mut names = Vec::new();
        for entry in &packages {
            let name = entry["name"].as_str().ok_or("缺少包名")?;
            let sha = entry["sha256"].as_str().ok_or("缺少校验和")?;
            sums.push_str(&format!("{sha}  {name}\n"));
            names.push(name);
        }
        let toolchain = output(Command::new(rustc_program()).arg("--version"))?;
        let manifest = json!({
            "channel": self.channel, "version": self.version, "commit": self.commit,
            "source_ref": self.source_ref, "run_id": input("APP_RUN_ID"),
            "run_attempt": input("APP_RUN_ATTEMPT"), "run_number": self.run_number,
            "arch": arch.key(), "target": arch.target(), "toolchain": toolchain,
            "packages": packages, "feature_differences": [], "desktop_test": "not_run",
        });
        fs::write(
            stage.path().join("manifest.json"),
            serde_json::to_vec_pretty(&manifest)?,
        )?;
        fs::write(stage.path().join("SHA256SUMS"), sums)?;
        // 整组自检通过后才替换同名产物，保留其他版本和无关文件
        names.extend(["SHA256SUMS", "manifest.json"]);
        let dist = env::current_dir()?.join("dist");
        let output_dir = dist.join(arch.key());
        fs::create_dir_all(&output_dir)?;
        install_artifacts(stage.path(), &output_dir, &names)?;
        // 仅清理早期 x64 单文件包在当前版本 dist 根目录中的遗留文件
        if arch == Arch::X64 {
            let obsolete = dist.join(format!("{BIN_NAME}-{key}-windows-x64-static-single.zip"));
            if let Err(error) = fs::remove_file(obsolete)
                && error.kind() != std::io::ErrorKind::NotFound
            {
                return Err(error.into());
            }
        }
        println!(
            "{} 静态和动态便携包均通过解压启动自检，输出目录 {}",
            arch.label(),
            output_dir.display()
        );
        Ok(())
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

fn visual_studio_install(arch: Arch) -> Result<String> {
    let base = env::var_os("ProgramFiles(x86)").ok_or_else(|| {
        format!(
            "缺少 ProgramFiles(x86)，无法定位 Visual Studio {} C++ 构建工具",
            arch.label()
        )
    })?;
    let vswhere = PathBuf::from(base).join("Microsoft Visual Studio/Installer/vswhere.exe");
    let install = output(Command::new(vswhere).args([
        "-latest",
        "-products",
        "*",
        "-requires",
        arch.vswhere_component(),
        "-property",
        "installationPath",
        "-utf8",
    ]))?;
    if install.is_empty() {
        return Err(format!(
            "未安装 Visual Studio {} C++ 构建工具，请安装对应的 Visual Studio C++ 组件",
            arch.label()
        )
        .into());
    }
    Ok(install)
}

fn redist_dir(arch: Arch) -> Result<PathBuf> {
    let install = visual_studio_install(arch)?;
    // 仅从 VS 可再分发目录读取桌面对应架构正式库，不使用系统目录中的同名文件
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
        let dir = entry.path().join(arch.redist_platform());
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
    let dir = candidates
        .into_iter()
        .max()
        .map(|(_, dir)| dir)
        .ok_or_else(|| format!("未找到 Visual Studio {} 可再分发运行库", arch.label()))?;
    Ok(dir)
}

fn runtime_files(arch: Arch, imports: &[String]) -> Result<Vec<(String, Vec<u8>)>> {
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
    let root = redist_dir(arch)?;
    let mut files = Vec::new();
    for name in names {
        let path = root.join(&name);
        let data = fs::read(&path).map_err(|e| format!("读取 {} 失败：{e}", path.display()))?;
        files.push((name, data));
    }
    Ok(files)
}

fn install_artifacts(stage: &Path, output_dir: &Path, names: &[&str]) -> Result<()> {
    let mut staged = Vec::new();
    let result = (|| -> Result<()> {
        for name in names {
            let temp = output_dir.join(format!(".{name}.{}.tmp", std::process::id()));
            fs::copy(stage.join(name), &temp)?;
            staged.push((temp, output_dir.join(name)));
        }
        for (temp, target) in &staged {
            fs::rename(temp, target)?;
        }
        Ok(())
    })();
    if result.is_err() {
        for (temp, _) in staged {
            let _ = fs::remove_file(temp);
        }
    }
    result
}

fn verify_zip(path: &Path, files: &[(&str, &[u8])], arch: Arch) -> Result<(Value, Value)> {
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
        .spawn()
        .map_err(|error| {
            format!(
                "{} 无法启动 {} 解压自检，需要在原生 Windows {} 环境运行：{error}",
                path.display(),
                arch.label(),
                arch.label()
            )
        })?;
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            if !status.success() {
                return Err(
                    format!("{} {} 自检失败：{status}", path.display(), arch.label()).into(),
                );
            }
            break;
        }
        if start.elapsed() > Duration::from_secs(60) {
            child.kill()?;
            child.wait()?;
            return Err(format!("{} {} 自检超时", path.display(), arch.label()).into());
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

fn package(arch: Arch, stage: &Path, key: &str, kind: &str, program: &Program) -> Result<Value> {
    let name = format!("{BIN_NAME}-{key}-{}-{kind}.zip", arch.package_key());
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
    let (image_checks, api_checks) = verify_zip(&path, &files, arch)?;
    let bytes = fs::read(&path)?;
    Ok(json!({
        "name": name, "kind": kind, "arch": arch.key(), "target": arch.target(),
        "size": bytes.len(), "sha256": format!("{:x}", Sha256::digest(&bytes)),
        "files": files.iter().map(|(name, _)| *name).collect::<Vec<_>>(),
        "imports": program.imports,
        "crt": if kind.starts_with("static-") { "static" } else { "dynamic" },
        "checks": { "pe_machine_gui": true, "version": true, "crt": true, "extraction": true, "self_check": true, "image_round_trip": true, "strings_unicode": true, "gzip_round_trip": true, "lorem_counts": true, "ssh_key_round_trip": true,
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
    for arch in &build.archs {
        build.check_environment(*arch)?;
    }
    for arch in &build.archs {
        build.package_arch(*arch)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn parses_command_and_arch_selection() {
        assert_eq!(
            parse_selection(&args(&["local"])).unwrap(),
            Selection {
                command: CommandKind::Local,
                archs: vec![Arch::X64, Arch::Arm64],
            }
        );
        assert_eq!(
            parse_selection(&args(&["local", "--arch", "x64"])).unwrap(),
            Selection {
                command: CommandKind::Local,
                archs: vec![Arch::X64],
            }
        );
        assert_eq!(
            parse_selection(&args(&["--arch", "arm64", "release", "2026.12.14.1"])).unwrap(),
            Selection {
                command: CommandKind::Release("2026.12.14.1".into()),
                archs: vec![Arch::Arm64],
            }
        );
        assert_eq!(
            parse_selection(&args(&["release", "2026.12.14.1", "--arch=x64"])).unwrap(),
            Selection {
                command: CommandKind::Release("2026.12.14.1".into()),
                archs: vec![Arch::X64],
            }
        );
    }

    #[test]
    fn rejects_invalid_or_duplicate_arch_arguments() {
        for bad in [
            vec![],
            vec!["local", "--arch"],
            vec!["local", "--arch", "x86"],
            vec!["local", "--arch=x86"],
            vec!["local", "--arch", "x64", "--arch", "arm64"],
            vec!["local", "--arch=x64", "--arch=x64"],
            vec!["local", "--unknown"],
            vec!["release"],
            vec!["release", "2026.12.14.1", "extra"],
        ] {
            assert!(parse_selection(&args(&bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn maps_arch_to_target_machine_and_package_name() {
        assert_eq!(Arch::X64.target(), "x86_64-pc-windows-msvc");
        assert_eq!(Arch::Arm64.target(), "aarch64-pc-windows-msvc");
        assert_eq!(Arch::X64.machine(), 0x8664);
        assert_eq!(Arch::Arm64.machine(), 0xAA64);
        assert_eq!(Arch::X64.package_key(), "windows-x64");
        assert_eq!(Arch::Arm64.package_key(), "windows-arm64");
        assert_eq!(Arch::X64.omit_default_lib(), "/Zl");
        assert_eq!(Arch::Arm64.omit_default_lib(), "-fms-omit-default-lib");
    }
}
