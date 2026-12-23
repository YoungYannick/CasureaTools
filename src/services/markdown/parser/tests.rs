use super::*;
use std::fmt::Write;

const BODY: BlockType = BlockType::Body;
const HEADING: BlockType = BlockType::Heading;
const CODE: BlockType = BlockType::Code;
const QUOTE: BlockType = BlockType::Quote;
const LIST: BlockType = BlockType::List;
const RULE: BlockType = BlockType::Rule;
const TABLE: BlockType = BlockType::Table;
const CALLOUT: BlockType = BlockType::Callout;
const DETAILS: BlockType = BlockType::Details;
const TAB: BlockType = BlockType::Tab;
const IMAGE: BlockType = BlockType::Image;
const WARNING: BlockType = BlockType::Warning;
const ANSI: BlockType = BlockType::Ansi;

fn kinds(blocks: &[Block]) -> Vec<BlockType> {
    blocks.iter().map(|block| block.kind_type()).collect()
}

fn text(blocks: &[Block]) -> String {
    blocks
        .iter()
        .map(|block| block.text.as_str())
        .collect::<Vec<_>>()
        .join("|")
}

#[test]
fn common_markdown_and_safe_raw_html_keep_their_content() {
    let rendered = parse(
            "# 标题\n\n正文 **粗体**、*斜体*、~~删除~~、`代码` 与 [链接](https://example.org)\n\n<script>alert(1)</script>\n\n- [x] 完成\n- [ ] 未完成\n\n| 左 | 右 |\n| --- | ---: |\n| A | B |",
            false,
            false,
            &ViewState::default(),
        )
        .unwrap();
    let heading = rendered
        .blocks
        .iter()
        .find(|block| block.kind_type() == HEADING && block.text == "标题")
        .unwrap();
    assert_eq!(heading.styled, "__标题__");
    assert!(
        rendered
            .blocks
            .iter()
            .any(|block| block.text.contains("<script>"))
    );
    assert!(rendered.blocks.iter().any(|block| block.text.contains("☑")));
    assert!(
        rendered
            .blocks
            .iter()
            .any(|block| block.marker == "☑" && !block.styled.contains("☑"))
    );
    let table = rendered
        .blocks
        .iter()
        .find(|block| block.kind_type() == TABLE)
        .unwrap();
    let table = table.table().unwrap();
    assert_eq!(table.columns, 2);
    assert_eq!(table.cells.len(), 4);
    assert!(table.cells[0].header && table.cells[1].header);
    assert_eq!(table.cells[1].alignment, 2);
    assert!(!table.cells[2].header);
    assert_eq!(table.cells[2].styled, "A");
    assert!(
        rendered
            .blocks
            .iter()
            .all(|block| !block.styled.contains("<script>"))
    );
}

#[test]
fn blocks_keep_absolute_source_ranges_and_raw_table_cells() {
    let source =
        "# 标题\n\n| **A** | B |\n| --- | ---: |\n| x\\|y | Z |\n\n::: details 更多\n内文\n:::\n";
    let rendered = parse(source, true, false, &ViewState::default()).unwrap();
    let heading = rendered
        .blocks
        .iter()
        .find(|block| block.kind_type() == HEADING)
        .unwrap();
    assert_eq!((heading.source_start, heading.source_end), (0, 9));
    assert_eq!(heading.raw, "# 标题\n");
    let table = rendered
        .blocks
        .iter()
        .find(|block| block.kind_type() == TABLE)
        .unwrap();
    let table_source = "| **A** | B |\n| --- | ---: |\n| x\\|y | Z |";
    let start = source.find(table_source).unwrap();
    assert_eq!(
        (table.source_start, table.source_end),
        (start, start + table_source.len() + 1)
    );
    assert_eq!(
        table
            .table()
            .unwrap()
            .cells
            .iter()
            .map(|cell| cell.raw.as_str())
            .collect::<Vec<_>>(),
        ["**A**", "B", "x\\|y", "Z"]
    );
}

#[test]
fn table_cells_keep_their_first_link_target() {
    let rendered = parse(
        "| 名称 | 地址 |\n| --- | --- |\n| 文档 | [打开](https://example.org/a?b=1) |\n",
        false,
        false,
        &ViewState::default(),
    )
    .unwrap();
    let table = rendered
        .blocks
        .iter()
        .find(|block| block.kind_type() == TABLE)
        .unwrap();
    let table = table.table().unwrap();
    assert_eq!(table.cells[2].link, "");
    assert_eq!(table.cells[3].link, "https://example.org/a?b=1");

    let paragraph = parse(
        "查看 [文档](https://example.org/docs)",
        false,
        false,
        &ViewState::default(),
    )
    .unwrap();
    assert_eq!(paragraph.blocks[0].link, "https://example.org/docs");
}

#[test]
fn quote_soft_breaks_and_task_ranges_keep_their_source() {
    let quoted = parse("> 内容\n> 1123\n", false, false, &ViewState::default()).unwrap();
    assert_eq!(quoted.blocks[0].text, "内容\n1123");
    assert_eq!(quoted.blocks[0].styled, "内容\n1123");

    let source = "- [ ] 未完成\n";
    let task = parse(source, false, false, &ViewState::default()).unwrap();
    assert_eq!(task.blocks[0].marker, "☐");
    assert_eq!(task.blocks[0].raw, "[ ] 未完成");
    assert_eq!(
        &source[task.blocks[0].source_start..task.blocks[0].source_end],
        task.blocks[0].raw
    );
}

