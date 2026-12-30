//! A note ⇄ the rich editor's document. Tool blocks become code blocks
//! whose `language` holds the whole info string (`pick name=ts input=$jwt`),
//! put back after the fence as it is by [`write`] (nsh's own Markdown
//! writer escapes the spaces of a language, which would break the block).

use std::sync::Arc;

use nsh_base::rich_editor::extensions::{markdown as markdown_plugins, starter};
use nsh_base::rich_editor::formats::{DocFormat, MarkdownFormat, MarkdownNames};
use nsh_base::rich_editor::model::{
    DomOutputSpec, Fragment, Node, ResolvedPos, Schema, Slice, utf16_to_byte,
};
use nsh_base::rich_editor::state::{EditorState, Plugin, PluginKey, PluginSpec};
use serde_json::{Value, json};
use toolbook_core::doc::{Document, Segment, is_tool, secret_values, without_values};
use toolbook_core::fence::parse_info;

/// The editor's schema: the starter schema, with images as part of the
/// text (`看 ![图标](a.png)`, a badge that links somewhere), and a code
/// block's whole info string in the HTML of a copy (nsh reads a language in
/// a class back only up to its first space).
pub fn schema() -> Schema {
    let mut spec = starter::schema_spec();
    for (name, node) in &mut spec.nodes {
        if name == "image" {
            node.inline = true;
            node.group = Some("inline".into());
        }
        if name == "codeBlock" {
            node.to_dom = Some(DomOutputSpec::render(|src| {
                let (pre, code) = (DomOutputSpec::tag("pre"), DomOutputSpec::tag("code"));
                match src.attr("language").and_then(Value::as_str) {
                    Some(info) => pre
                        .attr("data-language", info)
                        .child(code.attr("class", format!("language-{info}")).hole()),
                    None => pre.child(code.hole()),
                }
            }));
        }
    }
    Schema::new(spec).expect("the starter schema is valid")
}

fn markdown() -> MarkdownFormat {
    MarkdownFormat::new(MarkdownNames::default())
}

/// Stands for an info string while nsh writes the Markdown around it.
const INFO_MARK: &str = "toolbook-info-";

/// The fence for a block with `info` and `text`: backticks, or tildes when
/// the info string has a backtick, which cannot stand after backticks.
/// Longer than any run of its character in `text`.
fn fence(info: &str, text: &str) -> String {
    let c = if info.contains('`') { '~' } else { '`' };
    let longest = text.split(|x| x != c).map(str::len).max().unwrap_or(0);
    c.to_string().repeat(longest.max(2) + 1)
}

/// The line that opens a block. An info string that starts with the
/// fence's character is kept apart from it.
fn open_line(fence: &str, info: &str) -> String {
    let gap = if info.starts_with(&fence[..1]) { " " } else { "" };
    format!("{fence}{gap}{info}")
}

/// An info string taken out by [`mark_infos`], and its block's fence.
struct Marked {
    info: String,
    fence: String,
}

/// `content` with every info string nsh would escape replaced by a mark,
/// the strings in document order in `marked`, and every secret block
/// emptied. An info string with a line break cannot stand after the fence
/// as it is and is left to nsh.
fn mark_infos(content: &Fragment, marked: &mut Vec<Marked>) -> Fragment {
    let mut out = content.clone();
    for (i, child) in content.iter().enumerate() {
        let secret = language(child).is_some_and(|info| parse_info(info).tool == "secret");
        let text = if secret {
            Fragment::empty()
        } else {
            child.content().clone()
        };
        let node = match language(child) {
            Some(info) if info.contains([' ', '\t', '`']) && !info.contains(['\n', '\r']) => {
                let mut attrs = child.attrs().clone();
                attrs.insert(
                    "language".into(),
                    format!("{INFO_MARK}{}", marked.len()).into(),
                );
                let written = if secret {
                    String::new()
                } else {
                    child.text_content()
                };
                marked.push(Marked {
                    info: info.to_owned(),
                    fence: fence(info, &written),
                });
                child
                    .ty()
                    .create(Some(attrs), text, child.marks().to_vec())
                    .expect("a code block takes any language")
            }
            _ => child.copy(mark_infos(&text, marked)),
        };
        out = out.replace_child(i, node);
    }
    out
}

