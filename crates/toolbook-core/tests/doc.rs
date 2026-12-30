use toolbook_core::doc::Document;
use toolbook_core::fence::{Attr, PathSeg, parse_info};

const SAMPLE: &str = "---\ntoolbook: 1\n---\n\n# 标题\n\n说明文字。\n\n```text name=header param\nAuthorization: Bearer x.y.z\n```\n\n```jwt-decode name=jwt input=$header\n```\n\n结尾。\n";

#[test]
fn roundtrip_is_byte_identical() {
    let mut samples = vec![
        SAMPLE.to_owned(),
        SAMPLE.replace('\n', "\r\n"),
        "no newline at end ```".to_owned(),
        String::new(),
    ];
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    if let Ok(dir) = std::fs::read_dir(root) {
        for entry in dir.flatten() {
            if entry.path().extension().is_some_and(|e| e == "md") {
                samples.push(std::fs::read_to_string(entry.path()).unwrap());
            }
        }
    }
    for s in samples {
        assert_eq!(Document::parse(&s).serialize(), s);
    }
}

#[test]
fn crlf_sample_still_finds_blocks() {
    let doc = Document::parse(&SAMPLE.replace('\n', "\r\n"));
    assert_eq!(doc.blocks().count(), 2);
    let (_, b) = doc.blocks().next().unwrap();
    assert_eq!(b.content, "Authorization: Bearer x.y.z");
}