#[test]
fn basic_html_renders_as_native_markdown_blocks_without_executing_scripts() {
    let source = "<h1>标题</h1>\n\n<div align=\"center\">居中</div>\n\n<img src=\"images/a.ico\" alt=\"图标\" width=\"\">\n\n<div align=\"center\"><img src='images/b.png' alt='居中图' style='width: 120px; height: auto; max-width: 100%'></div>\n\n<script>alert(1)</script>";
    let rendered = parse(source, false, false, &ViewState::default()).unwrap();
    assert!(rendered.blocks.len() > 1);
    assert!(rendered.blocks.iter().all(|block| {
        block.source_start <= block.source_end
            && block.source_end <= source.len()
            && block.raw == source[block.source_start..block.source_end]
    }));
    let first_range = (
        rendered.blocks[0].source_start,
        rendered.blocks[0].source_end,
    );
    assert!(
        rendered
            .blocks
            .iter()
            .any(|block| { (block.source_start, block.source_end) != first_range })
    );
    let heading = rendered
        .blocks
        .iter()
        .find(|block| block.kind_type() == HEADING)
        .unwrap();
    assert_eq!(heading.text, "标题");
    assert_eq!(heading.level, 1);
    assert_eq!(heading.align, 0);
    let centered = rendered
        .blocks
        .iter()
        .find(|block| block.kind_type() == BODY && block.text == "居中")
        .unwrap();
    assert_eq!(centered.align, 1);
    let image = rendered
        .blocks
        .iter()
        .find(|block| block.kind_type() == IMAGE && block.source() == "images/a.ico")
        .unwrap();
    assert_eq!(image.text, "图标");
    assert_eq!(image.image().unwrap().width_request, 0);
    let centered_image = rendered
        .blocks
        .iter()
        .find(|block| block.kind_type() == IMAGE && block.source() == "images/b.png")
        .unwrap();
    assert_eq!(centered_image.align, 1);
    assert_eq!(centered_image.text, "居中图");
    assert_eq!(centered_image.image().unwrap().width_request, 120);
    assert_eq!(centered_image.image().unwrap().height_request, 0);
    assert_eq!(centered_image.image().unwrap().max_width_percent, 100);
    let script = rendered
        .blocks
        .iter()
        .find(|block| block.text.contains("<script>"))
        .unwrap();
    assert_eq!(script.kind_type(), BODY);
    assert!(script.styled.contains("alert"));
}

#[test]
fn inline_html_uses_native_styles_links_breaks_and_images() {
    let source = "前 <b>粗体</b>、<strong>强调</strong>、<i>斜体</i>、<em>重点</em>、<u>下划线</u>、<s>删除</s>、<del>旧值</del>、<code>x()</code>、<a href=\"https://example.org/a?b=1&amp;c=2\">链接</a><br>换行 <span>普通</span><img src=\"images/c.png\" alt=\"行内图\" width=\"96\" style=\"max-width: 100%\">";
    let rendered = parse(source, false, false, &ViewState::default()).unwrap();
    let block = rendered
        .blocks
        .iter()
        .find(|block| block.kind_type() == BODY)
        .unwrap();
    assert!(block.styled.contains("**粗体**"));
    assert!(block.styled.contains("**强调**"));
    assert!(block.styled.contains("*斜体*"));
    assert!(block.styled.contains("*重点*"));
    assert!(block.styled.contains("<u>下划线</u>"));
    assert!(block.styled.contains("~~删除~~"));
    assert!(block.styled.contains("~~旧值~~"));
    assert!(block.styled.contains("`x&#40;&#41;`"));
    assert!(
        block
            .styled
            .contains("[链接](<https://example.org/a?b=1&amp;c=2>)")
    );
    assert!(block.text.contains('\n'));
    assert!(block.text.contains("普通"));
    assert_eq!(block.link, "https://example.org/a?b=1&c=2");
    let image = rendered
        .blocks
        .iter()
        .find(|block| block.kind_type() == IMAGE)
        .unwrap();
    assert_eq!(image.source(), "images/c.png");
    assert_eq!(image.text, "行内图");
    assert_eq!(image.image().unwrap().width_request, 96);
    assert_eq!(image.image().unwrap().max_width_percent, 100);
}

