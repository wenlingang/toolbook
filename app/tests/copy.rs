//! ⌘C and ⌘V in the note's editor, through the clipboard itself: its text
//! and its HTML.

use std::path::{Path, PathBuf};
use std::time::Duration;

use nsh_core::{
    PasteEvent, Size,
    platform::{Idiom, Os},
    prelude::*,
};
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root_with};
use toolbook_app::editor::{NoteEditor, NoteEditorProps};

fn note(name: &str, body: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("toolbook-copy-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    std::fs::write(&p, body).unwrap();
    p
}

fn start(path: &Path) -> Headless {
    let path = path.to_string_lossy().into_owned();
    let mut config = EngineConfig {
        viewport: Size::new(px(1000.0), px(900.0)),
        ..EngineConfig::new(windowed_root_with::<NoteEditor>(move || NoteEditorProps {
            path: path.clone().into(),
            run_token: 0.into(),
            select_token: 0.into(),
        }))
    };
    config.environment.os = Os::MacOs;
    config.environment.apple_keyboard = true;
    config.environment.idiom = Idiom::Desktop;
    Headless::start(config).expect("the engine starts")
}

/// Copies the selection: the clipboard's text and HTML.
fn copied(app: &mut Headless) -> (String, String) {
    app.press_key("cmd+c").unwrap();
    app.wait_until("the copy", Duration::from_secs(5), |s| {
        s.clipboard_item().is_some_and(|item| item.html.is_some())
    })
    .unwrap();
    let screen = app.screen();
    let item = screen.clipboard_item().unwrap();
    (item.text.clone(), item.html.clone().unwrap())
}

const SECRETS: &str = "说明\n\n```secret name=k\ntop-value\n```\n\n> ```secret name=q\n> quoted-value\n> ```\n\n```js name=j a=x\n1\n```\n";

#[test]
fn no_secret_value_reaches_the_clipboard() {
    let p = note("a.md", SECRETS);
    let mut app = start(&p);
    app.wait_for("text:说明").unwrap();
    app.press("text:说明").unwrap();
    app.press_key("cmd+a").unwrap();
    let (text, html) = copied(&mut app);
    for value in ["top-value", "quoted-value"] {
        assert!(!text.contains(value), "{text}");
        assert!(!html.contains(value), "{html}");
    }
    assert!(text.contains("```secret name=k\n"), "{text}");
    assert!(text.contains("```js name=j a=x\n1\n```"), "{text}");
}

#[test]
fn part_of_an_original_text_does_not_give_its_secret_away() {
    let p = note("b.md", "> ```secret name=q\n> quoted-value\n> ```\n");
    let mut app = start(&p);
    let shown = "text:> ```secret name=q\n> quoted-value\n> ```";
    app.wait_for(shown).unwrap();
    app.press(shown).unwrap();
    // From the end of the value's line to the text's start or end: the
    // fence that says it is a secret is not all in the selection.
    app.press_key("cmd+down").unwrap();
    app.press_key("up").unwrap();
    app.press_key("cmd+left").unwrap();
    app.press_key("shift+cmd+down").unwrap();
    let (text, html) = copied(&mut app);
    assert!(text.contains("> ```"), "something was selected: {text:?}");
    assert!(!text.contains("quoted-value"), "{text}");
    assert!(!html.contains("quoted-value"), "{html}");
}

#[test]
fn a_block_copied_and_pasted_keeps_its_settings() {
    let p = note(
        "c.md",
        "段落\n\n~~~js name=j a=\"x y\" b=`z`\n1\n~~~\n",
    );
    let mut app = start(&p);
    app.wait_for("text:段落").unwrap();
    app.press("text:段落").unwrap();
    app.press_key("cmd+a").unwrap();
    let (text, html) = copied(&mut app);
    app.press_key("backspace").unwrap();
    let mut paste = PasteEvent::default();
    paste.text = text;
    paste.html = html;
    app.paste("id:note-editor", &paste).unwrap();
    app.wait(Duration::from_millis(1200)).unwrap();
    let saved = std::fs::read_to_string(&p).unwrap();
    assert_eq!(saved.trim(), "段落\n\n~~~js name=j a=\"x y\" b=`z`\n1\n~~~");
}
