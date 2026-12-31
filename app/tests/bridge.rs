use nsh_base::rich_editor::model::{Node, Slice};
use nsh_base::rich_editor::state::{EditorState, EditorStateConfig};
use toolbook_app::bridge::{RAW, block_is_tool, plugins, schema, to_editor_json, to_markdown};
use toolbook_core::doc::Document;

fn examples() -> Vec<String> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples");
    std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "md"))
        .map(|e| std::fs::read_to_string(e.path()).unwrap())
        .collect()
}

#[test]
fn roundtrip_examples_through_editor() {
    let schema = schema();
    for src in examples() {
        let doc = Document::parse(&src);
        let node = schema
            .node_from_json(&to_editor_json(&doc, &schema))
            .unwrap();
        let md = to_markdown(doc.front_matter.as_deref(), &node);
        let back = Document::parse(&md);
        assert_eq!(back.is_toolbook, doc.is_toolbook);
        let a: Vec<_> = doc
            .blocks()
            .map(|(_, b)| (b.info.clone(), b.content.clone()))
            .collect();
        let b: Vec<_> = back
            .blocks()
            .map(|(_, b)| (b.info.clone(), b.content.clone()))
            .collect();
        assert_eq!(a, b, "{md}");
        assert_eq!(back.description(), doc.description());
        // Written once more, it stays the same.
        let node2 = schema
            .node_from_json(&to_editor_json(&back, &schema))
            .unwrap();
        assert_eq!(to_markdown(back.front_matter.as_deref(), &node2), md);
    }
}