#[test]
fn html_headings_lists_quotes_code_rules_and_details_map_to_native_blocks() {
    let source = "<h2 align=\"right\">标题</h2><blockquote>引用 <b>重点</b></blockquote><ul><li>甲</li><li>乙</li></ul><ol start=\"3\"><li>丙</li></ol><pre>fn main() {}</pre><hr><details open><summary>更多</summary><p align=\"center\">正文</p></details><details><summary>默认折叠</summary><p>隐藏内容</p></details>";
    let rendered = parse(source, false, false, &ViewState::default()).unwrap();
    let heading = rendered
        .blocks
        .iter()
        .find(|block| block.kind_type() == HEADING)
        .unwrap();
    assert_eq!(
        (heading.level, heading.align, heading.text.as_str()),
        (2, 2, "标题")
    );
    let quote = rendered
        .blocks
        .iter()
        .find(|block| block.kind_type() == QUOTE)
        .unwrap();
    assert_eq!(quote.quote, 1);
    assert!(quote.styled.contains("**重点**"));
    let lists = rendered
        .blocks
        .iter()
        .filter(|block| block.kind_type() == LIST)
        .collect::<Vec<_>>();
    assert_eq!(lists.len(), 3);
    assert_eq!(lists[0].marker, "•");
    assert_eq!(lists[2].marker, "3.");
    assert!(
        rendered
            .blocks
            .iter()
            .any(|block| block.kind_type() == CODE && block.text == "fn main() {}")
    );
    assert!(
        rendered
            .blocks
            .iter()
            .any(|block| block.kind_type() == RULE)
    );
    let details = rendered
        .blocks
        .iter()
        .filter(|block| block.kind_type() == DETAILS)
        .collect::<Vec<_>>();
    assert_eq!(details.len(), 2);
    assert!(details[0].selected);
    assert!(!details[1].selected);
    assert!(
        rendered
            .blocks
            .iter()
            .any(|block| block.text == "正文" && block.align == 1)
    );
    assert!(
        !rendered
            .blocks
            .iter()
            .any(|block| block.text.contains("隐藏内容"))
    );
    let mut state = ViewState::default();
    state.collapsed.insert(details[1].control, false);
    let expanded = parse(source, false, false, &state).unwrap();
    assert!(
        expanded
            .blocks
            .iter()
            .any(|block| block.text.contains("隐藏内容"))
    );
}

#[test]
fn html_images_keep_center_and_width_across_remote_sources_and_container_blank_lines() {
    let source = "<img src=\"https://images.invalid/one.png\" align=\"center\" width=\"100\">\n\n<div align=\"center\">\n\n<img src=\"https://images.invalid/two.png\" width=\"50\">\n\n</div>\n\n<details open>\n<summary>更多</summary>\n\n<p align=\"center\">正文</p>\n\n</details>";
    let rendered = parse(source, false, false, &ViewState::default()).unwrap();
    let images = rendered
        .blocks
        .iter()
        .filter(|block| block.kind_type() == IMAGE)
        .collect::<Vec<_>>();
    assert_eq!(images.len(), 2);
    assert_eq!(images[0].source(), "https://images.invalid/one.png");
    assert_eq!(
        (images[0].align, images[0].image().unwrap().width_request),
        (1, 100)
    );
    assert_eq!(images[1].source(), "https://images.invalid/two.png");
    assert_eq!(
        (images[1].align, images[1].image().unwrap().width_request),
        (1, 50)
    );
    assert!(
        !rendered
            .blocks
            .iter()
            .any(|block| block.text.contains("<div") || block.text.contains("</div>"))
    );
    let details = rendered
        .blocks
        .iter()
        .find(|block| block.kind_type() == DETAILS)
        .unwrap();
    assert!(details.selected);
    assert_eq!(details.text, "更多");
    assert!(
        rendered
            .blocks
            .iter()
            .any(|block| block.text == "正文" && block.align == 1)
    );
}

#[test]
fn html_container_keeps_markdown_and_image_order() {
    let source = "<div align=\"center\">\n\n<img src=\"https://images.invalid/logo.png\">\n\n# Casurea Tools\n\n多功能 **重点** 工具箱\n\n[快速开始](#快速开始) · [使用说明](#使用说明)\n\n</div>\n\n<div align=\"center\">\n\n<img src=\"https://images.invalid/body.png\">\n\n\n12\n12\n12\n\n</div>";
    let rendered = parse(source, false, false, &ViewState::default()).unwrap();
    assert_eq!(
        kinds(&rendered.blocks),
        [IMAGE, HEADING, BODY, BODY, IMAGE, BODY]
    );
    assert_eq!(
        rendered.blocks[0].source(),
        "https://images.invalid/logo.png"
    );
    assert_eq!(rendered.blocks[1].text, "Casurea Tools");
    assert!(rendered.blocks[2].styled.contains("**重点**"));
    assert!(
        rendered.blocks[3]
            .styled
            .contains("[快速开始](<#快速开始>)")
    );
    assert_eq!(
        rendered.blocks[4].source(),
        "https://images.invalid/body.png"
    );
    assert!(rendered.blocks[5].text.contains("12\n12\n12"));
    assert!(rendered.blocks.iter().all(|block| block.align == 1));
    assert!(
        !rendered
            .blocks
            .iter()
            .any(|block| block.text.contains("<div") || block.text.contains("</div>"))
    );
}

#[test]
fn html_list_items_keep_mixed_image_and_markdown_order() {
    let source = "<ul><li><img src=\"https://images.invalid/first.png\"> **甲**</li><li>乙 <img src=\"https://images.invalid/second.png\"> 丙</li></ul>";
    let rendered = parse(source, false, false, &ViewState::default()).unwrap();
    assert_eq!(kinds(&rendered.blocks), [IMAGE, BODY, LIST, IMAGE, BODY]);
    assert_eq!(
        rendered.blocks[0].source(),
        "https://images.invalid/first.png"
    );
    assert_eq!(rendered.blocks[0].marker, "•");
    assert!(rendered.blocks[1].styled.contains("**甲**"));
    assert_eq!(rendered.blocks[2].text, "• 乙");
    assert_eq!(
        rendered.blocks[3].source(),
        "https://images.invalid/second.png"
    );
    assert_eq!(rendered.blocks[4].text, "丙");
    assert_eq!(
        rendered
            .blocks
            .iter()
            .filter(|block| block.marker == "•")
            .count(),
        2
    );
}

