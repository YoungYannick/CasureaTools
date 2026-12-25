use super::helpers::*;
use crate::AppWindow;
use crate::ThemeMode;
use slint::ComponentHandle;
use slint::platform::WindowEvent;

pub(super) fn check(app: &AppWindow) {
    go(app, "about");
    crate::about::preview(app, Some(""));
    frame(app, "about-markdown-empty", 250);
    let empty = app.window().take_snapshot().unwrap();
    crate::about::preview(app, Some("---\n"));
    frame(app, "about-markdown-rule", 250);
    let ruled = app.window().take_snapshot().unwrap();
    let width = ruled.width() as usize;
    let longest = (200..650)
        .map(|y| {
            (280..1240)
                .filter(|&x| {
                    let offset = (y * width + x) * 4;
                    empty.as_bytes()[offset..offset + 4] != ruled.as_bytes()[offset..offset + 4]
                })
                .count()
        })
        .max()
        .unwrap();
    assert!(
        longest > 700,
        "Markdown分割线应在真实关于页绘制，最长变化行只有{longest}像素"
    );

    crate::about::preview(
        app,
        Some(
            "# Markdown 验证\n\n正文含 **粗体**、*斜体*、~~删除线~~、`code` 和 [页内链接](#表格)\n下一行仍属于同一段落  \n这里强制换行\n\n---\n\n3. 有序列表\n   - 嵌套 **项目**\n   - [x] 已完成\n   - [ ] 未完成\n\n> 引用中的 **重点**\n>\n> 第二段引用\n\n```rust\nfn main() {\n    println!(\"空白保留\");\n}\n```\n\n## 表格\n\n| 左 | 中 | 右 |\n| :--- | :---: | ---: |\n| **文本** | `代码` | 123 |\n| 内容 | [链接](#markdown-验证) | 456 |\n\n图片：![本地图片缺失时保留替代文字](missing.png)\n\n带脚注的正文[^note]\n\n[^note]: 脚注内容\n",
        ),
    );
    snapshot(app, "about-markdown-dark");
    // 点击正文链接定位到表格，验证页内锚点与后半篇内容都可见
    click(app, 512., 274.);
    snapshot(app, "about-markdown-anchor");
    app.window().dispatch_event(WindowEvent::PointerScrolled {
        position: slint::LogicalPosition::new(900., 440.),
        delta_x: 0.,
        delta_y: -500.,
    });
    snapshot(app, "about-markdown-bottom");
    app.window().dispatch_event(WindowEvent::PointerScrolled {
        position: slint::LogicalPosition::new(900., 440.),
        delta_x: 0.,
        delta_y: 2000.,
    });
    app.set_theme(ThemeMode::Light);
    snapshot(app, "about-markdown-light");
    app.window().set_size(slint::LogicalSize::new(960., 600.));
    language(app, 1);
    snapshot(app, "about-markdown-en-compact");
    language(app, 0);
    app.window().set_size(slint::LogicalSize::new(1280., 720.));
    app.set_theme(ThemeMode::Dark);
    crate::about::preview(app, None);
}
