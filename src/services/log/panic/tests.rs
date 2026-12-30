use super::*;
use crate::services::log::{HISTORY_FILES, MAX_LOG_BYTES, MAX_LOG_BYTES_USIZE, history_path};
use crate::services::path_service::{Paths, fixture};
use std::fs;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const CHILD_ROOT: &str = "CTS_PANIC_LOG_TEST_ROOT";
const CHILD_MODE: &str = "CTS_PANIC_LOG_TEST_MODE";
const CHILD_LOCALE: &str = "CTS_PANIC_LOG_TEST_LOCALE";
const PRIVATE_TEXT: &str = "崩溃回归中的私密输入不得写入日志";

fn log_path(paths: &Paths) -> std::path::PathBuf {
    paths.logs.join("CasureaTools.log")
}

fn crash_path(paths: &Paths) -> std::path::PathBuf {
    paths.logs.join("CasureaTools.crash.log")
}

fn child(paths: &Paths, mode: &str) -> bool {
    child_with_locale(paths, mode, "zh-CN")
}

fn child_with_locale(paths: &Paths, mode: &str, locale: &str) -> bool {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "services::log::panic::tests::panic_hook_child",
            "--nocapture",
        ])
        .env(CHILD_ROOT, &paths.root)
        .env(CHILD_MODE, mode)
        .env(CHILD_LOCALE, locale)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return status.success();
        }
        if started.elapsed() > Duration::from_secs(10) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("panic 日志子进程没有及时退出，模式：{mode}");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn assert_diagnostic(text: &str) {
    let diagnostic = text
        .lines()
        .find(|line| line.contains("[Error] application.panicked"))
        .unwrap();
    let field = |name: &str| {
        let marker = format!(" {name}=");
        let (_, value) = diagnostic.split_once(&marker).unwrap();
        serde_json::Deserializer::from_str(value)
            .into_iter::<String>()
            .next()
            .unwrap()
            .unwrap()
    };
    assert!(!field("description").is_empty());
    let file = field("file").replace('\\', "/");
    assert!(file.ends_with("src/services/log/panic/tests.rs"));
    assert!(field("line").parse::<u32>().unwrap() > 0);
    assert!(field("column").parse::<u32>().unwrap() > 0);
    assert!(!field("thread").is_empty());
    assert!(field("thread_id").starts_with("ThreadId("));
    assert_eq!(field("version"), env!("CARGO_PKG_VERSION"));
    assert!(!text.contains(PRIVATE_TEXT));
}

#[test]
fn panic_hook_child() {
    let Some(root) = std::env::var_os(CHILD_ROOT) else {
        return;
    };
    let paths = Paths::prepare(std::path::Path::new(&root)).unwrap();
    let mode = std::env::var(CHILD_MODE).unwrap();
    let logger = Logger::new(paths.clone(), LogLevel::Error);
    install_panic_hook(&logger);
    // 重复安装不能重复串联 hook，也不能写出重复事件
    install_panic_hook(&logger);
    let requested = std::env::var(CHILD_LOCALE).unwrap();
    let (locale, warnings) = Locale::load(&paths, &requested);
    assert!(warnings.is_empty(), "{warnings:?}");
    logger.clone().set_locale(&locale);
    match mode.as_str() {
        "task" => {
            std::thread::Builder::new()
                .name("任务崩溃回归".into())
                .stack_size(16 * 1024 * 1024)
                .spawn(move || task_panic(&paths, &logger))
                .unwrap()
                .join()
                .unwrap();
        }
        "locked" | "rotate" | "invalid" => {
            let _writer = logger.0.writer.lock().unwrap();
            panic!("{PRIVATE_TEXT}");
        }
        "string" => std::panic::panic_any(PRIVATE_TEXT.to_owned()),
        "other" => std::panic::panic_any(42_u8),
        _ => std::panic::panic_any(PRIVATE_TEXT),
    }
}

