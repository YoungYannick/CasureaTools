use super::edit::{separated_insertion, table_size, toggle_task_edit};
use super::images::{
    LoadedImage, decode_image, load_image, remote_url, safe_components, same_origin,
};
use super::prepare::{ImageOutcome, Prepared};
use super::{Session, local_anchor};
use crate::services::markdown::parser;

fn prepare(rendered: parser::Rendered, session: &Session) -> Prepared {
    super::prepare::prepare(rendered, session, || false)
}

#[test]
fn relative_resources_reject_absolute_traversal_and_encoded_separators() {
    assert!(safe_components("images/a%20b.png").is_some());
    for invalid in [
        "",
        "../secret.png",
        "a/../../secret.png",
        "/absolute.png",
        "C:/absolute.png",
        "..\\secret.png",
        "%2e%2e/secret.png",
        "a%5cb.png",
        "file:///secret.png",
    ] {
        assert!(safe_components(invalid).is_none(), "{invalid}");
    }
}

#[test]
fn remote_redirect_requires_permission_before_contacting_the_second_origin() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[expect(deprecated, reason = "与应用共用 ring 提供程序")]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let listen = || runtime.block_on(TcpListener::bind("127.0.0.1:0")).unwrap();
    let origin = listen();
    let destination = listen();
    let source = format!("http://{}/start", origin.local_addr().unwrap());
    let target = format!("http://{}/image", destination.local_addr().unwrap());
    let redirect = format!(
        "HTTP/1.1 302 Found\r\nLocation: {target}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    );
    let server = runtime.spawn(async move {
        let oversized = "HTTP/1.1 200 OK\r\nContent-Length: 8388609\r\nConnection: close\r\n\r\n";
        for (listener, response) in [
            (&origin, redirect.as_str()),
            (&origin, redirect.as_str()),
            (&destination, oversized),
        ] {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0; 1024];
            let mut used = 0;
            while !request[..used].ends_with(b"\r\n\r\n") {
                let count = stream.read(&mut request[used..]).await.unwrap();
                assert!(count > 0);
                used += count;
            }
            assert_eq!(&request[..4], b"GET ");
            stream.write_all(response.as_bytes()).await.unwrap();
        }
    });
    let mut session = Session::default();
    let load = |session: &Session| load_image(session, &source, Some(runtime.handle()));
    assert!(matches!(load(&session), ImageOutcome::Blocked(url) if url == source));
    session.remote_allowed.insert(source.clone());
    assert!(matches!(load(&session), ImageOutcome::Blocked(url) if url == target));
    session.remote_allowed.insert(target);
    assert!(matches!(
        load(&session),
        ImageOutcome::Failed("markdown.image_size")
    ));
    runtime.block_on(server).unwrap();
}

#[test]
fn cancelled_preview_stops_before_the_next_image_pair() {
    let rendered = parser::parse(
        "![a](a.png)\n\n![b](b.png)\n\n![c](c.png)",
        false,
        false,
        &Default::default(),
    )
    .unwrap();
    let checks = std::cell::Cell::new(0);
    let result = super::prepare::prepare(rendered, &Session::default(), || {
        checks.replace(checks.get() + 1) > 0
    });
    assert_eq!(result.image_failures, ["markdown.image_no_base"; 2]);
}

#[test]
fn remote_requests_require_an_explicit_http_source() {
    assert!(remote_url("https://example.org/a.png"));
    assert!(remote_url("HTTP://example.org/a.png"));
    assert!(!remote_url("file:///a.png"));
    assert!(!remote_url("data:image/png;base64,AA=="));
    assert!(!remote_url("javascript:alert(1)"));
}

#[test]
fn redirect_origin_compares_scheme_host_port_and_credentials() {
    let base = reqwest::Url::parse("https://example.org/a.png").unwrap();
    assert!(same_origin(
        &base,
        &reqwest::Url::parse("https://example.org/other.png").unwrap()
    ));
    assert!(same_origin(
        &base,
        &reqwest::Url::parse("https://example.org:443/other.png").unwrap()
    ));
    assert!(!same_origin(
        &base,
        &reqwest::Url::parse("http://example.org/a.png").unwrap()
    ));
    assert!(!same_origin(
        &base,
        &reqwest::Url::parse("https://cdn.example.org/a.png").unwrap()
    ));
    assert!(!same_origin(
        &base,
        &reqwest::Url::parse("https://example.org:8443/a.png").unwrap()
    ));
    assert!(!same_origin(
        &base,
        &reqwest::Url::parse("https://user:pass@example.org/a.png").unwrap()
    ));
}

