use super::helpers::{Snapshot, app, home_ready, light_layout, snapshot};
use crate::ThemeMode;
use image::{Rgba, RgbaImage, imageops};
use slint::ComponentHandle;

// 画布尺寸
const CANVAS_SIZE: (u32, u32) = (1920, 1080);
// 离屏渲染尺寸
const HOME_SIZE: (u32, u32) = (1280, 720);

// cargo test promotion -- --ignored
// target/preview/home-promotion.png
#[test]
#[ignore = "宣传图生成"]
fn generate() {
    let result = std::thread::Builder::new()
        .name("promotion".into())
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            slint::platform::set_platform(Box::new(i_slint_backend_testing::TestingBackend::new(
                i_slint_backend_testing::TestingBackendOptions {
                    mock_time: true,
                    threading: true,
                    renderer_name: Some("software".into()),
                },
            )))
            .unwrap();

            let app = app();
            // 复用现有首页配置，侧栏展开、分类收起
            light_layout(&app);
            home_ready(&app);
            app.window().set_size(slint::LogicalSize::new(
                HOME_SIZE.0 as f32,
                HOME_SIZE.1 as f32,
            ));
            app.window().show().unwrap();
            // 调整顺序即可交换主题层级
            let frames = [
                (ThemeMode::Dark, true, "black"),
                (ThemeMode::Dark, false, "dark"),
                (ThemeMode::Light, false, "light"),
            ]
            .map(|(theme, black, name)| {
                app.set_theme(theme);
                app.set_pure_black(black);
                let frame = snapshot(&app, &format!("home-promotion-{name}"));
                assert_eq!((frame.width(), frame.height()), HOME_SIZE);
                frame
            });
            app.window().hide().unwrap();

            let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/preview");
            std::fs::create_dir_all(&directory).unwrap();
            let path = directory.join("home-promotion.png");
            compose(frames).save(&path).unwrap();
            println!("{}", path.display());
        })
        .unwrap()
        .join();
    if let Err(payload) = result {
        std::panic::resume_unwind(payload);
    }
}

fn compose(frames: [Snapshot; 3]) -> RgbaImage {
    let margin = 72.; // 四周最小留白
    let layer_gap = (0.15, 0.12); // 偏移
    let radius: f32 = 6.; // 圆角
    let (rim_width, rim_opacity) = (1., 0.16); // 亮边宽度、透明度
    let (shadow_offset, shadow_blur, shadow_opacity) = ((0., 10.), 18., 0.16); // 阴影偏移、柔和度、透明度
    let background = [248u8, 248, 248]; // 背景RGB
    let light_center = (0.76, 0.16); // 光源位置比例
    let (light_spread, light_strength) = (0.46, 7.); // 光晕半径、提亮幅度

    let rounded_inset = |x: f32, y: f32, width: f32, height: f32| {
        let r = radius.min(width.min(height) / 2.).max(0.);
        let dx = (x - width / 2.).abs() - width / 2. + r;
        let dy = (y - height / 2.).abs() - height / 2. + r;
        r - dx.max(0.).hypot(dy.max(0.)) - dx.max(dy).min(0.)
    };
    let (width, height) = (CANVAS_SIZE.0 as f32, CANVAS_SIZE.1 as f32);
    let aspect = frames[0].width() as f32 / frames[0].height() as f32;
    let depth = (frames.len() - 1) as f32;
    let span = (1. + depth * layer_gap.0, 1. + depth * layer_gap.1);
    let card_width = ((width - margin * 2.) / span.0).min((height - margin * 2.) * aspect / span.1);
    let card_size = (
        card_width.round() as u32,
        (card_width / aspect).round() as u32,
    );
    let (card_width, card_height) = (card_size.0 as f32, card_size.1 as f32);
    let origin = (
        (width - card_width * span.0) / 2.,
        (height - card_height * span.1) / 2.,
    );
    let mut output = RgbaImage::from_fn(CANVAS_SIZE.0, CANVAS_SIZE.1, |x, y| {
        let dx = x as f32 / width - light_center.0;
        let dy = y as f32 / height - light_center.1;
        let distance_squared = (dx * dx + dy * dy) / (light_spread * light_spread);
        let light = (-4.5 * distance_squared).exp() * light_strength;
        let rgb = background.map(|channel| (f32::from(channel) + light).round() as u8);
        Rgba([rgb[0], rgb[1], rgb[2], 255])
    });

    for (index, frame) in frames.into_iter().enumerate().rev() {
        let left = (origin.0 + index as f32 * layer_gap.0 * card_width).round() as u32;
        let top = (origin.1 + (depth - index as f32) * layer_gap.1 * card_height).round() as u32;
        let source =
            RgbaImage::from_raw(frame.width(), frame.height(), frame.as_bytes().to_vec()).unwrap();
        let mut panel = imageops::resize(
            &source,
            card_size.0,
            card_size.1,
            imageops::FilterType::Lanczos3,
        );
        let mut shadow = RgbaImage::new(output.width(), output.height());
        for (x, y, pixel) in panel.enumerate_pixels_mut() {
            let inset = rounded_inset(x as f32 + 0.5, y as f32 + 0.5, card_width, card_height);
            let coverage = (inset + 0.5).clamp(0., 1.);
            let rim = (rim_width - inset).clamp(0., 1.) * rim_opacity;
            for channel in &mut pixel.0[..3] {
                *channel = (f32::from(*channel) * (1. - rim) + 255. * rim).round() as u8;
            }
            pixel[3] = (f32::from(pixel[3]) * coverage).round() as u8;
            shadow.put_pixel(
                left + x,
                top + y,
                Rgba([
                    0,
                    0,
                    0,
                    (f32::from(pixel[3]) * shadow_opacity).round() as u8,
                ]),
            );
        }
        imageops::overlay(
            &mut output,
            &imageops::blur(&shadow, shadow_blur),
            shadow_offset.0 as i64,
            shadow_offset.1 as i64,
        );
        imageops::overlay(&mut output, &panel, i64::from(left), i64::from(top));
    }
    for (x, y, pixel) in output.enumerate_pixels_mut() {
        let coverage =
            (rounded_inset(x as f32 + 0.5, y as f32 + 0.5, width, height) + 0.5).clamp(0., 1.);
        pixel[3] = (f32::from(pixel[3]) * coverage).round() as u8;
    }
    output
}