#[test]
fn parses_fence_info() {
    let info = parse_info(r#"pick name=ts input=$jwt.payload.exp path="a b" param"#);
    assert_eq!(info.tool, "pick");
    assert_eq!(info.name.as_deref(), Some("ts"));
    assert_eq!(info.flags, vec!["param".to_owned()]);
    match &info.attrs[0] {
        (k, Attr::Ref(r)) => {
            assert_eq!(k, "input");
            assert_eq!(r.name, "jwt");
            assert_eq!(r.path, vec![PathSeg::Key("payload".into()), PathSeg::Key("exp".into())]);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(info.attrs[1], ("path".to_owned(), Attr::Lit("a b".into())));
}

#[test]
fn plain_md_json_fence_is_not_a_tool() {
    assert_eq!(Document::parse("```json\n{}\n```\n").blocks().count(), 0);
    let marked = "---\ntoolbook: 1\n---\n```json\n{}\n```\n";
    assert_eq!(Document::parse(marked).blocks().count(), 1);
    assert_eq!(Document::parse("```json name=x\n{}\n```\n").blocks().count(), 1);
    let static_block = "---\ntoolbook: 1\n---\n```json static\n{}\n```\n";
    assert_eq!(Document::parse(static_block).blocks().count(), 0);
}

#[test]
fn nested_and_unclosed_fences_roundtrip() {
    let nested = "---\ntoolbook: 1\n---\n````md\n```json\n{}\n```\n````\n";
    let doc = Document::parse(nested);
    assert_eq!(doc.blocks().count(), 0);
    assert_eq!(doc.serialize(), nested);
    let unclosed = "```json name=a\n{";
    let doc = Document::parse(unclosed);
    assert_eq!(doc.blocks().count(), 0);
    assert_eq!(doc.serialize(), unclosed);
    let tilde = "~~~json name=a\n{}\n~~~\n";
    assert_eq!(Document::parse(tilde).blocks().count(), 1);
}

#[test]
fn set_block_content_then_reserialize_is_stable() {
    let mut doc = Document::parse(SAMPLE);
    doc.set_block_content(0, "Authorization: Bearer a.b.c");
    let once = doc.serialize();
    assert!(once.contains("Bearer a.b.c\n```"));
    assert!(once.contains("```jwt-decode name=jwt input=$header\n```"));
    let twice = Document::parse(&once).serialize();
    assert_eq!(once, twice);
}

#[test]
fn description_is_first_paragraph() {
    assert_eq!(Document::parse(SAMPLE).description().as_deref(), Some("说明文字。"));
}

#[test]
fn description_leaves_out_a_quoted_secret() {
    let doc = Document::parse("> ```secret name=q\n> quoted-value\n> ```\n");
    assert!(!doc.description().unwrap_or_default().contains("quoted-value"));
}

#[test]
fn front_matter_marker_tolerates_spacing_quotes_and_comments() {
    for line in ["toolbook: 1", "toolbook:1", "toolbook:  1  # Toolbook 笔记", "toolbook: true", "toolbook: \"1\"", "  toolbook: 1"] {
        let doc = Document::parse(&format!("---\ntitle: x\n{line}\n---\n\n正文\n"));
        assert!(doc.is_toolbook, "{line:?}");
    }
    for line in ["toolbook: 0", "toolbook: false", "toolbooks: 1", "# toolbook: 1", "toolbook: 12"] {
        let doc = Document::parse(&format!("---\n{line}\n---\n\n正文\n"));
        assert!(!doc.is_toolbook, "{line:?}");
    }
}

#[test]
fn block_in_an_indented_list_item_drops_the_fence_indent() {
    let src = "---\ntoolbook: 1\n---\n\n1. 第一步\n\n   ```text name=a\n   hello\n     world\n\n   ```\n2. 下一步\n";
    let mut doc = Document::parse(src);
    assert_eq!(doc.serialize(), src);
    let (_, b) = doc.blocks().next().unwrap();
    assert_eq!(b.content, "hello\n  world\n");
    doc.set_block_content(0, "x\n\n  y\n```");
    assert_eq!(
        doc.serialize(),
        "---\ntoolbook: 1\n---\n\n1. 第一步\n\n   ````text name=a\n   x\n\n     y\n   ```\n   ````\n2. 下一步\n"
    );
    let reparsed = Document::parse(&doc.serialize());
    assert_eq!(reparsed.blocks().next().unwrap().1.content, "x\n\n  y\n```");
}

#[test]
fn secret_values_are_found_wherever_they_are_written() {
    use toolbook_core::doc::{secret_values, without_values};
    let hide = |text: &str| without_values(text, 0, &secret_values(text));
    for (src, want) in [
        ("a\n```secret name=k\nv\n\nv\n```\nb\n", "a\n```secret name=k\n```\nb\n"),
        ("> - ~~~secret\n>   v\n>   ~~~\n", "> - ~~~secret\n>   ~~~\n"),
        // Cut off from its list, it reads as indented code.
        ("    ```secret name=k\n    v\n    ```\n", "    ```secret name=k\n    ```\n"),
        ("[^1]: ```secret\n    v\n    ```\n", "[^1]: ```secret\n    ```\n"),
        ("```secret&#32;name=k\nv\n```\n", "```secret&#32;name=k\n```\n"),
        // Never closed: to the end of the quote, or of the text.
        ("> ```secret\n> v\n\n尾段\n", "> ```secret\n\n尾段\n"),
        ("```secret\nv\nv", "```secret\n"),
        ("```secret\n密", "```secret\n"),
        ("> ```js\n> 密", "> ```js\n> 密"),
        // The line that ends the quote opens another secret.
        (
            "> ```secret name=a\n> v\n```secret name=b\nv\n```\n尾\n",
            "> ```secret name=a\n```secret name=b\n```\n尾\n",
        ),
        // Lines of the value that only look like its end.
        (
            "```secret name=k\n- ```\n> ```\n    ```\nv\n```\n尾\n",
            "```secret name=k\n```\n尾\n",
        ),
        ("```secret\n\t```\nv\n```\n尾\n", "```secret\n```\n尾\n"),
        ("   ```secret\n     ```\nv\n   ```\n尾\n", "   ```secret\n   ```\n尾\n"),
        ("> ```secret\n> \t\t```\n> v\n> ```\n尾\n", "> ```secret\n> ```\n尾\n"),
        ("[^note]: ```secret\n        ```\n    v\n    ```\n尾\n", "[^note]: ```secret\n    ```\n尾\n"),
        // The first is never closed.
        ("- ```secret\n  v\n- ````secret\n  ```\n  v\n  ````\n尾\n", "- ```secret\n  ````\n尾\n"),
        ("- ```secret\n  v\n- ~~~secret\nv\n~~~\n尾\n", "- ```secret\n- ~~~secret\n~~~\n尾\n"),
        ("```secret\nv\n```\t\n\n尾\n", "```secret\n```\t\n\n尾\n"),
        ("> ```secret\n> v\n> ``` \t\n> 尾\n", "> ```secret\n> ``` \t\n> 尾\n"),
        // What closes the first is a line of the second's value.
        ("- ```secret\n  v\n- ````secret\nv\n```\nv\n````\n尾\n", "- ```secret\n````\n尾\n"),
        // Not as deep as its list or footnote asks for.
        ("- ````md\n  ```secret\n  v\nv\n  ```\n  ````\n", "- ````md\n  ```secret\n  ```\n  ````\n"),
        ("- ````secret\nv\n```secret\nx\n```\nv\n````\n尾\n", "- ````secret\n````\n尾\n"),
        ("- ```secret name=k\n  v\nv\n  ```\n\n尾\n", "- ```secret name=k\n  ```\n\n尾\n"),
        ("```js\n1\n```\n\n- ```secret\nv\n\nv\n```\n\n尾\n", "```js\n1\n```\n\n- ```secret\n```\n\n尾\n"),
        ("- ```secret name=k\nv\n```\n\n尾\n", "- ```secret name=k\n```\n\n尾\n"),
        ("10. ```secret\n   v\n   ```\n\n尾\n", "10. ```secret\n   ```\n\n尾\n"),
        ("[^1]: ```secret\n  v\n  ```\n\n尾\n", "[^1]: ```secret\n  ```\n\n尾\n"),
        ("- ```secret\n  v\n- ~~~secret\n  v\n  ~~~\n尾\n", "- ```secret\n- ~~~secret\n  ~~~\n尾\n"),
        // A footnote that holds a list or a quote, or stands in one.
        (
            "[^longnote]: - ```secret\n      v\n            ```\n      v\n      ```\n尾\n",
            "[^longnote]: - ```secret\n      ```\n尾\n",
        ),
        (
            "[^longnote]: > ```secret\n    > v\n    >       ```\n    > v\n    > ```\n尾\n",
            "[^longnote]: > ```secret\n    > ```\n尾\n",
        ),
        ("> - [^1]: ```secret\n>       v\n>       ```\n> 尾\n", "> - [^1]: ```secret\n>       ```\n> 尾\n"),
        // A line of the value, or of other code, that looks like a secret's fence.
        ("```secret\n~~~secret\nv\n```\n\n尾\n", "```secret\n```\n\n尾\n"),
        ("```js\n~~~secret\nv\n```\n尾\n", "```js\n~~~secret\n```\n尾\n"),
        ("> ```js\n> ~~~secret\n> v\n> ```\n> 尾\n", "> ```js\n> ~~~secret\n> ```\n> 尾\n"),
        // Its text goes on after a blank line; line ends of Windows.
        ("[^1]: ```secret\n    v\n\n    v\n    ```\n尾\n", "[^1]: ```secret\n    ```\n尾\n"),
        ("> ```secret\r\n> v\r\n>\r\n> v\r\n> ```\r\n尾\r\n", "> ```secret\r\n> ```\r\n尾\r\n"),
        // Not a list for Markdown, which takes the end for a fence.
        ("a\n2. ```secret\n   v\n   ```\n尾\n", "a\n2. ```secret\n   ```\n尾\n"),
        ("- ```secret\n  ~~~secret\n  ~~~\n  v\n  ```\n尾\n", "- ```secret\n  ```\n尾\n"),
        // Closed where its list is.
        ("10. a\n\n    ```secret\n    v\n    ```\n尾\n", "10. a\n\n    ```secret\n    ```\n尾\n"),
        ("- ```secret\n  v\n  ```\n尾\n", "- ```secret\n  ```\n尾\n"),
        // Nothing secret.
        ("```js\n1\n```\n- secret\n", "```js\n1\n```\n- secret\n"),
    ] {
        assert_eq!(hide(src), want);
    }
    // A part of the text, by where it starts.
    let text = "```secret\nabc\n```\n尾";
    assert_eq!(without_values(&text[11..], 11, &secret_values(text)), "```\n尾");
}

#[test]
fn many_secrets_never_closed_are_found_in_no_time() {
    use toolbook_core::doc::{secret_values, without_values};
    let start = std::time::Instant::now();
    for one in ["- ```secret\n  hidden\n", "- ```secret\nhidden\n- ```secret\nhidden\n```\n"] {
        let text = one.repeat(20_000);
        assert!(!without_values(&text, 0, &secret_values(&text)).contains("hidden"));
    }
    assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
}