fn task_panic(paths: &Paths, logger: &Logger) {
    use crate::services::jobs::Jobs;
    use crate::tools::Issue;

    i_slint_backend_testing::init_no_event_loop();
    let app = crate::AppWindow::new().unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let jobs = Jobs::new(&app, runtime.handle().clone()).with_logger(logger.clone());
    jobs.run(
        "panic.regression",
        |_| std::panic::panic_any(PRIVATE_TEXT.to_owned()),
        |_, _: Result<(), Issue>| {},
    );
    runtime.block_on(async {
        let started = Instant::now();
        loop {
            let text = fs::read_to_string(log_path(paths)).unwrap_or_default();
            if text.contains("task.panicked") {
                break;
            }
            assert!(
                started.elapsed() < Duration::from_secs(3),
                "任务错误没有落盘"
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    });
    jobs.shutdown();
}

#[test]
fn global_hook_records_location_and_hides_every_payload_kind() {
    for (mode, payload_type, payload_class) in [
        ("text", "&str", "文本正文已隐藏"),
        ("string", "String", "文本正文已隐藏"),
        ("other", "other", "非文本载荷已隐藏"),
    ] {
        let (_dir, paths) = fixture();
        assert!(!child(&paths, mode));
        let text = fs::read_to_string(log_path(&paths)).unwrap();
        assert_diagnostic(&text);
        assert_eq!(text.lines().count(), 1);
        assert!(text.contains(&format!("payload_type=\"{payload_type}\"")));
        assert!(text.contains(&format!("payload_class=\"{payload_class}\"")));
        assert!(!crash_path(&paths).exists());
    }
}

#[test]
fn controlled_task_panic_correlates_with_the_existing_failure_event() {
    let (_dir, paths) = fixture();
    assert!(child(&paths, "task"));
    let text = fs::read_to_string(log_path(&paths)).unwrap();
    assert_diagnostic(&text);
    assert_eq!(text.matches("application.panicked").count(), 1);
    assert_eq!(text.matches("task=\"panic.regression\"").count(), 2);
    assert!(text.contains("[Error] task.panicked task=\"panic.regression\""));
}

#[test]
fn diagnostic_snapshots_follow_runtime_language_changes_in_existing_clones() {
    let (_dir, paths) = fixture();
    let logger = Logger::new(paths.clone(), LogLevel::Error);
    let worker = logger.clone();
    for requested in ["zh-CN", "zh-TW", "en-US", "zh-CN"] {
        let (locale, warnings) = Locale::load(&paths, requested);
        assert!(warnings.is_empty(), "{warnings:?}");
        logger.set_locale(&locale);
        let expected = DiagnosticText::translated(|key| locale.tr(key));
        let worker = worker.clone();
        let actual = std::thread::spawn(move || worker.diagnostic_text())
            .join()
            .unwrap();
        assert_eq!(actual, expected);
    }
    fs::write(
        paths.locales.join("diagnostic-test.toml"),
        "[meta]\nlocale = 'qaa'\nname = 'Diagnostic test'\nschema_version = 1\n[log]\napplication_panicked = 'Custom runtime diagnosis'\n",
    )
    .unwrap();
    let (locale, warnings) = Locale::load(&paths, "qaa");
    assert!(warnings.is_empty(), "{warnings:?}");
    logger.set_locale(&locale);
    assert_eq!(
        worker.diagnostic_text().application_panicked,
        "Custom runtime diagnosis"
    );
}

#[test]
fn panic_hook_writes_the_selected_language_from_the_shared_snapshot() {
    for requested in ["zh-CN", "zh-TW", "en-US"] {
        let (_dir, paths) = fixture();
        let (locale, warnings) = Locale::load(&paths, requested);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(!child_with_locale(&paths, "text", requested));
        let text = fs::read_to_string(log_path(&paths)).unwrap();
        assert_diagnostic(&text);
        for (field, key) in [
            ("description", "log.application_panicked"),
            ("payload_class", "log.payload_text_hidden"),
        ] {
            let expected = serde_json::to_string(&locale.tr(key)).unwrap();
            assert!(text.contains(&format!("{field}={expected}")));
        }
    }
}

#[test]
fn hook_falls_back_when_the_primary_writer_is_locked_or_invalid() {
    for mode in ["locked", "primary_error"] {
        let (_dir, paths) = fixture();
        if mode == "primary_error" {
            fs::create_dir(log_path(&paths)).unwrap();
        }
        assert!(!child(&paths, mode));
        let text = fs::read_to_string(crash_path(&paths)).unwrap();
        assert_diagnostic(&text);
        assert_eq!(text.lines().count(), 1);
        assert!(text.contains(if mode == "locked" {
            "fallback_reason=\"主日志写锁被占用\""
        } else {
            "fallback_reason=\"主日志写入失败\""
        }));
    }
}

#[test]
fn crash_fallback_reuses_the_bounded_rotation_and_path_validation() {
    let (_dir, paths) = fixture();
    let path = crash_path(&paths);
    for index in 0..=HISTORY_FILES {
        let target = if index == 0 {
            path.clone()
        } else {
            history_path(&path, index)
        };
        let marker = format!("generation={index}\n");
        fs::write(
            target,
            format!("{marker}{}", "x".repeat(MAX_LOG_BYTES_USIZE - marker.len())),
        )
        .unwrap();
    }
    assert!(!child(&paths, "rotate"));
    assert_diagnostic(&fs::read_to_string(&path).unwrap());
    let mut total = fs::metadata(&path).unwrap().len();
    for index in 1..=HISTORY_FILES {
        let history = history_path(&path, index);
        let size = fs::metadata(&history).unwrap().len();
        assert!(size <= MAX_LOG_BYTES);
        total += size;
        assert!(
            fs::read_to_string(history)
                .unwrap()
                .starts_with(&format!("generation={}\n", index - 1))
        );
    }
    assert!(total <= MAX_LOG_BYTES * (HISTORY_FILES as u64 + 1));
    assert!(!history_path(&path, HISTORY_FILES + 1).exists());

    let (_dir, paths) = fixture();
    let path = crash_path(&paths);
    fs::create_dir(&path).unwrap();
    assert!(!child(&paths, "invalid"));
    assert!(path.is_dir());
    assert_eq!(fs::read_dir(path).unwrap().count(), 0);
    assert!(!log_path(&paths).exists());
}