#[test]
fn html_blank_line_protection_does_not_change_fenced_code() {
    let source = "```html\n<div align=\"center\">\n\n正文\n\n</div>\n```\n";
    let rendered = parse(source, false, false, &ViewState::default()).unwrap();
    let code = rendered
        .blocks
        .iter()
        .find(|block| block.kind_type() == CODE)
        .unwrap();
    assert_eq!(code.text, "<div align=\"center\">\n\n正文\n\n</div>");
}

#[test]
fn html_details_renders_nested_markdown_fences_after_blank_lines() {
    let source = "<details>\n<summary>展开完整源码目录</summary>\n\n```text\nfn main() {\n\n}\n```\n\n</details>";
    let collapsed = parse(source, false, false, &ViewState::default()).unwrap();
    let header = collapsed
        .blocks
        .iter()
        .find(|block| block.kind_type() == DETAILS)
        .unwrap();
    assert!(!header.selected);
    let mut state = ViewState::default();
    state.collapsed.insert(header.control, false);
    let expanded = parse(source, false, false, &state).unwrap();
    let details = expanded
        .blocks
        .iter()
        .find(|block| block.kind_type() == DETAILS)
        .unwrap();
    assert!(details.selected);
    let code = expanded
        .blocks
        .iter()
        .find(|block| block.kind_type() == CODE)
        .unwrap();
    assert_eq!(code.text, "fn main() {\n\n}");
    assert_eq!(code.group, details.group);
    assert!(
        !expanded
            .blocks
            .iter()
            .any(|block| block.text.contains("```"))
    );
}

#[test]
fn html_inline_styles_recover_crossed_end_tags_without_leaking_styles() {
    let source = "<b><i><u><s>111</s></u></i></b> <b><i>222</b></i>";
    let rendered = parse(source, false, false, &ViewState::default()).unwrap();
    let block = rendered
        .blocks
        .iter()
        .find(|block| block.kind_type() == BODY)
        .unwrap();
    assert_eq!(block.text, "111 222");
    assert!(block.styled.contains("***<u>~~111~~</u>***"));
    assert!(block.styled.contains("***222***"));
    assert!(!block.styled.contains("</b>"));
    assert!(!block.styled.contains("</i>"));
}

#[test]
fn html_block_stack_never_skips_an_unclosed_inner_container() {
    let source = "<div align=\"center\">外层<div>内层</div>";
    let rendered = parse(source, false, false, &ViewState::default()).unwrap();
    let bodies = rendered
        .blocks
        .iter()
        .filter(|block| block.kind_type() == BODY)
        .collect::<Vec<_>>();
    assert_eq!(bodies.len(), 2);
    assert_eq!(
        bodies
            .iter()
            .map(|block| (block.text.as_str(), block.align))
            .collect::<Vec<_>>(),
        [("外层", 1), ("内层", 1)]
    );
    assert!(
        !rendered
            .blocks
            .iter()
            .any(|block| block.text.contains("<div") || block.text.contains("</div>"))
    );
}

#[test]
fn forum_groups_wrap_headers_and_bodies_in_one_container() {
    let source = "> [!NOTE]\n> 提示正文\n\n::: details 更多\n详情正文\n\n- 项\n:::\n";
    let rendered = parse(source, true, false, &ViewState::default()).unwrap();
    for header_kind in [CALLOUT, DETAILS] {
        let header_index = rendered
            .blocks
            .iter()
            .position(|block| block.kind_type() == header_kind)
            .unwrap();
        let header = &rendered.blocks[header_index];
        assert_ne!(header.group, 0);
        assert!(header.group_first);
        assert!(!header.group_last);
        let body = &rendered.blocks[header_index + 1];
        assert_eq!(body.group, header.group);
        let last = rendered
            .blocks
            .iter()
            .skip(header_index + 1)
            .take_while(|block| block.group == header.group)
            .last()
            .unwrap();
        assert!(last.group_last);
    }

    let mut state = ViewState::default();
    state.collapsed.insert(0, true);
    let collapsed = parse("::: details 更多\n正文\n:::\n", true, false, &state).unwrap();
    assert_eq!(collapsed.blocks.len(), 1);
    assert_ne!(collapsed.blocks[0].group, 0);
    assert!(collapsed.blocks[0].group_first && collapsed.blocks[0].group_last);
}

#[test]
fn table_cells_capture_their_first_image_target() {
    let rendered = parse(
        "| 名称 | 图片 |\n| --- | --- |\n| A | ![替代](images/a.png) ![忽略](images/b.png) |\n",
        false,
        false,
        &ViewState::default(),
    )
    .unwrap();
    let table = rendered
        .blocks
        .iter()
        .find(|block| block.kind_type() == TABLE)
        .unwrap();
    let table = table.table().unwrap();
    assert_eq!(table.cells[3].image_source, "images/a.png");
    assert_eq!(table.cells[3].styled, "替代&#32;忽略");
}