#[test]
fn plain_markdown_keeps_code_blocks_static() {
    let schema = schema();
    let doc = Document::parse("# T\n\n```json\n{}\n```\n");
    let json = to_editor_json(&doc, &schema);
    let lang = json["content"][1]["attrs"]["language"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(lang, "json");
    assert!(!block_is_tool(&lang, false));
    assert!(block_is_tool(&lang, true));
    assert!(block_is_tool("json name=x", false));
}

const MIXED: &str = "---\ntoolbook: 1\n---\n\n# 标题\n\n普通段落。\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n<div>html</div>\n\nfoot[^1]\n\n[^1]: note\n\n```base64 name=b\nSGk=\n```\n\n- 列表一\n- 列表二\n";

#[test]
fn unsupported_markdown_is_kept_verbatim() {
    let schema = schema();
    let doc = Document::parse(MIXED);
    let node = schema
        .node_from_json(&to_editor_json(&doc, &schema))
        .unwrap();
    let md = to_markdown(doc.front_matter.as_deref(), &node);
    for part in [
        "| a | b |\n|---|---|\n| 1 | 2 |",
        "<div>html</div>",
        "foot[^1]",
        "[^1]: note",
        "# 标题",
        "普通段落。",
        "- 列表一\n- 列表二",
    ] {
        assert!(md.contains(part), "lost {part:?} in:\n{md}");
    }
    assert!(md.contains("```base64 name=b\nSGk=\n```"));
}

#[test]
fn new_note_template_roundtrips() {
    let src = include_str!("../src/new_note.md").replace("{{name}}", "新笔记");
    let schema = schema();
    let doc = Document::parse(&src);
    let node = schema
        .node_from_json(&to_editor_json(&doc, &schema))
        .unwrap();
    let md = to_markdown(doc.front_matter.as_deref(), &node);
    assert_eq!(md.trim(), src.trim(), "a new note must save back as it was");
}

/// Info strings nsh's own writer escapes (spaces, `&`, `\\`), one of them
/// with a fence in its text.
const SETTINGS: &str = "```pick name=p input=$a path=a.b\n{}\n```\n\n````js name=j a=x&y b=\\d\n```\n1\n````\n\n尾段\n";

#[test]
fn settings_are_saved_and_copied_as_they_are() {
    let schema = schema();
    let doc = Document::parse(SETTINGS);
    let node = schema
        .node_from_json(&to_editor_json(&doc, &schema))
        .unwrap();
    assert_eq!(to_markdown(None, &node), SETTINGS);

    assert_eq!(copied(&node), SETTINGS.trim());
}

/// What copying the whole of `node` puts on the clipboard.
fn copied(node: &Node) -> String {
    let state = EditorState::create(EditorStateConfig::new(schema()).doc(node.clone())).unwrap();
    let slice = plugins()
        .iter()
        .fold(Slice::new(node.content().clone(), 0, 0), |s, p| {
            p.transform_copied(&state, s)
        });
    plugins()
        .iter()
        .find_map(|p| p.clipboard_text_serializer(&state, &slice))
        .unwrap()
        .trim()
        .to_owned()
}

#[test]
fn lists_with_blank_lines_keep_their_markers() {
    let schema = schema();
    for src in ["- a\n\n- b\n\n- c\n", "1. a\n\n2. b\n"] {
        let node = schema
            .node_from_json(&to_editor_json(&Document::parse(src), &schema))
            .unwrap();
        assert_eq!(to_markdown(None, &node), src);
        assert_eq!(copied(&node), src.trim());
    }
}

#[test]
fn a_quoted_secret_is_written_without_its_value() {
    let node = schema()
        .node_from_json(&serde_json::json!({"type": "doc", "content": [
            {"type": "blockquote", "content": [
                {"type": "codeBlock", "attrs": {"language": "secret name=k"},
                 "content": [{"type": "text", "text": "abc"}]}
            ]}
        ]}))
        .unwrap();
    for text in [to_markdown(None, &node), copied(&node)] {
        assert!(text.contains("```secret name=k\n"), "{text}");
        assert!(!text.contains("abc"), "{text}");
    }
}

#[test]
fn a_language_with_a_line_break_stays_on_the_fence_line() {
    let node = schema()
        .node_from_json(&serde_json::json!({"type": "doc", "content": [
            {"type": "codeBlock", "attrs": {"language": "a\nb"},
             "content": [{"type": "text", "text": "hello"}]}
        ]}))
        .unwrap();
    assert_eq!(to_markdown(None, &node), "```a&#10;b\nhello\n```\n");
}

#[test]
fn escaped_code_languages_in_prose_are_kept() {
    let schema = schema();
    let src = "- 项\n\n  ```a&#32;b\n  x\n  ```\n";
    let doc = Document::parse(src);
    let node = schema
        .node_from_json(&to_editor_json(&doc, &schema))
        .unwrap();
    assert_eq!(to_markdown(None, &node).trim(), src.trim());
}

#[test]
fn images_in_text_stay_rich_text() {
    let schema = schema();
    for src in [
        "点击 ![图标](a.png) 按钮\n",
        "[![build](b.svg)](https://ci.example)\n",
        "![单独一张](c.png)\n",
    ] {
        let json = to_editor_json(&Document::parse(src), &schema);
        assert_ne!(json["content"][0]["attrs"]["language"], RAW, "{src}");
        let node = schema.node_from_json(&json).unwrap();
        assert_eq!(to_markdown(None, &node), src);
    }
}

/// `src` opened in the editor and saved.
fn saved(src: &str) -> String {
    let schema = schema();
    let doc = Document::parse(src);
    let node = schema
        .node_from_json(&to_editor_json(&doc, &schema))
        .unwrap();
    to_markdown(doc.front_matter.as_deref(), &node)
}

#[test]
fn settings_with_a_backtick_keep_their_tilde_fence() {
    for src in [
        "~~~js name=j a=`x`\n1\n~~~\n\n尾段\n",
        // Longer than the tildes in its text; backticks there do not count.
        "~~~~js name=j a=`x`\n~~~\n````\n1\n~~~~\n\n尾段\n",
        // A setting that itself starts with the fence's character.
        "~~~ ~x` name=j\n1\n~~~\n\n尾段\n",
        // Empty: the blocks after it stay outside.
        "~~~js name=j a=`x`\n~~~\n\n```hash name=h\nabc\n```\n\n尾段\n",
        "~~~secret name=k hint=`x`\n~~~\n\n尾段\n",
    ] {
        assert_eq!(saved(src), src);
    }
}

#[test]
fn settings_with_a_backtick_keep_their_fence_in_a_quote() {
    let node = schema()
        .node_from_json(&serde_json::json!({"type": "doc", "content": [
            {"type": "blockquote", "content": [
                {"type": "codeBlock", "attrs": {"language": "js name=a x=`1`"},
                 "content": [{"type": "text", "text": "```\n~~~"}]},
                {"type": "codeBlock", "attrs": {"language": "js name=b"},
                 "content": [{"type": "text", "text": "2"}]}
            ]}
        ]}))
        .unwrap();
    let want = "> ~~~~js name=a x=`1`\n> ```\n> ~~~\n> ~~~~\n>\n> ```js name=b\n> 2\n> ```";
    assert_eq!(to_markdown(None, &node).trim(), want);
    assert_eq!(copied(&node), want);
}

#[test]
fn what_continues_a_list_item_keeps_its_indent() {
    for src in [
        "- a\n\n  续段\n\n尾段\n",
        "- a\n\n  续段\n\n  再续\n\n- b\n\n  续段\n",
        "- a\n- b\n\n  - 子项\n",
        "10. a\n\n    续段\n",
        "说明：\n- a\n\n  续段\n",
        "- a\n\n    四个空格\n",
        "- [ ] 任务\n\n  续段\n",
        "- ```js\n  a\n\n\n  b\n  ```\n",
        // Deep enough for the list, not a paragraph of its own.
        "1. a\n\n   > 引用\n",
        // Tabs count from the column they stand at.
        "-\ta\n\n\t续段\n",
        // Another item, less deep, opens in what continues the first.
        "10. a\n\n    续\n- b\n\n  续b\n",
    ] {
        assert_eq!(saved(src), src);
    }
}

#[test]
fn items_of_an_indented_list_stay_on_one_level() {
    assert_eq!(
        saved("  - a\n\n  - b\n\n    续\n\n  - c\n\n      四格\n"),
        "- a\n\n- b\n\n  续\n\n- c\n\n    四格\n"
    );
}

#[test]
fn an_indented_block_after_an_indented_list_stays_outside() {
    for src in [
        "  1. a\n\n    code\n",
        "  - a\n\n  - b\n\n   <div>x</div>\n",
        "  -\ta\n\n    - b\n",
    ] {
        assert_eq!(saved(src), src);
    }
}

#[test]
fn a_paragraph_after_a_rule_or_code_is_not_a_list_item() {
    for src in ["- - -\n\n  段落\n", "```\n- x\n```\n\n  段落\n"] {
        let json = to_editor_json(&Document::parse(src), &schema());
        assert_eq!(json["content"][1]["type"], "paragraph", "{json}");
    }
}

#[test]
fn a_continued_list_item_is_shown_as_rich_text() {
    let json = to_editor_json(&Document::parse("- a\n\n  续段\n"), &schema());
    assert_eq!(json["content"][0]["type"], "bulletList", "{json}");
    assert_eq!(json["content"].as_array().unwrap().len(), 1, "{json}");
    // Not deep enough for the item: a paragraph after the list, as before.
    let json = to_editor_json(&Document::parse("- a\n\n 段落\n"), &schema());
    assert_eq!(json["content"][1]["type"], "paragraph", "{json}");
}

#[test]
fn code_in_a_list_is_not_taken_for_a_step() {
    // The note's steps are its own blocks; one more would shift the results.
    let src = "---\ntoolbook: 1\n---\n\n10. a\n\n    ```json\n    {}\n    ```\n";
    let doc = Document::parse(src);
    assert_eq!(doc.blocks().count(), 0);
    let json = to_editor_json(&doc, &schema());
    assert_eq!(json["content"][0]["attrs"]["language"], RAW, "{json}");
    assert_eq!(saved(src), src);
}

#[test]
fn a_secret_kept_as_original_text_is_copied_without_its_value() {
    let schema = schema();
    for (src, want) in [
        (
            "> ```secret name=k\n> abc\n> ```\n",
            "> ```secret name=k\n> ```",
        ),
        (
            "- 项\n\n    ```secret name=k\n    abc\n    ```\n",
            "- 项\n\n    ```secret name=k\n    ```",
        ),
        ("```secret\nabc\n```\n", "```secret\n```"),
        (
            "-\t项\n\n\t```secret name=k\n\tabc\n\t```\n",
            "-\t项\n\n\t```secret name=k\n\t```",
        ),
        (
            "<details>\n> ```secret name=k\n> abc\n> ```\n</details>\n",
            "<details>\n> ```secret name=k\n> ```\n</details>",
        ),
        ("| a |\n|---|\n| 1 |\n", "| a |\n|---|\n| 1 |"),
    ] {
        let node = schema
            .node_from_json(&to_editor_json(&Document::parse(src), &schema))
            .unwrap();
        assert_eq!(copied(&node), want);
        // The file itself is not touched.
        assert_eq!(to_markdown(None, &node), src);
    }
}

#[test]
fn a_secret_with_a_blank_line_is_copied_without_its_value() {
    let schema = schema();
    for src in [
        "[^1]: ```secret name=k\n    first-value\n\n    second-value\n    ```\n\n尾\n",
        // Not as deep as the list asks for.
        "- ```secret name=k\n first-value\n\n second-value\n ```\n\n尾\n",
    ] {
        let node = schema
            .node_from_json(&to_editor_json(&Document::parse(src), &schema))
            .unwrap();
        assert_eq!(to_markdown(None, &node), src);
        let text = copied(&node);
        assert!(!text.contains("-value"), "{text}");
        assert!(text.contains("尾"), "{text}");
    }
}

#[test]
fn a_list_right_after_a_footnote_keeps_what_continues_it() {
    let src = "[^1]: x\n- item\n\n  para\n";
    assert_eq!(saved(src), src);
}

#[test]
fn text_in_html_that_goes_past_a_blank_line_keeps_its_indent() {
    for src in [
        "<pre>\n\n  - a\n\n</pre>\n",
        "<!--\n\n  - a\n\n  - b\n\n-->\n\n尾\n",
        "<pre>\n\n  text\n\n</pre>\n",
    ] {
        assert_eq!(saved(src), src);
    }
    // No such HTML: the list is one.
    for before in ["<!-- a -->", "<preview>x</preview>", "示例:\n```html\n<pre>\n```"] {
        assert_eq!(saved(&format!("{before}\n\n  - a\n")), format!("{before}\n\n- a\n"));
    }
}
