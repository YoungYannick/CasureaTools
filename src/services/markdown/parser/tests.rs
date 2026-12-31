use super::BlockType::*;
use super::*;
use std::fmt::Write;

fn markdown(source: &str) -> Vec<Block> {
    parse(source, false, false, &ViewState::default())
        .unwrap()
        .blocks
}

fn forum(source: &str) -> Vec<Block> {
    parse(source, true, false, &ViewState::default())
        .unwrap()
        .blocks
}

fn of_kind(blocks: &[Block], kind: BlockType) -> impl Iterator<Item = &Block> {
    blocks.iter().filter(move |block| block.kind_type() == kind)
}

#[track_caller]
fn first(blocks: &[Block], kind: BlockType) -> &Block {
    of_kind(blocks, kind).next().unwrap()
}

fn kinds(blocks: &[Block]) -> Vec<BlockType> {
    blocks.iter().map(Block::kind_type).collect()
}

fn has_text(blocks: &[Block], text: &str) -> bool {
    blocks.iter().any(|block| block.text.contains(text))
}

#[test]
fn common_markdown_and_safe_raw_html_keep_their_content() {
    let blocks = markdown(
        "# 标题\n\n正文 **粗体**、*斜体*、~~删除~~、`代码` 与 [链接](https://example.org)\n\n<script>alert(1)</script>\n\n- [x] 完成\n- [ ] 未完成\n\n| 左 | 右 |\n| --- | ---: |\n| A | B |",
    );
    let heading = first(&blocks, Heading);
    assert_eq!(heading.text, "标题");
    assert_eq!(heading.styled, "__标题__");
    assert!(has_text(&blocks, "<script>"));
    assert!(has_text(&blocks, "☑"));
    assert!(
        blocks
            .iter()
            .any(|block| block.marker == "☑" && !block.styled.contains("☑"))
    );
    let table = first(&blocks, Table).table().unwrap();
    assert_eq!(table.columns, 2);
    assert_eq!(table.cells.len(), 4);
    assert!(table.cells[0].header && table.cells[1].header);
    assert_eq!(table.cells[1].alignment, 2);
    assert!(!table.cells[2].header);
    assert_eq!(table.cells[2].styled, "A");
    assert!(
        blocks
            .iter()
            .all(|block| !block.styled.contains("<script>"))
    );
}