#[test]
fn quotes_lists_and_fenced_code_keep_their_structure() {
    let rendered = parse(
        "> - 项目\n>   - [x] 子项\n>\n>   ```rust\n>   let value = 1;\n>   ```\n",
        false,
        false,
        &ViewState::default(),
    )
    .unwrap();
    let child = rendered
        .blocks
        .iter()
        .find(|block| block.text.contains("子项"))
        .unwrap();
    assert_eq!(child.kind_type(), QUOTE);
    assert_eq!(child.quote, 1);
    assert_eq!(child.indent, 2);
    assert_eq!(child.marker, "☑");
    let code = rendered
        .blocks
        .iter()
        .find(|block| block.kind_type() == CODE)
        .unwrap();
    assert_eq!(code.quote, 1);
    assert_eq!(code.indent, 1);
    assert_eq!(code.language(), "rust");
}

#[test]
fn tight_list_styles_and_linked_images_keep_their_markers() {
    let rendered = parse(
            "- **粗体** 与 [链接](https://example.org)\n- [![替代](source.png)](https://example.org/image)\n",
            false,
            false,
            &ViewState::default(),
        )
        .unwrap();
    assert_eq!(kinds(&rendered.blocks), [LIST, IMAGE]);
    let text = &rendered.blocks[0];
    assert_eq!(text.marker, "•");
    assert!(text.styled.contains("**粗体**"));
    assert!(text.styled.contains("[链接](<https://example.org>)"));
    let image = &rendered.blocks[1];
    assert_eq!(image.marker, "•");
    assert_eq!(image.text, "替代");
    assert_eq!(image.source(), "source.png");
    assert_eq!(image.anchor, "https://example.org/image");
}

#[test]
fn bare_http_and_www_links_become_clickable_without_consuming_punctuation() {
    let rendered = parse(
        "访问 https://example.org/a，以及 www.example.org。",
        false,
        false,
        &ViewState::default(),
    )
    .unwrap();
    assert_eq!(rendered.blocks.len(), 1);
    assert_eq!(
        rendered.blocks[0].text,
        "访问 https://example.org/a，以及 www.example.org。"
    );
    assert!(
        rendered.blocks[0]
            .styled
            .contains("[https&#58;&#47;&#47;example&#46;org&#47;a](<https://example.org/a>)，以及")
    );
    assert!(
        rendered.blocks[0]
            .styled
            .contains("[www&#46;example&#46;org](<https://www.example.org>)。")
    );
}

#[test]
fn empty_items_and_empty_parents_keep_their_markers() {
    let rendered = parse(
        "-\n- [ ]\n-\n  - 子项\n",
        false,
        false,
        &ViewState::default(),
    )
    .unwrap();
    assert_eq!(kinds(&rendered.blocks), [LIST, LIST, LIST, LIST]);
    assert_eq!(
        rendered
            .blocks
            .iter()
            .map(|block| block.marker.as_str())
            .collect::<Vec<_>>(),
        ["•", "☐", "•", "•"]
    );
    assert_eq!(rendered.blocks[2].indent, 1);
    assert_eq!(rendered.blocks[3].indent, 2);
    assert_eq!(rendered.blocks[3].text, "• 子项");
}

#[test]
fn forum_switch_controls_callouts_details_and_tabs() {
    let source = "> [!WARNING]- 注意\n> 内容\n\n:::: tabs\n::: tab-item 甲\nA\n:::\n::: tab-item 乙\nB\n:::\n::::\n\n::: details 更多\nC\n:::\n";
    let off = parse(source, false, false, &ViewState::default()).unwrap();
    assert!(
        !kinds(&off.blocks)
            .iter()
            .any(|kind| [CALLOUT, DETAILS, TAB].contains(kind))
    );
    let on = parse(source, true, false, &ViewState::default()).unwrap();
    assert_eq!(
        kinds(&on.blocks)
            .iter()
            .filter(|kind| [CALLOUT, DETAILS, TAB].contains(kind))
            .count(),
        3
    );
    let tabs = on
        .blocks
        .iter()
        .find(|block| block.kind_type() == TAB)
        .unwrap();
    assert_eq!(tabs.tabs().len(), 2);
    assert!(tabs.tabs()[0].selected);
    assert!(!tabs.tabs()[1].selected);
    assert!(!text(&on.blocks).contains("内容"));
    assert!(text(&on.blocks).contains("A"));
    assert!(!text(&on.blocks).contains("B"));
}

#[test]
fn same_fence_details_close_in_stack_order() {
    let rendered = parse(
        "::: details 外层\n外层正文\n::: details 内层\n内层正文\n:::\n:::\n",
        true,
        false,
        &ViewState::default(),
    )
    .unwrap();
    let details = rendered
        .blocks
        .iter()
        .filter(|block| block.kind_type() == DETAILS)
        .collect::<Vec<_>>();
    assert_eq!(details.len(), 2);
    assert!(details.iter().all(|block| block.selected));
    assert!(text(&rendered.blocks).contains("内层正文"));
}

#[test]
fn details_remember_their_collapsed_state_without_losing_the_body() {
    let source = "::: details 更多\n正文\n:::\n";
    let mut state = ViewState::default();
    state.collapsed.insert(0, true);
    let collapsed = parse(source, true, false, &state).unwrap();
    assert_eq!(collapsed.blocks.len(), 1);
    assert_eq!(collapsed.blocks[0].kind_type(), DETAILS);
    assert!(!collapsed.blocks[0].selected);

    state.collapsed.insert(0, false);
    let expanded = parse(source, true, false, &state).unwrap();
    assert!(expanded.blocks[0].selected);
    assert!(text(&expanded.blocks).contains("正文"));
}