/// `content` as Markdown, each code block's info string as it is and
/// original text ([`RAW`]) as it was. Blocks are written one by one: next
/// to each other, nsh gives lists other markers.
fn write(content: &Fragment) -> String {
    if content.child_count() > 1 && content.iter().all(Node::is_block) {
        return content
            .iter()
            .map(|child| write(&Fragment::from(child.clone())))
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n");
    }
    if let Some(node) = content.first_child().filter(|n| language(n) == Some(RAW)) {
        return node.text_content();
    }
    let mut marked = Vec::new();
    let mut out = markdown().serialize_fragment(&mark_infos(content, &mut marked));
    for (i, Marked { info, fence }) in marked.iter().enumerate() {
        let mark = format!("```{INFO_MARK}{i}\n");
        let Some(at) = out.find(&mark) else { continue };
        // nsh's fence, longer than any run of backticks in the block's
        // text: the next one closes the block.
        let start = out[..at].trim_end_matches('`').len();
        let ticks = "`".repeat(at - start + 3);
        let end = at + mark.len();
        if let Some(close) = out[end..].find(&ticks) {
            let close = end + close;
            out.replace_range(close..close + ticks.len(), fence);
        }
        out.replace_range(start..end, &format!("{}\n", open_line(fence, info)));
    }
    out
}

/// `content` without the values of its secret blocks. `from` and `to` are
/// the ends of the selection it was cut from, where it is cut: part of an
/// original text is judged by the whole of it, as the fence that makes a
/// line a secret may be outside the selection.
fn without_secrets(
    content: &Fragment,
    from: Option<&ResolvedPos>,
    to: Option<&ResolvedPos>,
) -> Fragment {
    let mut out = content.clone();
    for (i, child) in content.iter().enumerate() {
        let from = from.filter(|_| i == 0);
        let to = to.filter(|_| i + 1 == content.child_count());
        let kept = match language(child) {
            Some(RAW) => {
                let text = child.text_content();
                let (full, at) = match (from, to) {
                    (Some(pos), _) => {
                        let full = pos.parent().text_content();
                        let at = utf16_to_byte(&full, pos.parent_offset);
                        (full, at)
                    }
                    (None, Some(pos)) => (pos.parent().text_content(), 0),
                    (None, None) => (text.clone(), 0),
                };
                let whole = full.get(at..).is_some_and(|rest| rest.starts_with(&text));
                let kept = if whole {
                    without_values(&text, at, &secret_values(&full))
                } else {
                    without_values(&text, 0, &secret_values(&text))
                };
                match child.first_child() {
                    Some(node) if !kept.is_empty() => Fragment::from(node.with_text(kept)),
                    _ => Fragment::empty(),
                }
            }
            Some(info) if parse_info(info).tool == "secret" => Fragment::empty(),
            _ => without_secrets(child.content(), from, to),
        };
        out = out.replace_child(i, child.copy(kept));
    }
    out
}

/// Copies put the note's Markdown on the clipboard, as a save writes it,
/// and leave the values of secrets out of its text and its HTML.
struct CopyMarkdown;

impl PluginSpec for CopyMarkdown {
    fn key(&self) -> PluginKey {
        PluginKey::new("toolbook-copy")
    }

    fn transform_copied(&self, state: &EditorState, slice: Slice) -> Slice {
        let selection = state.selection();
        let from = (slice.open_start > 0).then(|| selection.resolved_from());
        let to = (slice.open_end > 0).then(|| selection.resolved_to());
        Slice::new(
            without_secrets(&slice.content, from, to),
            slice.open_start,
            slice.open_end,
        )
    }

    fn clipboard_text_serializer(&self, _: &EditorState, slice: &Slice) -> Option<String> {
        Some(write(&slice.content))
    }
}

/// The editor's Markdown plugins: shortcuts and pasting are nsh's, copying
/// is ours.
pub fn plugins() -> Vec<Plugin> {
    let mut plugins: Vec<Plugin> = vec![Arc::new(CopyMarkdown)];
    plugins.extend(markdown_plugins::markdown(Default::default()));
    plugins
}

/// The `language` of a code block holding Markdown the editor cannot show
/// as it is (a table, HTML, a footnote): kept and saved verbatim.
pub const RAW: &str = "toolbook-raw";

/// The column after the spaces and tabs `text`, at column `start`, starts
/// with.
fn text_column(text: &str, start: usize) -> usize {
    let mut column = start;
    for c in text.chars() {
        match c {
            ' ' => column += 1,
            '\t' => column += 4 - column % 4,
            _ => break,
        }
    }
    column
}

/// The columns of spaces and tabs `line` starts with.
fn indent(line: &str) -> usize {
    text_column(line, 0)
}

/// The column where the text of the list item `line` starts, if it starts
/// one: what follows a blank line at least this deep is part of the item.
fn item_column(line: &str) -> Option<usize> {
    let t = line.trim_start();
    let digits = t.bytes().take_while(u8::is_ascii_digit).count();
    let marker = match t.as_bytes().get(digits)? {
        b'-' | b'*' | b'+' if digits == 0 => 1,
        b'.' | b')' if (1..=9).contains(&digits) => digits + 1,
        _ => return None,
    };
    let rest = &t[marker..];
    let end = indent(line) + marker;
    let column = text_column(rest, end);
    let rule = t.chars().filter(|c| !c.is_whitespace()).count() >= 3
        && ["-", "*"].iter().any(|c| t.replace([' ', '\t'], "").replace(c, "").is_empty());
    if rule || (column == end && !rest.is_empty()) {
        None
    } else if rest.trim_start().is_empty() || column - end > 4 {
        // Nothing yet, or code after a single space.
        Some(end + 1)
    } else {
        Some(column)
    }
}