#[test]
fn local_anchors_decode_utf8_fragments() {
    assert_eq!(local_anchor("#%E6%A0%87%E9%A2%98").as_deref(), Some("标题"));
    assert_eq!(local_anchor("#章节").as_deref(), Some("章节"));
    assert!(local_anchor("https://example.org/#section").is_none());
}

#[test]
fn invalid_image_payloads_are_reported_without_panicking() {
    assert!(decode_image(b"not an image").is_err());
}

#[test]
fn ansi_blocks_record_every_line_range() {
    let source = "```ansi\n\\x1b[31m红\\x1b[0m\n\\x1b[32m绿\\x1b[0m\n```\n";
    let rendered = parser::parse(source, false, true, &parser::ViewState::default()).unwrap();
    let prepared = prepare(rendered, &Session::default());
    let block = prepared
        .blocks
        .iter()
        .find(|block| block.kind == parser::BlockType::Ansi.id())
        .unwrap();
    assert_eq!(block.line_count, 2);
    let first = block.line_start as usize;
    let starts = &prepared.ansi_line_starts[first..first + 3];
    assert_eq!(starts, [0, 1, 3]);
    assert!(
        prepared.runs
            [block.run_start as usize..block.run_start as usize + block.run_count as usize]
            .iter()
            .any(|run| run.text == "\n")
    );
}

#[test]
fn valid_png_images_decode_to_rgba_pixels() {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&[12, 34, 56, 78]).unwrap();
    }
    let image = decode_image(&bytes).unwrap();
    assert_eq!((image.width, image.height), (1, 1));
    assert_eq!(&*image.data, [12, 34, 56, 78]);
}

#[test]
fn ico_images_decode_to_rgba_pixels() {
    let image = decode_image(include_bytes!("../../../../assets/icons/app.ico")).unwrap();
    assert!(image.width > 0 && image.height > 0);
    assert_eq!(
        image.data.len(),
        image.width as usize * image.height as usize * 4
    );
}

#[test]
fn svg_images_decode_to_static_rgba_pixels() {
    let image = decode_image(
        br##"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="2"><rect width="2" height="2" fill="rgba(255,0,0,0.5)"/></svg>"##,
    )
    .unwrap();
    assert_eq!(image.data.len(), 2 * 2 * 4);
    assert!(image.data[0] > 200);
    assert!(image.data[3].abs_diff(128) <= 2);

    let animated_markup = decode_image(
        br##"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="2"><rect width="2" height="2" fill="red"><animate attributeName="opacity" values="1;0;1" dur="1s" repeatCount="indefinite"/></rect></svg>"##,
    )
    .unwrap();
    assert_eq!(animated_markup.data.len(), 2 * 2 * 4);
}

#[test]
fn task_toggle_edits_only_the_checkbox_marker() {
    let repeated = "- [X] 原样保留 [x]";
    assert_eq!(
        toggle_task_edit(repeated, 2, repeated.len() as i32, true).start,
        2
    );
    assert_eq!(toggle_task_edit(repeated, 2, 4, true).start, -1);
    assert_eq!(
        toggle_task_edit(repeated, 6, repeated.len() as i32, true).start,
        -1
    );
    let unchecked = "- [ ] 未完成\n";
    let edit = toggle_task_edit(unchecked, 2, unchecked.len() as i32 - 1, false);
    assert_eq!(
        (edit.start, edit.end, edit.replacement.as_str()),
        (2, 5, "[x]")
    );
    let checked = "- [X] 已完成\n";
    let edit = toggle_task_edit(checked, 2, checked.len() as i32 - 1, true);
    assert_eq!(
        (edit.start, edit.end, edit.replacement.as_str()),
        (2, 5, "[ ]")
    );
}

#[test]
fn failed_table_images_leave_the_table_and_alt_text_intact() {
    let rendered = parser::parse(
        "| 名称 | 图片 |\n| --- | --- |\n| A | ![替代](missing.png) |\n",
        false,
        false,
        &parser::ViewState::default(),
    )
    .unwrap();
    let prepared = prepare(rendered, &Session::default());
    assert_eq!(prepared.blocks.len(), 1);
    assert_eq!(prepared.blocks[0].kind, parser::BlockType::Table.id());
    assert!(prepared.table_cells[3].image.is_none());
    assert_eq!(prepared.table_cells[3].styled, "替代");
    assert!(prepared.table_cells[3].image_error);
}