#[test]
fn callout_markers_inside_fences_stay_in_code() {
    let rendered = parse(
        "```md\n> [!NOTE]\n> 示例正文\n```\n\n> [!NOTE]\n> 真正提示\n",
        true,
        false,
        &ViewState::default(),
    )
    .unwrap();
    assert_eq!(
        rendered
            .blocks
            .iter()
            .filter(|block| block.kind_type() == CALLOUT)
            .count(),
        1
    );
    let code = rendered
        .blocks
        .iter()
        .find(|block| block.kind_type() == CODE)
        .unwrap();
    assert!(code.text.contains("> [!NOTE]"));
    assert!(text(&rendered.blocks).contains("真正提示"));
}

#[test]
fn callout_without_a_body_does_not_read_past_the_source() {
    let rendered = parse("> [!NOTE]", true, false, &ViewState::default()).unwrap();
    assert_eq!(kinds(&rendered.blocks), [CALLOUT]);
    assert_eq!(rendered.blocks[0].level, 0);
}

#[test]
fn an_invalid_remembered_tab_falls_back_to_the_first_item() {
    let mut state = ViewState::default();
    state.tabs.insert(0, 99);
    let rendered = parse(
        ":::: tabs\n::: tab-item 甲\n甲正文\n:::\n::: tab-item 乙\n乙正文\n:::\n::::\n",
        true,
        false,
        &state,
    )
    .unwrap();
    let tabs = rendered
        .blocks
        .iter()
        .filter(|block| block.kind_type() == TAB)
        .collect::<Vec<_>>();
    assert_eq!(tabs.len(), 1);
    assert_eq!(tabs[0].tabs().len(), 2);
    assert!(tabs[0].tabs()[0].selected);
    assert!(!tabs[0].tabs()[1].selected);
    assert!(text(&rendered.blocks).contains("甲正文"));
    assert!(!text(&rendered.blocks).contains("乙正文"));
}

#[test]
fn container_closures_follow_the_nearest_exact_fence() {
    let source = ":::::: tabs\n::::: tab-item 外层\n外层\n\n:::: tabs\n::: tab-item 内层甲\nA\n:::\n::: tab-item 内层乙\nB\n:::\n::::\n:::::\n::::: tab-item 外层二\nC\n:::::\n::::::\n";
    let rendered = parse(source, true, false, &ViewState::default()).unwrap();
    assert_eq!(
        kinds(&rendered.blocks)
            .iter()
            .filter(|kind| **kind == TAB)
            .count(),
        2
    );
    assert_eq!(
        rendered
            .blocks
            .iter()
            .filter(|block| block.kind_type() == TAB)
            .map(|block| block.tabs().len())
            .sum::<usize>(),
        4
    );
    assert!(text(&rendered.blocks).contains("A"));
    assert!(!text(&rendered.blocks).contains("C"));
    assert!(
        !rendered
            .blocks
            .iter()
            .any(|block| block.kind_type() == WARNING)
    );

    let mut state = ViewState::default();
    state.tabs.insert(0, 1);
    let second = parse(source, true, false, &state).unwrap();
    assert!(text(&second.blocks).contains("C"));
    assert!(!text(&second.blocks).contains("A"));
}

fn insert_tabs(source: &str, start: usize, end: usize) -> (String, TabsInsertion) {
    let snippet = ":::: tabs\n::: tab-item 新甲\n新内容\n:::\n::: tab-item 新乙\n新内容\n:::\n::::";
    let insertion = tabs_insertion(source, start, end, snippet).expect("应当扩展外层 Tabs");
    let mut result = String::new();
    result.push_str(&source[..insertion.start]);
    result.push_str(&insertion.text);
    result.push_str(&source[insertion.end..]);
    assert_eq!(&result[insertion.anchor..insertion.cursor], snippet);
    (result, insertion)
}

#[test]
fn inserting_tabs_inside_written_tabs_expands_outer_fences() {
    let source = ":::: tabs\n::: tab-item 外层\n插入点\n:::\n::::\n";
    let offset = source.find("插入点").unwrap();
    let (result, insertion) = insert_tabs(source, offset, offset + "插入点".len());
    assert_eq!(
        result,
        ":::::: tabs\n::::: tab-item 外层\n:::: tabs\n::: tab-item 新甲\n新内容\n:::\n::: tab-item 新乙\n新内容\n:::\n::::\n:::::\n::::::\n"
    );
    assert_eq!(insertion.start, 0);
    assert_eq!(insertion.end, source.trim_end().len());
    let rendered = parse(&result, true, false, &ViewState::default()).unwrap();
    assert_eq!(
        rendered
            .blocks
            .iter()
            .filter(|block| block.kind_type() == TAB)
            .count(),
        2
    );
    assert_eq!(
        rendered
            .blocks
            .iter()
            .filter(|block| block.kind_type() == TAB)
            .map(|block| block.tabs().len())
            .sum::<usize>(),
        3
    );
    assert!(text(&rendered.blocks).contains("新内容"));
    assert!(
        !rendered
            .blocks
            .iter()
            .any(|block| block.kind_type() == WARNING)
    );
}

