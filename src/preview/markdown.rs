use super::helpers::*;
use crate::AppWindow;
use crate::services::config::Window;
use slint::platform::Key;
use slint::{ComponentHandle, Model};
use std::time::Duration;

pub(super) fn populate_markdown_preview(app: &AppWindow, jobs: &crate::tools::Jobs, english: bool) {
    let source = if english {
        r#"# Markdown editor

Preview **basic syntax**, `inline code`, and [links](https://example.org)

| Item | State |
| --- | --- |
| Editing | Ready |
| Preview | Ready |

- [x] Task complete

> [!NOTE]
> Forum extensions are optional

::: details More
Details keep **Markdown**
:::

:::: tabs
::: tab-item Notes
Current tab content
:::
::: tab-item Source
Second tab content
:::
::::

```rust
let ready = true;
```

```ansi
\x1b[1;32mANSI style\x1b[0m
```
"#
    } else {
        r#"# Markdown 编辑与预览

预览 **基础语法**、`行内代码` 与 [链接](https://example.org)

| 项目 | 状态 |
| --- | --- |
| 编辑 | 就绪 |
| 预览 | 就绪 |

- [x] 任务完成

> [!NOTE]
> 论坛扩展可选启用

::: details 更多
折叠正文保持 **Markdown**
:::

:::: tabs
::: tab-item 说明
当前标签内容
:::
::: tab-item 代码
第二个标签内容
:::
::::

```rust
let ready = true;
```

```ansi
\x1b[1;32mANSI 样式\x1b[0m
```
"#
    };
    let state = app.global::<crate::MarkdownTool>();
    state.set_view(0);
    state.set_forum(true);
    state.set_ansi(true);
    state.set_text(source.into());
    state.invoke_invalidate();
    state.invoke_render();
    settle(jobs);
    assert!(!state.get_parsing());
    let kinds = state
        .get_blocks()
        .iter()
        .map(|block| block.kind)
        .collect::<Vec<_>>();
    assert!(kinds.contains(&2), "预览应包含代码块");
    assert!(kinds.contains(&8), "预览应包含 details");
    assert!(kinds.contains(&9), "预览应包含 tabs");
    assert!(kinds.contains(&12), "预览应包含 ANSI");
}

fn set_markdown_preview(app: &AppWindow, jobs: &crate::tools::Jobs, source: &str, view: i32) {
    let state = app.global::<crate::MarkdownTool>();
    state.set_view(view);
    state.set_forum(true);
    state.set_ansi(true);
    state.set_text(source.into());
    state.invoke_invalidate();
    state.invoke_render();
    settle(jobs);
    assert!(!state.get_parsing());
}

pub(super) fn markdown_preview_editing(app: &AppWindow, jobs: &crate::tools::Jobs) {
    app.window().set_size(slint::LogicalSize::new(
        Window::DEFAULT_WIDTH as f32,
        Window::DEFAULT_HEIGHT as f32,
    ));
    slint::platform::update_timers_and_animations();
    go(app, "markdown");
    let state = app.global::<crate::MarkdownTool>();
    set_markdown_preview(app, jobs, "# 标题\n\n正文\n", 0);
    app.window().request_redraw();
    capture(app, "markdown-toolbar-closed-zh-light");
    click(app, 803., 24.);
    assert_eq!(state.get_view(), 1, "点击仅编辑应切换到纯编辑视图");
    click(app, 891., 24.);
    assert_eq!(state.get_view(), 0, "点击分栏应切换到左右分栏视图");
    click(app, 979., 24.);
    assert_eq!(state.get_view(), 2, "点击仅预览应切换到纯预览视图");
    set_markdown_preview(app, jobs, "# 标题\n\n正文\n", 0);
    let closed = app.window().take_snapshot().unwrap();
    click(app, 260., 68.);
    frame(app, "markdown-toolbar-open-zh-light", 160);
    let opened = app.window().take_snapshot().unwrap();
    let mut changed = 0;
    for y in 90..132 {
        for x in 250..1240 {
            let offset = (y * closed.width() as usize + x) * 4;
            if closed.as_bytes()[offset..offset + 4] != opened.as_bytes()[offset..offset + 4] {
                changed += 1;
            }
        }
    }
    assert!(changed > 1000, "打开格式工具栏后应显示整排插入按钮");
    click(app, 260., 68.);

    set_markdown_preview(app, jobs, "alpha\n", 0);
    click(app, 330., 143.);
    right_click(app, 360., 150.);
    snapshot(app, "markdown-editor-menu-zh-light");
    click(app, 700., 168.);
    settle(jobs);
    assert!(
        state.get_text().contains("# "),
        "分栏编辑区右键菜单应插入标题，当前正文：{}",
        state.get_text()
    );
    right_click(app, 360., 150.);
    click(app, 410., 168.);
    settle(jobs);
    assert_eq!(
        state.get_text().as_str(),
        "alpha\n",
        "分栏编辑区右键撤销应恢复插入前正文"
    );
    right_click(app, 360., 150.);
    click(app, 410., 299.);
    key(app, "Edited");
    assert_eq!(
        state.get_text().as_str(),
        "Edited",
        "分栏编辑区右键全选后输入应替换全部正文"
    );

    for (kind, y, expected) in [
        (13, 326., "> [!NOTE]"),
        (14, 352., "> [!TIP]"),
        (15, 378., "> [!IMPORTANT]"),
        (16, 404., "> [!WARNING]"),
        (17, 430., "> [!CRITICAL]"),
        (18, 456., "::: details"),
        (19, 482., ":::: tabs"),
        (20, 509., "```ansi"),
    ] {
        set_markdown_preview(app, jobs, "alpha\n", 0);
        right_click(app, 360., 150.);
        click(app, 410., y);
        settle(jobs);
        assert!(
            state.get_text().contains(expected),
            "分栏编辑区右键插入项 {kind} 应写入 {expected}，当前正文：{}",
            state.get_text()
        );
    }

    set_markdown_preview(app, jobs, "alpha\n", 0);
    right_click(app, 360., 150.);
    click(app, 700., 454.);
    assert_eq!(
        state.get_text().as_str(),
        "alpha\n",
        "分栏编辑区打开表格弹窗时不应立即改写正文"
    );
    click(app, 772., 326.);
    select_all(app);
    key(app, "2");
    click(app, 927., 368.);
    select_all(app);
    key(app, "4");
    click(app, 937., 453.);
    settle(jobs);
    let inserted = state.get_text();
    assert!(
        inserted.contains("| 列 1 | 列 2 | 列 3 | 列 4 |"),
        "编辑区表格应使用弹窗配置的列数，当前正文：{inserted}"
    );

    set_markdown_preview(app, jobs, "alpha\n", 1);
    click(app, 330., 143.);
    right_click(app, 360., 150.);
    click(app, 700., 194.);
    settle(jobs);
    assert!(
        state.get_text().contains("**"),
        "纯编辑模式右键菜单应插入粗体，当前正文：{}",
        state.get_text()
    );

    set_markdown_preview(app, jobs, "alpha\n", 0);
    click(app, 360., 150.);
    key(app, "Z");
    assert!(
        state.get_text().starts_with("alphaZ"),
        "分栏编辑区应保留左键定位与直接输入，当前正文：{}",
        state.get_text()
    );

    set_markdown_preview(app, jobs, "右侧正文\n", 0);
    click(app, 900., 130.);
    select_all(app);
    key(app, "分栏编辑");
    control_enter(app);
    settle(jobs);
    assert!(
        state.get_text().contains("分栏编辑"),
        "分栏视图右侧预览应允许直接编辑内容块，当前正文：{}",
        state.get_text()
    );

    set_markdown_preview(
        app,
        jobs,
        "> [!NOTE]\n\n> [!TIP]\n\n> [!IMPORTANT]\n\n> [!WARNING]\n\n> [!CRITICAL]\n",
        2,
    );
    app.window().request_redraw();
    capture(app, "markdown-callouts-zh-light");

    let table = "| A | B |\n| --- | --- |\n| x | y |\n";
    set_markdown_preview(app, jobs, table, 2);
    app.window().request_redraw();
    capture(app, "markdown-table-preview-zh-light");
    click(app, 300., 158.);
    capture(app, "markdown-table-editing-zh-light");
    select_all(app);
    for character in "Edited".chars() {
        key(app, character.to_string());
    }
    key(app, Key::Return);
    settle(jobs);
    assert!(
        state.get_text().contains("| Edited | y |"),
        "预览单元格回车提交后应更新源码"
    );

    let link_table = "| [跳转](#目标) | B |\n| --- | --- |\n| x | y |\n\n## 目标\n";
    set_markdown_preview(app, jobs, link_table, 2);
    state.set_target_anchor("".into());
    click(app, 292., 126.);
    assert_eq!(
        state.get_target_anchor().as_str(),
        "目标",
        "表格单元格内的文档链接应保留点击导航"
    );

    let table_actions = [
        (0, "|  | A | B |\n| --- | --- | --- |\n|  | x | y |\n"),
        (1, "| A |  | B |\n| --- | --- | --- |\n| x |  | y |\n"),
        (2, "| B |\n| --- |\n| y |\n"),
        (3, "| A | B |\n| --- | --- |\n|  |  |\n| x | y |\n"),
        (4, "| A | B |\n| --- | --- |\n| x | y |\n|  |  |\n"),
        (5, "| A | B |\n| --- | --- |\n"),
    ];
    for (action, expected) in table_actions {
        set_markdown_preview(app, jobs, table, 2);
        right_click(app, 300., 158.);
        if action == 0 {
            snapshot(app, "markdown-table-menu-zh-light");
        }
        click(app, 400., 154. + action as f32 * 26.);
        settle(jobs);
        assert_eq!(
            state.get_text().as_str(),
            expected,
            "表格右键操作 {action} 应正确改写源码"
        );
    }

    let direct_blocks = [
        ("标题", "# 标题\n"),
        ("段落", "正文\n"),
        ("列表", "- 项目\n"),
        ("引用", "> 引用\n"),
        ("任务", "- [ ] 任务\n"),
        ("代码", "```rust\nlet value = 1;\n```\n"),
        ("分隔线", "---\n"),
        ("ANSI", "```ansi\n\\x1b[31m红色\\x1b[0m\n```\n"),
    ];
    for (name, source) in direct_blocks {
        set_markdown_preview(app, jobs, source, 2);
        click(app, 450., 120.);
        select_all(app);
        key(app, "Edited");
        control_enter(app);
        settle(jobs);
        assert!(
            state.get_text().contains("Edited"),
            "预览中的{name}块应支持左键直接编辑，当前正文：{}",
            state.get_text()
        );
    }

    let menu_blocks = [
        ("带链接标题", "# [标题](https://example.org)\n"),
        ("带链接段落", "正文 [链接](https://example.org)\n"),
        ("带链接列表", "- [项目](https://example.org)\n"),
        ("带链接引用", "> [引用](https://example.org)\n"),
        ("代码", "```rust\nlet value = 1;\n```\n"),
        ("分隔线", "---\n"),
        ("任务", "- [ ] 任务\n"),
        ("ANSI", "```ansi\n\\x1b[31m红色\\x1b[0m\n```\n"),
        ("提示块", "> [!NOTE]\n> 提示正文\n"),
        ("折叠块", "::: details 更多\n折叠正文\n:::\n"),
        (
            "标签页",
            ":::: tabs\n::: tab-item 说明\n标签正文\n:::\n::::\n",
        ),
        ("表格", "| A | B |\n| --- | --- |\n| x | y |\n"),
        ("远程图片", "![远程](https://example.org/image.png)\n"),
        ("缺失图片", "![缺失](missing.png)\n"),
    ];
    for (name, source) in menu_blocks {
        set_markdown_preview(app, jobs, source, 2);
        right_click(app, 600., 120.);
        if name == "带链接标题" {
            snapshot(app, "markdown-block-menu-zh-light");
        }
        click(app, 650., 130.);
        select_all(app);
        key(app, "Edited");
        control_enter(app);
        settle(jobs);
        assert!(
            state.get_text().contains("Edited"),
            "预览中的{name}块应能通过右键菜单进入编辑，当前正文：{}",
            state.get_text()
        );
    }

    set_markdown_preview(app, jobs, "[跳转](#目标)\n\n## 目标\n", 2);
    state.set_target_anchor("".into());
    click(app, 282., 122.);
    assert_eq!(
        state.get_target_anchor().as_str(),
        "目标",
        "预览文本链接应保留左键导航"
    );

    set_markdown_preview(app, jobs, "- [ ] 任务\n", 2);
    snapshot(app, "markdown-task-keyboard-ready");
    // 按下后移出命中区只获得焦点，不触发鼠标点击，再用键盘切换任务
    drag(app, (300., 120.), (340., 200.));
    assert_eq!(state.get_text().as_str(), "- [ ] 任务\n");
    key(app, Key::Space);
    settle(jobs);
    assert!(
        state.get_text().contains("- [x] 任务"),
        "预览任务复选框获得焦点后应能用空格切换"
    );

    set_markdown_preview(app, jobs, "![跳转](missing.png)\n\n## 目标\n", 2);
    let mut image_blocks = state.get_blocks().iter().collect::<Vec<_>>();
    let image = image_blocks.first_mut().unwrap();
    // 用内存图片隔离键盘交互，不访问外部图片或改变图片授权边界
    image.kind = 10;
    image.anchor = "#目标".into();
    image.image_width = 2;
    image.image_height = 2;
    image.image_width_request = 32;
    image.image_height_request = 32;
    image.image = slint::Image::from_rgb8(slint::SharedPixelBuffer::new(2, 2));
    state.set_blocks(slint::ModelRc::new(slint::VecModel::from(image_blocks)));
    snapshot(app, "markdown-image-keyboard-ready");
    state.set_target_anchor("".into());
    drag(app, (280., 120.), (400., 200.));
    key(app, Key::Tab);
    app.window()
        .dispatch_event(slint::platform::WindowEvent::KeyPressed {
            text: Key::Shift.into(),
        });
    key(app, Key::Tab);
    app.window()
        .dispatch_event(slint::platform::WindowEvent::KeyReleased {
            text: Key::Shift.into(),
        });
    key(app, Key::Return);
    assert_eq!(
        state.get_target_anchor().as_str(),
        "目标",
        "图片链接应参与 Tab 导航并支持 Enter 激活"
    );

    set_markdown_preview(app, jobs, "正文\n", 2);
    right_click(app, 400., 122.);
    key(app, Key::Escape);
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(60));
    slint::platform::update_timers_and_animations();
    click(app, 700., 127.);
    assert_eq!(
        state.get_text().as_str(),
        "正文\n",
        "预览块菜单取消后退场期间不能提交旧插入项"
    );

    set_markdown_preview(app, jobs, "", 2);
    right_click(app, 400., 122.);
    key(app, Key::Escape);
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(60));
    slint::platform::update_timers_and_animations();
    click(app, 450., 140.);
    assert!(
        state.get_text().is_empty(),
        "空预览菜单取消后退场期间不能提交旧插入项"
    );

    let insertions = [
        (1, "# 内容"),
        (2, "**内容**"),
        (3, "*内容*"),
        (4, "~~内容~~"),
        (5, "`内容`"),
        (6, "[内容](https://)"),
        (7, "![内容](images/example.png)"),
        (8, "> 内容"),
        (9, "- 内容"),
        (10, "1. 内容"),
        (11, "- [ ] 内容"),
        (13, "---"),
    ];
    for (menu_index, expected) in insertions {
        set_markdown_preview(app, jobs, "正文\n", 2);
        right_click(app, 400., 122.);
        if menu_index == 1 {
            snapshot(app, "markdown-paragraph-menu-zh-light");
        }
        click(app, 700., 127. + (menu_index - 1) as f32 * 26.);
        settle(jobs);
        assert!(
            state.get_text().contains(expected),
            "右键常用插入项 {menu_index} 应写入 {expected}，当前正文：{}",
            state.get_text()
        );
    }

    for (kind, y, expected) in [
        (13, 154., "> [!NOTE]"),
        (14, 180., "> [!TIP]"),
        (15, 206., "> [!IMPORTANT]"),
        (16, 232., "> [!WARNING]"),
        (17, 258., "> [!CRITICAL]"),
        (18, 284., "::: details"),
        (19, 310., ":::: tabs"),
        (20, 337., "```ansi"),
    ] {
        set_markdown_preview(app, jobs, "正文\n", 2);
        right_click(app, 400., 122.);
        click(app, 500., y);
        settle(jobs);
        assert!(
            state.get_text().contains(expected),
            "预览块右键插入项 {kind} 应写入 {expected}，当前正文：{}",
            state.get_text()
        );
    }

    for (kind, y, expected) in [
        (13, 140., "> [!NOTE]"),
        (14, 166., "> [!TIP]"),
        (15, 192., "> [!IMPORTANT]"),
        (16, 218., "> [!WARNING]"),
        (17, 244., "> [!CRITICAL]"),
        (18, 270., "::: details"),
        (19, 296., ":::: tabs"),
        (20, 323., "```ansi"),
    ] {
        set_markdown_preview(app, jobs, "", 2);
        right_click(app, 400., 122.);
        click(app, 700., y);
        settle(jobs);
        assert!(
            state.get_text().contains(expected),
            "空预览右键插入项 {kind} 应写入 {expected}，当前正文：{}",
            state.get_text()
        );
    }

    set_markdown_preview(app, jobs, "正文\n", 2);
    right_click(app, 400., 122.);
    click(app, 700., 413.);
    snapshot(app, "markdown-insert-table-zh-light");
    assert_eq!(
        state.get_text().as_str(),
        "正文\n",
        "打开表格弹窗时不应立即改写正文"
    );
    click(app, 772., 326.);
    select_all(app);
    key(app, "2");
    click(app, 927., 368.);
    select_all(app);
    key(app, "4");
    click(app, 937., 453.);
    settle(jobs);
    let inserted = state.get_text();
    assert!(
        inserted.contains("| 列 1 | 列 2 | 列 3 | 列 4 |"),
        "应按指定列数生成表格，当前正文：{inserted}"
    );
    assert_eq!(
        inserted.matches("|  |  |  |  |").count(),
        1,
        "两行表格应包含一行数据"
    );

    set_markdown_preview(app, jobs, "正文\n", 2);
    right_click(app, 400., 122.);
    click(app, 700., 413.);
    key(app, Key::Escape);
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(60));
    slint::platform::update_timers_and_animations();
    click(app, 937., 453.);
    assert_eq!(
        state.get_text().as_str(),
        "正文\n",
        "表格弹窗取消后退场期间不能再次确认插入"
    );

    let (_directory, paths) = crate::services::path_service::fixture();
    let path = paths.root.join("document.md");
    let image = paths.root.join("local.png");
    image::RgbaImage::new(3, 2).save(&image).unwrap();
    std::fs::write(&path, "\u{feff}![图片](local.png)\r\n").unwrap();
    state.set_encoding(0);
    assert!(jobs.dispatch(app, "markdown", vec![path.clone()]));
    settle(jobs);
    settle(jobs);
    assert_eq!(state.get_text(), "![图片](local.png)\r\n");
    let edit = state.invoke_create_table(0, 0, "2".into(), "2".into());
    assert!(edit.replacement.contains("|\r\n|"));
    assert_eq!(edit.cursor as usize, edit.replacement.trim_end().len());
    let edit = state.invoke_syntax(0, 0, 19);
    assert!(edit.replacement.contains("tabs\r\n"));
    assert_eq!(edit.cursor as usize, edit.replacement.len());
    assert_eq!(state.get_blocks().row_data(0).unwrap().image_width, 3);
    image::RgbaImage::new(5, 2).save(&image).unwrap();
    assert!(jobs.dispatch(app, "markdown", vec![path.clone()]));
    settle(jobs);
    settle(jobs);
    assert_eq!(state.get_blocks().row_data(0).unwrap().image_width, 5);
    state.invoke_render();
    state.invoke_reset_session();
    settle(jobs);
    assert!(!state.get_preview_current());
    assert_eq!(state.get_blocks().row_count(), 0);
    assert!(!state.get_parsing());
    state.invoke_render();
    settle(jobs);
    assert_eq!(state.get_blocks().row_data(0).unwrap().image_width, 0);
    assert!(jobs.dispatch(app, "markdown", vec![path]));
    state.set_text("保留新编辑".into());
    state.invoke_invalidate();
    settle(jobs);
    assert_eq!(state.get_text(), "保留新编辑");
}