#[test]
fn blocked_table_images_keep_their_source_for_authorization() {
    let source = "https://example.org/picture.png";
    let rendered = parser::parse(
        &format!("| 图片 |\n| --- |\n| ![替代]({source}) |\n"),
        false,
        false,
        &parser::ViewState::default(),
    )
    .unwrap();
    let prepared = prepare(rendered, &Session::default());
    let cell = &prepared.table_cells[1];
    assert!(cell.image.is_none());
    assert!(cell.image_blocked);
    assert_eq!(cell.image_source, source);
    assert_eq!(cell.styled, "替代");
}

#[test]
fn image_cache_reuses_decoded_images_without_base_or_runtime() {
    let session = Session::default();
    let source = "https://example.org/cached.png";
    session.cache.lock().unwrap().insert(
        source.to_owned(),
        LoadedImage::raster(vec![1, 2, 3, 4], 1, 1),
    );
    let ImageOutcome::Loaded(loaded) = load_image(&session, source, None) else {
        panic!("缓存命中应直接返回已解码图片");
    };
    assert_eq!((loaded.width, loaded.height), (1, 1));
    assert_eq!(&*loaded.data, [1, 2, 3, 4]);
    assert!(matches!(
        load_image(&session, "https://example.org/other.png", None),
        ImageOutcome::Blocked(_)
    ));
}

#[test]
fn reset_detaches_inflight_images_and_releases_the_finished_session_cache() {
    use crate::services::lock_unpoisoned;
    use std::sync::Arc;

    for base in [None, Some(std::path::PathBuf::from("new-document"))] {
        let mut session = Session::default();
        session
            .remote_allowed
            .insert("https://example.org/old.png".into());
        session.view.collapsed.insert(1, true);
        let inflight_cache = session.cache.clone();
        let observer = Arc::downgrade(&inflight_cache);
        session.reset(base.clone());
        assert_eq!(session.base, base);
        assert!(session.remote_allowed.is_empty());
        assert!(session.view.collapsed.is_empty());
        assert!(!Arc::ptr_eq(&session.cache, &inflight_cache));

        let loaded = LoadedImage::raster(vec![1, 2, 3, 4], 1, 1);
        let pixels = Arc::downgrade(&loaded.data);
        lock_unpoisoned(&inflight_cache).insert("old.png".into(), loaded);
        assert!(lock_unpoisoned(&session.cache).get("old.png").is_none());
        assert!(pixels.upgrade().is_some());
        drop(inflight_cache);
        assert!(observer.upgrade().is_none());
        assert!(pixels.upgrade().is_none());
    }
}

#[test]
fn image_failures_are_reported_once_per_reason_and_session() {
    let mut session = Session::default();
    let rendered = || {
        parser::parse(
            "![missing](missing.png)\n\n| 图片 |\n| --- |\n| ![missing](other.png) |",
            false,
            false,
            &parser::ViewState::default(),
        )
        .unwrap()
    };
    let first = prepare(rendered(), &session);
    assert_eq!(first.image_failures, ["markdown.image_no_base"; 2]);
    assert_eq!(
        session
            .cache
            .lock()
            .unwrap()
            .unreported_failures(&first.image_failures),
        ["markdown.image_no_base"]
    );
    let repeated = prepare(rendered(), &session);
    assert!(
        session
            .cache
            .lock()
            .unwrap()
            .unreported_failures(&repeated.image_failures)
            .is_empty()
    );
    session.reset(None);
    assert_eq!(
        session
            .cache
            .lock()
            .unwrap()
            .unreported_failures(&repeated.image_failures),
        ["markdown.image_no_base"]
    );
}

#[test]
fn table_dimensions_are_strict_and_bounded() {
    assert_eq!(table_size("3", "4"), Ok((3, 4)));
    assert_eq!(table_size(" 1 ", "64"), Ok((1, 64)));
    for invalid in [
        ("0", "2"),
        ("257", "2"),
        ("2", "65"),
        ("2x", "2"),
        ("", "2"),
    ] {
        assert_eq!(
            table_size(invalid.0, invalid.1),
            Err("markdown.table_range")
        );
    }
    assert_eq!(table_size("256", "64"), Ok((256, 64)));
}

#[test]
fn separated_insertion_adds_blank_lines_and_preserves_crlf() {
    let edit = separated_insertion("# A", 3, "# B".to_owned());
    assert_eq!(edit.replacement.as_str(), "\n\n# B");
    assert_eq!((edit.start, edit.end), (3, 3));
    let edit = separated_insertion("# A\r\nbody", 5, "# B".to_owned());
    assert_eq!(edit.replacement.as_str(), "\r\n# B\r\n\r\n");
    assert_eq!((edit.anchor, edit.cursor), (7, 10));
}