#[test]
fn inserting_tabs_synchronizes_sibling_tab_item_fences() {
    let source =
        ":::: tabs\n::: tab-item 新甲\n插入点\n:::\n::: tab-item 新乙\n第二正文\n:::\n::::\n";
    let offset = source.find("插入点").unwrap();
    let (result, _) = insert_tabs(source, offset, offset + "插入点".len());
    assert_eq!(
        result,
        ":::::: tabs\n::::: tab-item 新甲\n:::: tabs\n::: tab-item 新甲\n新内容\n:::\n::: tab-item 新乙\n新内容\n:::\n::::\n:::::\n::::: tab-item 新乙\n第二正文\n:::::\n::::::\n"
    );
    let rendered = parse(&result, true, false, &ViewState::default()).unwrap();
    let tabs = rendered
        .blocks
        .iter()
        .filter(|block| block.kind_type() == TAB)
        .collect::<Vec<_>>();
    assert_eq!(
        tabs.iter()
            .map(|block| block.tabs().len())
            .collect::<Vec<_>>(),
        [2, 2]
    );
    assert_eq!(
        tabs[0]
            .tabs()
            .iter()
            .map(|item| item.title.as_str())
            .collect::<Vec<_>>(),
        ["新甲", "新乙"]
    );
    assert!(
        !rendered
            .blocks
            .iter()
            .any(|block| block.kind_type() == WARNING)
    );
}

#[test]
fn inserting_tabs_accumulates_colons_across_existing_nested_tabs() {
    let source = ":::::: tabs\n::::: tab-item 外层\n外层\n\n:::: tabs\n::: tab-item 内层\n插入点\n:::\n::::\n:::::\n::::::\n";
    let offset = source.find("插入点").unwrap();
    let (result, _) = insert_tabs(source, offset, offset + "插入点".len());
    assert!(result.starts_with(":::::::: tabs\n::::::: tab-item 外层\n"));
    assert!(result.contains("\n:::::: tabs\n::::: tab-item 内层\n"));
    assert!(result.ends_with("\n:::::\n::::::\n:::::::\n::::::::\n"));
    let rendered = parse(&result, true, false, &ViewState::default()).unwrap();
    assert_eq!(
        rendered
            .blocks
            .iter()
            .filter(|block| block.kind_type() == TAB)
            .count(),
        3
    );
    assert_eq!(
        rendered
            .blocks
            .iter()
            .filter(|block| block.kind_type() == TAB)
            .map(|block| block.tabs().len())
            .sum::<usize>(),
        4
    );
    assert!(
        !rendered
            .blocks
            .iter()
            .any(|block| block.kind_type() == WARNING)
    );
}

#[test]
fn inserting_tabs_inside_details_expands_every_enclosing_fence() {
    let source = ":::: tabs\n::: tab-item 外层\n::: details 更多\n插入点\n:::\n:::\n::::\n";
    let offset = source.find("插入点").unwrap();
    let (result, _) = insert_tabs(source, offset, offset + "插入点".len());
    assert!(
        result.starts_with(":::::: tabs\n::::: tab-item 外层\n::::: details 更多\n:::: tabs\n")
    );
    assert!(result.ends_with("\n::::\n:::::\n:::::\n::::::\n"));
    let rendered = parse(&result, true, false, &ViewState::default()).unwrap();
    assert_eq!(
        rendered
            .blocks
            .iter()
            .filter(|block| block.kind_type() == TAB)
            .count(),
        2
    );
    assert_eq!(
        rendered
            .blocks
            .iter()
            .filter(|block| block.kind_type() == DETAILS)
            .count(),
        1
    );
    assert!(
        !rendered
            .blocks
            .iter()
            .any(|block| block.kind_type() == WARNING)
    );
}

#[test]
fn inserting_tabs_preserves_crlf_and_replaces_selection() {
    let source = ":::: tabs\r\n::: tab-item 外层\r\n旧文本\r\n:::\r\n::::\r\n";
    let start = source.find("旧文本").unwrap();
    let end = start + "旧文本".len();
    let (result, insertion) = insert_tabs(source, start, end);
    assert!(result.starts_with(":::::: tabs\r\n::::: tab-item 外层\r\n:::: tabs\n"));
    assert!(result.ends_with("\n::::\r\n:::::\r\n::::::\r\n"));
    assert!(!result.contains("旧文本"));
    assert_eq!(
        insertion.anchor,
        ":::::: tabs\r\n::::: tab-item 外层\r\n".len()
    );
    let rendered = parse(&result, true, false, &ViewState::default()).unwrap();
    assert!(
        !rendered
            .blocks
            .iter()
            .any(|block| block.kind_type() == WARNING)
    );
}

#[test]
fn inserting_tabs_skips_expansion_outside_valid_content_contexts() {
    let snippet = ":::: tabs\n::: tab-item 新\n内容\n:::\n::::";
    let plain = "插入点";
    let offset = plain.find("插入点").unwrap();
    assert!(tabs_insertion(plain, offset, offset, snippet).is_none());

    let fenced = ":::: tabs\n::: tab-item 外层\n```\n插入点\n```\n:::\n::::\n";
    let offset = fenced.find("插入点").unwrap();
    assert!(tabs_insertion(fenced, offset, offset, snippet).is_none());

    let direct = ":::: tabs\n插入点\n::::\n";
    let offset = direct.find("插入点").unwrap();
    assert!(tabs_insertion(direct, offset, offset, snippet).is_none());

    let on_fence = ":::: tabs\n::: tab-item 外层\n:::\n::::\n";
    assert!(tabs_insertion(on_fence, 0, 0, snippet).is_none());
}