#[test]
fn blocks_keep_absolute_source_ranges_and_raw_table_cells() {
    let source =
        "# 标题\n\n| **A** | B |\n| --- | ---: |\n| x\\|y | Z |\n\n::: details 更多\n内文\n:::\n";
    let blocks = forum(source);
    let heading = first(&blocks, Heading);
    assert_eq!((heading.source_start, heading.source_end), (0, 9));
    assert_eq!(heading.raw, "# 标题\n");
    let table = first(&blocks, Table);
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
fn table_cells_keep_their_first_link_and_image_targets() {
    let blocks = markdown(
        "| 名称 | 资源 |\n| --- | --- |\n| 文档 | [打开](https://example.org/a?b=1) |\n| A | ![替代](images/a.png) ![忽略](images/b.png) |\n",
    );
    let cells = &first(&blocks, Table).table().unwrap().cells;
    assert_eq!(cells[2].link, "");
    assert_eq!(cells[3].link, "https://example.org/a?b=1");
    assert_eq!(cells[5].image_source, "images/a.png");
    assert_eq!(cells[5].styled, "替代&#32;忽略");

    let paragraph = markdown("查看 [文档](https://example.org/docs)");
    assert_eq!(paragraph[0].link, "https://example.org/docs");
}

#[test]
fn quote_soft_breaks_and_task_ranges_keep_their_source() {
    let quoted = markdown("> 内容\n> 1123\n");
    assert_eq!(quoted[0].text, "内容\n1123");
    assert_eq!(quoted[0].styled, "内容\n1123");

    let source = "- [ ] 未完成\n";
    let task = markdown(source);
    assert_eq!(task[0].marker, "☐");
    assert_eq!(task[0].raw, "未完成");
    assert_eq!(
        &source[task[0].source_start..task[0].source_end],
        task[0].raw
    );
    let range = task[0].task_range.as_ref().unwrap();
    assert_eq!(&source[range.start..range.end], "[ ]");
}

#[test]
fn nested_task_lists_keep_each_item_marker_and_editable_range() {
    let source = "- [ ] 父项\n  - [x] 子项\n- [ ] 兄弟\n";
    let blocks = markdown(source);
    assert_eq!(kinds(&blocks), [List, List, List]);
    assert_eq!(
        blocks
            .iter()
            .map(|block| (block.marker.as_str(), block.indent, block.raw.as_str()))
            .collect::<Vec<_>>(),
        [("☐", 1, "父项"), ("☑", 2, "子项"), ("☐", 1, "兄弟")]
    );
    for (block, marker) in blocks.iter().zip(["[ ]", "[x]", "[ ]"]) {
        let range = block.task_range.as_ref().unwrap();
        assert_eq!(&source[range.start..range.end], marker);
        assert_eq!(&source[block.source_start..block.source_end], block.raw);
    }
    assert_eq!(blocks[1].text, "☑ 子项");
    assert_eq!(blocks[1].level, 1);
    assert_eq!(blocks[1].styled, "子项");
}

#[test]
fn loose_and_formatted_task_lists_separate_marker_and_content_ranges() {
    let source = "- [ ] **粗体** 与 [链接](https://example.org)\n";
    let blocks = markdown(source);
    assert_eq!(blocks[0].marker, "☐");
    assert_eq!(blocks[0].raw, "**粗体** 与 [链接](https://example.org)");
    assert_eq!(
        &source[blocks[0].source_start..blocks[0].source_end],
        blocks[0].raw
    );
    let range = blocks[0].task_range.as_ref().unwrap();
    assert_eq!(&source[range.start..range.end], "[ ]");

    let loose = "- [ ] 父项\n\n  - [x] 子项\n";
    let blocks = markdown(loose);
    assert_eq!(blocks.len(), 2);
    assert_eq!(blocks[0].marker, "☐");
    assert_eq!(blocks[0].raw, "父项\n");
    assert_eq!(blocks[1].marker, "☑");
    assert_eq!(blocks[1].indent, 2);
    assert_eq!(blocks[1].raw, "子项");
    assert_eq!(
        &loose[blocks[0].task_range.as_ref().unwrap().start
            ..blocks[0].task_range.as_ref().unwrap().end],
        "[ ]"
    );
    assert_eq!(
        &loose[blocks[1].task_range.as_ref().unwrap().start
            ..blocks[1].task_range.as_ref().unwrap().end],
        "[x]"
    );

    let ordered = "1. 父项\n   - [x] 子项\n";
    let blocks = markdown(ordered);
    assert_eq!(blocks.len(), 2);
    assert_eq!(blocks[0].marker, "1.");
    assert_eq!(blocks[0].raw, "父项");
    assert_eq!(blocks[1].marker, "☑");
    assert_eq!(blocks[1].indent, 2);
    assert_eq!(blocks[1].raw, "子项");
}

#[test]
fn basic_html_renders_as_native_markdown_blocks_without_executing_scripts() {
    let source = "<h1>标题</h1>\n\n<div align=\"center\">居中</div>\n\n<img src=\"images/a.ico\" alt=\"图标\" width=\"\">\n\n<div align=\"center\"><img src='images/b.png' alt='居中图' style='width: 120px; height: auto; max-width: 100%'></div>\n\n<script>alert(1)</script>";
    let blocks = markdown(source);
    assert!(blocks.iter().all(|block| {
        block.source_start <= block.source_end
            && block.source_end <= source.len()
            && block.raw == source[block.source_start..block.source_end]
    }));
    let start = &blocks[0];
    assert!(blocks.iter().any(|block| {
        (block.source_start, block.source_end) != (start.source_start, start.source_end)
    }));
    let heading = first(&blocks, Heading);
    assert_eq!(heading.text, "标题");
    assert_eq!(heading.level, 1);
    assert_eq!(heading.align, 0);
    let centered = of_kind(&blocks, Body)
        .find(|block| block.text == "居中")
        .unwrap();
    assert_eq!(centered.align, 1);
    let mut images = of_kind(&blocks, Image);
    let image = images.next().unwrap();
    assert_eq!(image.source(), "images/a.ico");
    assert_eq!(image.text, "图标");
    assert_eq!(image.image().unwrap().width_request, 0);
    let centered_image = images.next().unwrap();
    assert_eq!(centered_image.source(), "images/b.png");
    assert_eq!(centered_image.align, 1);
    assert_eq!(centered_image.text, "居中图");
    let size = centered_image.image().unwrap();
    assert_eq!(size.width_request, 120);
    assert_eq!(size.height_request, 0);
    assert_eq!(size.max_width_percent, 100);
    let script = blocks
        .iter()
        .find(|block| block.text.contains("<script>"))
        .unwrap();
    assert_eq!(script.kind_type(), Body);
    assert!(script.styled.contains("alert"));
}

#[test]
fn inline_html_uses_native_styles_links_breaks_and_images() {
    let source = "前 <b>粗体</b>、<strong>强调</strong>、<i>斜体</i>、<em>重点</em>、<u>下划线</u>、<s>删除</s>、<del>旧值</del>、<code>x()</code>、<a href=\"https://example.org/a?b=1&amp;c=2\">链接</a><br>换行 <span>普通</span><img src=\"images/c.png\" alt=\"行内图\" width=\"96\" style=\"max-width: 100%\">";
    let blocks = markdown(source);
    let block = first(&blocks, Body);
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
    let image = first(&blocks, Image);
    assert_eq!(image.source(), "images/c.png");
    assert_eq!(image.text, "行内图");
    assert_eq!(image.image().unwrap().width_request, 96);
    assert_eq!(image.image().unwrap().max_width_percent, 100);
}

#[test]
fn html_headings_lists_quotes_code_rules_and_details_map_to_native_blocks() {
    let source = "<h2 align=\"right\">标题</h2><blockquote>引用 <b>重点</b></blockquote><ul><li>甲</li><li>乙</li></ul><ol start=\"3\"><li>丙</li></ol><pre>fn main() {}</pre><hr><details open><summary>更多</summary><p align=\"center\">正文</p></details><details><summary>默认折叠</summary><p>隐藏内容</p></details>";
    let blocks = markdown(source);
    let heading = first(&blocks, Heading);
    assert_eq!(
        (heading.level, heading.align, heading.text.as_str()),
        (2, 2, "标题")
    );
    let quote = first(&blocks, Quote);
    assert_eq!(quote.quote, 1);
    assert!(quote.styled.contains("**重点**"));
    let lists = of_kind(&blocks, List).collect::<Vec<_>>();
    assert_eq!(lists.len(), 3);
    assert_eq!(lists[0].marker, "•");
    assert_eq!(lists[2].marker, "3.");
    assert!(of_kind(&blocks, Code).any(|block| block.text == "fn main() {}"));
    assert!(of_kind(&blocks, Rule).next().is_some());
    let details = of_kind(&blocks, Details).collect::<Vec<_>>();
    assert_eq!(details.len(), 2);
    assert!(details[0].selected);
    assert!(!details[1].selected);
    assert!(
        blocks
            .iter()
            .any(|block| block.text == "正文" && block.align == 1)
    );
    assert!(!has_text(&blocks, "隐藏内容"));
    let mut state = ViewState::default();
    state.collapsed.insert(details[1].control, false);
    let expanded = parse(source, false, false, &state).unwrap().blocks;
    assert!(has_text(&expanded, "隐藏内容"));
}

#[test]
fn html_images_keep_center_and_width_across_remote_sources_and_container_blank_lines() {
    let source = "<img src=\"https://images.invalid/one.png\" align=\"center\" width=\"100\">\n\n<div align=\"center\">\n\n<img src=\"https://images.invalid/two.png\" width=\"50\">\n\n</div>\n\n<details open>\n<summary>更多</summary>\n\n<p align=\"center\">正文</p>\n\n</details>";
    let blocks = markdown(source);
    let images = of_kind(&blocks, Image).collect::<Vec<_>>();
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
    assert!(!has_text(&blocks, "<div") && !has_text(&blocks, "</div>"));
    let details = first(&blocks, Details);
    assert!(details.selected);
    assert_eq!(details.text, "更多");
    assert!(
        blocks
            .iter()
            .any(|block| block.text == "正文" && block.align == 1)
    );
}

#[test]
fn html_container_keeps_markdown_and_image_order() {
    let source = "<div align=\"center\">\n\n<img src=\"https://images.invalid/logo.png\">\n\n# Casurea Tools\n\n多功能 **重点** 工具箱\n\n[快速开始](#快速开始) · [使用说明](#使用说明)\n\n</div>\n\n<div align=\"center\">\n\n<img src=\"https://images.invalid/body.png\">\n\n\n12\n12\n12\n\n</div>";
    let blocks = markdown(source);
    assert_eq!(kinds(&blocks), [Image, Heading, Body, Body, Image, Body]);
    assert_eq!(blocks[0].source(), "https://images.invalid/logo.png");
    assert_eq!(blocks[1].text, "Casurea Tools");
    assert!(blocks[2].styled.contains("**重点**"));
    assert!(blocks[3].styled.contains("[快速开始](<#快速开始>)"));
    assert_eq!(blocks[4].source(), "https://images.invalid/body.png");
    assert!(blocks[5].text.contains("12\n12\n12"));
    assert!(blocks.iter().all(|block| block.align == 1));
    assert!(!has_text(&blocks, "<div") && !has_text(&blocks, "</div>"));
}

#[test]
fn html_list_items_keep_mixed_image_and_markdown_order() {
    let source = "<ul><li><img src=\"https://images.invalid/first.png\"> **甲**</li><li>乙 <img src=\"https://images.invalid/second.png\"> 丙</li></ul>";
    let blocks = markdown(source);
    assert_eq!(kinds(&blocks), [Image, Body, List, Image, Body]);
    assert_eq!(blocks[0].source(), "https://images.invalid/first.png");
    assert_eq!(blocks[0].marker, "•");
    assert!(blocks[1].styled.contains("**甲**"));
    assert_eq!(blocks[2].text, "• 乙");
    assert_eq!(blocks[3].source(), "https://images.invalid/second.png");
    assert_eq!(blocks[4].text, "丙");
    assert_eq!(blocks.iter().filter(|block| block.marker == "•").count(), 2);
}

#[test]
fn html_blank_line_protection_does_not_change_fenced_code() {
    let source = "```html\n<div align=\"center\">\n\n正文\n\n</div>\n```\n";
    let blocks = markdown(source);
    let code = first(&blocks, Code);
    assert_eq!(code.text, "<div align=\"center\">\n\n正文\n\n</div>");
}

#[test]
fn html_details_renders_nested_markdown_fences_after_blank_lines() {
    let source = "<details>\n<summary>展开完整源码目录</summary>\n\n```text\nfn main() {\n\n}\n```\n\n</details>";
    let collapsed = markdown(source);
    let header = first(&collapsed, Details);
    assert!(!header.selected);
    let mut state = ViewState::default();
    state.collapsed.insert(header.control, false);
    let expanded = parse(source, false, false, &state).unwrap().blocks;
    let details = first(&expanded, Details);
    assert!(details.selected);
    let code = first(&expanded, Code);
    assert_eq!(code.text, "fn main() {\n\n}");
    assert_eq!(code.group, details.group);
    assert!(!has_text(&expanded, "```"));
}

#[test]
fn html_inline_styles_recover_crossed_end_tags_without_leaking_styles() {
    let source = "<b><i><u><s>111</s></u></i></b> <b><i>222</b></i>";
    let blocks = markdown(source);
    let block = first(&blocks, Body);
    assert_eq!(block.text, "111 222");
    assert!(block.styled.contains("***<u>~~111~~</u>***"));
    assert!(block.styled.contains("***222***"));
    assert!(!block.styled.contains("</b>"));
    assert!(!block.styled.contains("</i>"));
}

#[test]
fn html_block_stack_never_skips_an_unclosed_inner_container() {
    let source = "<div align=\"center\">外层<div>内层</div>";
    let blocks = markdown(source);
    let bodies = of_kind(&blocks, Body)
        .map(|block| (block.text.as_str(), block.align))
        .collect::<Vec<_>>();
    assert_eq!(bodies, [("外层", 1), ("内层", 1)]);
    assert!(!has_text(&blocks, "<div") && !has_text(&blocks, "</div>"));
}

#[test]
fn forum_groups_wrap_headers_and_bodies_in_one_container() {
    let source = "> [!NOTE]\n> 提示正文\n\n::: details 更多\n详情正文\n\n- 项\n:::\n";
    let blocks = forum(source);
    for header_kind in [Callout, Details] {
        let header_index = blocks
            .iter()
            .position(|block| block.kind_type() == header_kind)
            .unwrap();
        let header = &blocks[header_index];
        assert_ne!(header.group, 0);
        assert!(header.group_first);
        assert!(!header.group_last);
        let body = &blocks[header_index + 1];
        assert_eq!(body.group, header.group);
        let last = blocks
            .iter()
            .skip(header_index + 1)
            .take_while(|block| block.group == header.group)
            .last()
            .unwrap();
        assert!(last.group_last);
    }
}

#[test]
fn quotes_lists_and_fenced_code_keep_their_structure() {
    let blocks =
        markdown("> - 项目\n>   - [x] 子项\n>\n>   ```rust\n>   let value = 1;\n>   ```\n");
    let child = blocks
        .iter()
        .find(|block| block.text.contains("子项"))
        .unwrap();
    assert_eq!(child.kind_type(), Quote);
    assert_eq!(child.quote, 1);
    assert_eq!(child.indent, 2);
    assert_eq!(child.marker, "☑");
    let code = first(&blocks, Code);
    assert_eq!(code.quote, 1);
    assert_eq!(code.indent, 1);
    assert_eq!(code.language(), "rust");
}

#[test]
fn tight_list_styles_and_linked_images_keep_their_markers() {
    let blocks = markdown(
        "- **粗体** 与 [链接](https://example.org)\n- [![替代](source.png)](https://example.org/image)\n",
    );
    assert_eq!(kinds(&blocks), [List, Image]);
    let text = &blocks[0];
    assert_eq!(text.marker, "•");
    assert!(text.styled.contains("**粗体**"));
    assert!(text.styled.contains("[链接](<https://example.org>)"));
    let image = &blocks[1];
    assert_eq!(image.marker, "•");
    assert_eq!(image.text, "替代");
    assert_eq!(image.source(), "source.png");
    assert_eq!(image.anchor, "https://example.org/image");
}

#[test]
fn bare_http_and_www_links_become_clickable_without_consuming_punctuation() {
    let blocks = markdown("访问 https://example.org/a，以及 www.example.org。");
    assert_eq!(blocks.len(), 1);
    assert_eq!(
        blocks[0].text,
        "访问 https://example.org/a，以及 www.example.org。"
    );
    assert!(
        blocks[0]
            .styled
            .contains("[https&#58;&#47;&#47;example&#46;org&#47;a](<https://example.org/a>)，以及")
    );
    assert!(
        blocks[0]
            .styled
            .contains("[www&#46;example&#46;org](<https://www.example.org>)。")
    );
}

#[test]
fn empty_items_and_empty_parents_keep_their_markers() {
    let blocks = markdown("-\n- [ ]\n-\n  - 子项\n");
    assert_eq!(kinds(&blocks), [List, List, List, List]);
    assert_eq!(
        blocks
            .iter()
            .map(|block| block.marker.as_str())
            .collect::<Vec<_>>(),
        ["•", "☐", "•", "•"]
    );
    assert_eq!(blocks[2].indent, 1);
    assert_eq!(blocks[3].indent, 2);
    assert_eq!(blocks[3].text, "• 子项");
}

#[test]
fn forum_switch_controls_callouts_details_and_tabs() {
    let source = "> [!WARNING]- 注意\n> 内容\n\n:::: tabs\n::: tab-item 甲\nA\n:::\n::: tab-item 乙\nB\n:::\n::::\n\n::: details 更多\nC\n:::\n";
    let off = markdown(source);
    assert!(
        !kinds(&off)
            .iter()
            .any(|kind| [Callout, Details, Tab].contains(kind))
    );
    let on = forum(source);
    assert_eq!(
        kinds(&on)
            .iter()
            .filter(|kind| [Callout, Details, Tab].contains(kind))
            .count(),
        3
    );
    let tabs = first(&on, Tab).tabs();
    assert_eq!(tabs.len(), 2);
    assert!(tabs[0].selected);
    assert!(!tabs[1].selected);
    assert!(!has_text(&on, "内容"));
    assert!(has_text(&on, "A"));
    assert!(!has_text(&on, "B"));
}

#[test]
fn same_fence_details_close_in_stack_order() {
    let blocks = forum("::: details 外层\n外层正文\n::: details 内层\n内层正文\n:::\n:::\n");
    let details = of_kind(&blocks, Details).collect::<Vec<_>>();
    assert_eq!(details.len(), 2);
    assert!(details.iter().all(|block| block.selected));
    assert!(has_text(&blocks, "内层正文"));
}

#[test]
fn details_remember_their_collapsed_state_without_losing_the_body() {
    let source = "::: details 更多\n正文\n:::\n";
    let mut state = ViewState::default();
    state.collapsed.insert(0, true);
    let collapsed = parse(source, true, false, &state).unwrap().blocks;
    assert_eq!(collapsed.len(), 1);
    let header = &collapsed[0];
    assert_eq!(header.kind_type(), Details);
    assert!(!header.selected);
    assert_ne!(header.group, 0);
    assert!(header.group_first && header.group_last);

    state.collapsed.insert(0, false);
    let expanded = parse(source, true, false, &state).unwrap().blocks;
    assert!(expanded[0].selected);
    assert!(has_text(&expanded, "正文"));
}

#[test]
fn callout_markers_inside_fences_stay_in_code() {
    let blocks = forum("```md\n> [!NOTE]\n> 示例正文\n```\n\n> [!NOTE]\n> 真正提示\n");
    assert_eq!(of_kind(&blocks, Callout).count(), 1);
    let code = first(&blocks, Code);
    assert!(code.text.contains("> [!NOTE]"));
    assert!(has_text(&blocks, "真正提示"));
}

#[test]
fn callout_without_a_body_does_not_read_past_the_source() {
    let blocks = forum("> [!NOTE]");
    assert_eq!(kinds(&blocks), [Callout]);
    assert_eq!(blocks[0].level, 0);
}

#[test]
fn an_invalid_remembered_tab_falls_back_to_the_first_item() {
    let mut state = ViewState::default();
    state.tabs.insert(0, 99);
    let blocks = parse(
        ":::: tabs\n::: tab-item 甲\n甲正文\n:::\n::: tab-item 乙\n乙正文\n:::\n::::\n",
        true,
        false,
        &state,
    )
    .unwrap()
    .blocks;
    let tabs = of_kind(&blocks, Tab).collect::<Vec<_>>();
    assert_eq!(tabs.len(), 1);
    assert_eq!(tabs[0].tabs().len(), 2);
    assert!(tabs[0].tabs()[0].selected);
    assert!(!tabs[0].tabs()[1].selected);
    assert!(has_text(&blocks, "甲正文"));
    assert!(!has_text(&blocks, "乙正文"));
}

#[track_caller]
fn assert_tabs(blocks: &[Block], expected: &[usize]) {
    let sizes = of_kind(blocks, Tab)
        .map(|block| block.tabs().len())
        .collect::<Vec<_>>();
    assert_eq!(sizes, expected);
    assert!(of_kind(blocks, Warning).next().is_none());
}

#[test]
fn container_closures_follow_the_nearest_exact_fence() {
    let source = ":::::: tabs\n::::: tab-item 外层\n外层\n\n:::: tabs\n::: tab-item 内层甲\nA\n:::\n::: tab-item 内层乙\nB\n:::\n::::\n:::::\n::::: tab-item 外层二\nC\n:::::\n::::::\n";
    let blocks = forum(source);
    assert_tabs(&blocks, &[2, 2]);
    assert!(has_text(&blocks, "A"));
    assert!(!has_text(&blocks, "C"));

    let mut state = ViewState::default();
    state.tabs.insert(0, 1);
    let second = parse(source, true, false, &state).unwrap().blocks;
    assert!(has_text(&second, "C"));
    assert!(!has_text(&second, "A"));
}

fn insert_tabs(source: &str, selection: &str) -> (String, TabsInsertion) {
    let start = source.find(selection).unwrap();
    let end = start + selection.len();
    let snippet = ":::: tabs\n::: tab-item 新甲\n新内容\n:::\n::: tab-item 新乙\n新内容\n:::\n::::";
    let insertion = tabs_insertion(source, start, end, snippet).expect("应当扩展外层 Tabs");
    let mut result = source.to_owned();
    result.replace_range(insertion.start..insertion.end, &insertion.text);
    assert_eq!(&result[insertion.anchor..insertion.cursor], snippet);
    (result, insertion)
}

#[test]
fn inserting_tabs_inside_written_tabs_expands_outer_fences() {
    let source = ":::: tabs\n::: tab-item 外层\n插入点\n:::\n::::\n";
    let (result, insertion) = insert_tabs(source, "插入点");
    assert_eq!(
        result,
        ":::::: tabs\n::::: tab-item 外层\n:::: tabs\n::: tab-item 新甲\n新内容\n:::\n::: tab-item 新乙\n新内容\n:::\n::::\n:::::\n::::::\n"
    );
    assert_eq!(insertion.start, 0);
    assert_eq!(insertion.end, source.trim_end().len());
    let blocks = forum(&result);
    assert_tabs(&blocks, &[1, 2]);
    assert!(has_text(&blocks, "新内容"));
}

#[test]
fn inserting_tabs_synchronizes_sibling_tab_item_fences() {
    let source =
        ":::: tabs\n::: tab-item 新甲\n插入点\n:::\n::: tab-item 新乙\n第二正文\n:::\n::::\n";
    let (result, _) = insert_tabs(source, "插入点");
    assert_eq!(
        result,
        ":::::: tabs\n::::: tab-item 新甲\n:::: tabs\n::: tab-item 新甲\n新内容\n:::\n::: tab-item 新乙\n新内容\n:::\n::::\n:::::\n::::: tab-item 新乙\n第二正文\n:::::\n::::::\n"
    );
    let blocks = forum(&result);
    assert_tabs(&blocks, &[2, 2]);
    assert_eq!(
        first(&blocks, Tab)
            .tabs()
            .iter()
            .map(|item| item.title.as_str())
            .collect::<Vec<_>>(),
        ["新甲", "新乙"]
    );
}

#[test]
fn inserting_tabs_accumulates_colons_across_existing_nested_tabs() {
    let source = ":::::: tabs\n::::: tab-item 外层\n外层\n\n:::: tabs\n::: tab-item 内层\n插入点\n:::\n::::\n:::::\n::::::\n";
    let (result, _) = insert_tabs(source, "插入点");
    assert!(result.starts_with(":::::::: tabs\n::::::: tab-item 外层\n"));
    assert!(result.contains("\n:::::: tabs\n::::: tab-item 内层\n"));
    assert!(result.ends_with("\n:::::\n::::::\n:::::::\n::::::::\n"));
    assert_tabs(&forum(&result), &[1, 1, 2]);
}

#[test]
fn inserting_tabs_inside_details_expands_every_enclosing_fence() {
    let source = ":::: tabs\n::: tab-item 外层\n::: details 更多\n插入点\n:::\n:::\n::::\n";
    let (result, _) = insert_tabs(source, "插入点");
    assert!(
        result.starts_with(":::::: tabs\n::::: tab-item 外层\n::::: details 更多\n:::: tabs\n")
    );
    assert!(result.ends_with("\n::::\n:::::\n:::::\n::::::\n"));
    let blocks = forum(&result);
    assert_tabs(&blocks, &[1, 2]);
    assert_eq!(of_kind(&blocks, Details).count(), 1);
}

#[test]
fn inserting_tabs_preserves_crlf_and_replaces_selection() {
    let source = ":::: tabs\r\n::: tab-item 外层\r\n旧文本\r\n:::\r\n::::\r\n";
    let (result, insertion) = insert_tabs(source, "旧文本");
    assert!(result.starts_with(":::::: tabs\r\n::::: tab-item 外层\r\n:::: tabs\n"));
    assert!(result.ends_with("\n::::\r\n:::::\r\n::::::\r\n"));
    assert!(!result.contains("旧文本"));
    assert_eq!(
        insertion.anchor,
        ":::::: tabs\r\n::::: tab-item 外层\r\n".len()
    );
    assert!(of_kind(&forum(&result), Warning).next().is_none());
}

#[test]
fn inserting_tabs_skips_expansion_outside_valid_content_contexts() {
    let snippet = ":::: tabs\n::: tab-item 新\n内容\n:::\n::::";
    for source in [
        "插入点",
        ":::: tabs\n::: tab-item 外层\n```\n插入点\n```\n:::\n::::\n",
        ":::: tabs\n插入点\n::::\n",
    ] {
        let offset = source.find("插入点").unwrap();
        assert!(
            tabs_insertion(source, offset, offset, snippet).is_none(),
            "{source}"
        );
    }

    let on_fence = ":::: tabs\n::: tab-item 外层\n:::\n::::\n";
    assert!(tabs_insertion(on_fence, 0, 0, snippet).is_none());
}

#[test]
fn short_or_malformed_fences_remain_readable() {
    let source = ":: tab-item 不识别\n后续正文\n\n::: tabs\n仍然保留\n";
    let blocks = forum(source);
    assert!(has_text(&blocks, ":: tab-item 不识别"));
    assert!(has_text(&blocks, "::: tabs"));
    assert!(has_text(&blocks, "仍然保留"));
    assert!(of_kind(&blocks, Warning).next().is_none());
}

#[test]
fn unclosed_valid_containers_keep_their_body_and_report_the_position() {
    let blocks = forum("::: details 更多\n正文");
    assert!(has_text(&blocks, "更多"));
    assert!(has_text(&blocks, "正文"));
    assert!(blocks.iter().any(|block| {
        block.kind_type() == Warning
            && block.text == "markdown.unclosed"
            && block.control == 0
            && block.source() == "1"
            && block.raw == "::: details 更多"
            && "::: details 更多\n正文"[block.source_start..block.source_end] == block.raw
    }));
}

#[test]
fn table_cells_are_bounded() {
    let source = String::from("| 列 |\n| --- |\n") + &"| 值 |\n".repeat(MAX_TABLE_CELLS);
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
    let off = markdown(source);
    assert!(of_kind(&off, Ansi).next().is_none());
    let on = parse(source, false, true, &ViewState::default())
        .unwrap()
        .blocks;
    let ansi = of_kind(&on, Ansi).collect::<Vec<_>>();
    assert_eq!(ansi.len(), 1);
    let span = &ansi[0].ansi()[0];
    assert!(span.bold);
    assert_eq!(span.foreground, Some([205, 49, 49]));
    assert!(of_kind(&on, Code).any(|block| block.text.contains("\\x1b[31m不解析")));
}

#[test]
fn block_type_ids_keep_the_interface_order() {
    let ids = [
        Body,
        Heading,
        Code,
        Quote,
        List,
        Rule,
        Table,
        Callout,
        Details,
        Tab,
        Image,
        Warning,
        Ansi,
        ImageBlocked,
        ImageError,
    ]
    .map(BlockType::id);
    assert_eq!(ids, [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14]);
}

#[test]
fn image_state_changes_keep_the_source_and_size_request() {
    let source = "<img src=\"https://example.org/a.png\" width=\"120\">";
    let blocks = markdown(source);
    let mut blocked = blocks[0].clone();
    blocked.set_image_blocked("https://blocked.example/b.png".to_owned());
    assert_eq!(blocked.kind_type(), ImageBlocked);
    assert_eq!(blocked.source(), "https://blocked.example/b.png");
    assert_eq!(blocked.image().unwrap().width_request, 120);

    let mut failed = blocks[0].clone();
    failed.set_image_error("markdown.image_decode");
    assert_eq!(failed.kind_type(), ImageError);
    assert_eq!(failed.source(), "https://example.org/a.png");
    assert_eq!(failed.image().unwrap().width_request, 120);
    assert_eq!(failed.text, "markdown.image_decode");
}