/// The column of the outermost list item open after `chunk`, given the one
/// before it.
fn list_column(chunk: &str, before: Option<usize>) -> Option<usize> {
    let first = chunk.trim_start();
    // A footnote's text goes on four columns in.
    let footnote = before.is_none() && first.starts_with("[^") && first.contains("]:");
    let before = if footnote { Some(4) } else { before };
    if before.is_none() && (first.starts_with("```") || first.starts_with("~~~")) {
        return None;
    }
    chunk.split('\n').fold(before, |column, line| {
        if column.is_none_or(|c| indent(line) < c) {
            item_column(line).or(column)
        } else {
            column
        }
    })
}

/// Whether `chunk` starts with a list item that is not at the margin.
fn is_indented_list(chunk: &str) -> bool {
    let first = chunk.split('\n').next().unwrap_or("");
    indent(first) > 0 && item_column(first).is_some()
}

/// For each chunk, whether it starts inside HTML that goes on past blank
/// lines (`<pre>`, a comment): its lines are no Markdown.
fn in_html(chunks: &[String]) -> Vec<bool> {
    const HTML: [(&str, &str); 5] = [
        ("<!--", "-->"),
        ("<pre", "</pre>"),
        ("<script", "</script>"),
        ("<style", "</style>"),
        ("<textarea", "</textarea>"),
    ];
    let mut end: Option<&str> = None;
    chunks
        .iter()
        .map(|chunk| {
            let inside = end.is_some();
            let code = chunk.trim_start().starts_with(['`', '~']);
            if inside || !code {
                for line in chunk.to_ascii_lowercase().split('\n') {
                    if end.is_none() {
                        let line = line.trim_start();
                        end = HTML.iter().find(|(tag, _)| line.starts_with(tag)).map(|(_, e)| *e);
                    }
                    end = end.filter(|e| !line.contains(e));
                }
            }
            inside
        })
        .collect()
}

/// Lists indented as a whole, without that indent: the editor writes lists
/// at the margin, and items next to each other must stay on one level. Left
/// as they are before an indented block, which would become part of them.
fn at_margin(chunks: &mut [String]) {
    let html = in_html(chunks);
    let mut keep = false;
    for (chunk, html) in chunks.iter_mut().zip(html).rev() {
        if html {
            keep = indent(chunk) > 0;
            continue;
        }
        if !is_indented_list(chunk) {
            keep = indent(chunk) > 0;
            continue;
        }
        let spaces = chunk.len() - chunk.trim_start_matches(' ').len();
        let pad = " ".repeat(spaces);
        let whole = chunk
            .split('\n')
            .all(|l| l.trim().is_empty() || l.starts_with(&pad));
        // A tab's width would change with where it stands.
        keep |= !whole || !(1..=3).contains(&spaces) || chunk.contains('\t');
        if !keep {
            *chunk = chunk
                .split('\n')
                .map(|l| l.strip_prefix(&pad).unwrap_or(l))
                .collect::<Vec<_>>()
                .join("\n");
        }
    }
}

/// Prose split at blank lines into Markdown blocks; a fenced code block
/// stays whole, and so do the value of a secret, for a copy to know it by,
/// and a list item with what continues it after a blank line.
fn chunks(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur: Vec<&str> = Vec::new();
    let mut fence: Option<(char, usize)> = None;
    // The blank lines before `cur`, and the list item it may continue.
    let mut blank = 0;
    let mut item: Option<usize> = None;
    let mut push = |cur: &mut Vec<&str>, blank: usize| {
        if cur.is_empty() {
            return;
        }
        let chunk = cur.join("\n");
        match out.last_mut() {
            Some(last) if item.is_some_and(|column| indent(&chunk) >= column) => {
                last.push_str(&"\n".repeat(blank + 1));
                last.push_str(&chunk);
                item = list_column(&chunk, item);
            }
            _ => {
                item = list_column(&chunk, None);
                out.push(chunk);
            }
        }
        cur.clear();
    };
    let values = secret_values(text);
    let mut next = 0;
    for line in text.split('\n') {
        let at = next;
        next += line.len() + 1;
        let t = line.trim_start();
        let run = |c: char| t.chars().take_while(|x| *x == c).count();
        match fence {
            Some((c, n)) => {
                cur.push(line);
                if run(c) >= n && t.trim_start_matches(c).trim().is_empty() {
                    fence = None;
                }
                continue;
            }
            None => {
                for c in ['`', '~'] {
                    if run(c) >= 3 {
                        fence = Some((c, run(c)));
                    }
                }
            }
        }
        if line.trim().is_empty() && fence.is_none() && !values.iter().any(|v| v.contains(&at)) {
            if !cur.is_empty() {
                push(&mut cur, blank);
                blank = 0;
            }
            blank += 1;
        } else {
            cur.push(line);
        }
    }
    push(&mut cur, blank);
    at_margin(&mut out);
    out
}