#[test]
fn short_or_malformed_fences_remain_readable() {
    let source = ":: tab-item 不识别\n后续正文\n\n::: tabs\n仍然保留\n";
    let rendered = parse(source, true, false, &ViewState::default()).unwrap();
    assert!(text(&rendered.blocks).contains(":: tab-item 不识别"));
    assert!(text(&rendered.blocks).contains("::: tabs"));
    assert!(text(&rendered.blocks).contains("仍然保留"));
    assert!(
        !rendered
            .blocks
            .iter()
            .any(|block| block.kind_type() == WARNING)
    );
}

#[test]
fn unclosed_valid_containers_keep_their_body_and_report_the_position() {
    let rendered = parse("::: details 更多\n正文", true, false, &ViewState::default()).unwrap();
    assert!(text(&rendered.blocks).contains("更多"));
    assert!(text(&rendered.blocks).contains("正文"));
    assert!(rendered.blocks.iter().any(|block| {
        block.kind_type() == WARNING
            && block.text == "markdown.unclosed"
            && block.control == 0
            && block.source() == "1"
            && block.raw == "::: details 更多"
            && "::: details 更多\n正文"[block.source_start..block.source_end] == block.raw
    }));
}

#[test]
fn table_cells_are_bounded() {
    let mut source = String::from("| 列 |\n| --- |\n");
    for _ in 0..MAX_TABLE_CELLS {
        source.push_str("| 值 |\n");
    }
    assert!(parse(&source, false, false, &ViewState::default()).is_err());
}

#[test]
fn tab_items_share_the_document_node_budget() {
    let mut source = String::from(":::: tabs\n");
    for index in 0..=MAX_BLOCKS {
        write!(source, "::: tab-item {index}\n:::\n").unwrap();
    }
    source.push_str("::::\n");
    assert!(parse(&source, true, false, &ViewState::default()).is_err());
}

#[test]
fn ansi_spans_share_the_document_budget_across_tabs() {
    let alternating = "\u{1b}[31mX\u{1b}[0m\u{1b}[32mX\u{1b}[0m".repeat(4_096);
    let source = format!(
        ":::: tabs\n::: tab-item 甲\n```ansi\n{alternating}\n```\n:::\n::: tab-item 乙\n```ansi\n{alternating}\n```\n:::\n::: tab-item 丙\n```ansi\n\u{1b}[31mX\u{1b}[0m\n```\n:::\n::::\n"
    );
    assert!(parse(&source, true, true, &ViewState::default()).is_err());
}

#[test]
fn ansi_only_applies_to_enabled_ansi_fences() {
    let source =
        "正文 `\\x1b[31m`\n\n```ansi\n\\x1b[1;31m红\\x1b[0m\n```\n\n```rust\n\\x1b[31m不解析\n```";
    let off = parse(source, false, false, &ViewState::default()).unwrap();
    assert!(!kinds(&off.blocks).contains(&ANSI));
    let on = parse(source, false, true, &ViewState::default()).unwrap();
    assert_eq!(
        kinds(&on.blocks)
            .iter()
            .filter(|kind| **kind == ANSI)
            .count(),
        1
    );
    let span = &on
        .blocks
        .iter()
        .find(|block| block.kind_type() == ANSI)
        .unwrap()
        .ansi()[0];
    assert!(span.bold);
    assert_eq!(span.foreground, Some([205, 49, 49]));
    assert!(
        on.blocks
            .iter()
            .any(|block| block.kind_type() == CODE && block.text.contains("\\x1b[31m不解析"))
    );
}

#[test]
fn block_type_ids_keep_the_interface_order() {
    let ids = [
        BODY,
        HEADING,
        CODE,
        QUOTE,
        LIST,
        RULE,
        TABLE,
        CALLOUT,
        DETAILS,
        TAB,
        IMAGE,
        WARNING,
        ANSI,
        BlockType::ImageBlocked,
        BlockType::ImageError,
    ]
    .map(BlockType::id);
    assert_eq!(ids, [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14]);
}

#[test]
fn image_state_changes_keep_the_source_and_size_request() {
    let source = "<img src=\"https://example.org/a.png\" width=\"120\">";
    let rendered = parse(source, false, false, &ViewState::default()).unwrap();
    let mut blocked = rendered.blocks[0].clone();
    blocked.set_image_blocked("https://blocked.example/b.png".to_owned());
    assert_eq!(blocked.kind_type(), BlockType::ImageBlocked);
    assert_eq!(blocked.source(), "https://blocked.example/b.png");
    assert_eq!(blocked.image().unwrap().width_request, 120);

    let mut failed = rendered.blocks[0].clone();
    failed.set_image_error("markdown.image_decode");
    assert_eq!(failed.kind_type(), BlockType::ImageError);
    assert_eq!(failed.source(), "https://example.org/a.png");
    assert_eq!(failed.image().unwrap().width_request, 120);
    assert_eq!(failed.text, "markdown.image_decode");
}
