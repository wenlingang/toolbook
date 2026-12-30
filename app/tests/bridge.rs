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
    let slice = Slice::new(node.content().clone(), 0, 0);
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