/// Whether `content` holds a code block that would be taken for a tool
/// block. The note's tool blocks are its own; one in prose (in a list, a
/// quote) is not run, and shown as one it would get another block's result.
fn holds_a_tool(content: &Fragment, toolbook: bool) -> bool {
    content.iter().any(|node| match language(node) {
        Some(info) => block_is_tool(info, toolbook),
        None => holds_a_tool(node.content(), toolbook),
    })
}

/// Whether a code block whose `language` is `info` is a tool block.
pub fn block_is_tool(info: &str, toolbook: bool) -> bool {
    is_tool(&parse_info(info), toolbook)
}

/// The text after the front matter, when `text` opens with it.
fn after_front_matter(text: &str) -> &str {
    if !text.starts_with("---") {
        return text;
    }
    let mut offset = 0;
    for (i, line) in text.split_inclusive('\n').enumerate() {
        offset += line.len();
        if i > 0 && line.trim_end() == "---" {
            return &text[offset..];
        }
    }
    text
}

/// The note as the editor's document JSON.
pub fn to_editor_json(doc: &Document, schema: &Schema) -> Value {
    let md = markdown();
    let mut content: Vec<Value> = Vec::new();
    for (i, seg) in doc.segments.iter().enumerate() {
        match seg {
            Segment::Raw(text) => {
                let text = if i == 0 && doc.front_matter.is_some() {
                    after_front_matter(text)
                } else {
                    text
                };
                let chunks = chunks(text);
                for (html, chunk) in in_html(&chunks).into_iter().zip(chunks) {
                    // A block the editor writes back as it was is shown as
                    // rich text; any other is kept as its original text.
                    let parsed = md
                        .parse(schema, &chunk)
                        .ok()
                        .filter(|node| write(node.content()).trim() == chunk.trim())
                        .filter(|_| !is_indented_list(&chunk) && !(html && indent(&chunk) > 0))
                        .filter(|node| !holds_a_tool(node.content(), doc.is_toolbook));
                    match parsed.as_ref().and_then(|n| {
                        n.to_json()
                            .get("content")
                            .and_then(Value::as_array)
                            .cloned()
                    }) {
                        Some(children) => content.extend(children),
                        None => content.push(json!({
                            "type": "codeBlock",
                            "attrs": { "language": RAW },
                            "content": [{ "type": "text", "text": chunk }],
                        })),
                    }
                }
            }
            Segment::Block(b) => {
                let mut block =
                    json!({ "type": "codeBlock", "attrs": { "language": b.info_str() } });
                if !b.content.is_empty() {
                    block["content"] = json!([{ "type": "text", "text": b.content }]);
                }
                content.push(block);
            }
        }
    }
    if content.is_empty() {
        content.push(json!({ "type": "paragraph" }));
    }
    json!({ "type": "doc", "content": content })
}

fn language(node: &Node) -> Option<&str> {
    (node.ty().name() == "codeBlock")
        .then(|| node.attrs().get("language").and_then(Value::as_str))
        .flatten()
}

/// The editor's document as the note's Markdown, front matter first:
/// original text as it was, a secret block without its value, every
/// other block as [`write`] writes it.
pub fn to_markdown(front_matter: Option<&str>, doc: &Node) -> String {
    let pieces: Vec<String> = doc
        .content()
        .iter()
        .map(|child| match language(child) {
            Some(RAW) => child.text_content(),
            // A secret's value is never written; an empty block is two fence lines.
            Some(info)
                if !info.contains(['\n', '\r'])
                    && (parse_info(info).tool == "secret" || child.text_content().is_empty()) =>
            {
                let fence = fence(info, "");
                format!("{}\n{fence}", open_line(&fence, info))
            }
            _ => write(&Fragment::from(child.clone())).trim_end().to_owned(),
        })
        .filter(|p| !p.is_empty())
        .collect();
    let body = pieces.join("\n\n");
    let mut out = String::new();
    if let Some(fm) = front_matter {
        out.push_str("---\n");
        out.push_str(fm);
        if !fm.ends_with('\n') {
            out.push('\n');
        }
        out.push_str("---\n\n");
    }
    out.push_str(body.trim_end());
    out.push('\n');
    out
}
