//! A note: Markdown kept as written, with its tool blocks picked out.
//!
//! The source is split into segments whose concatenation is the source,
//! byte for byte; only an edited block is written anew.

use std::ops::Range;

use crate::fence::{FenceInfo, parse_info};

/// The tools v1 knows (spec §6).
pub const TOOL_NAMES: &[&str] = &[
    "text", "http", "json", "pick", "filter", "map", "csv", "to-json", "to-sql", "base64", "url",
    "jwt-decode", "hash", "hmac", "timestamp", "regex", "diff", "js", "flow", "secret",
];

/// The tools as people call them, for menus and shared pages.
pub const TOOL_LABELS: &[(&str, &str)] = &[
    ("text", "文本"),
    ("http", "HTTP 请求"),
    ("json", "JSON 格式化"),
    ("pick", "取字段"),
    ("filter", "筛选"),
    ("map", "字段映射"),
    ("csv", "CSV → 表格"),
    ("to-json", "表格 → JSON"),
    ("to-sql", "生成 SQL"),
    ("base64", "Base64"),
    ("url", "URL 编解码"),
    ("jwt-decode", "JWT 解码"),
    ("hash", "Hash"),
    ("hmac", "HMAC 签名"),
    ("timestamp", "时间戳"),
    ("regex", "正则"),
    ("diff", "Diff 对比"),
    ("js", "JS 表达式"),
    ("flow", "调用工具流"),
    ("secret", "密钥"),
];

/// What people call `tool` (the tool's own name when it has no label).
pub fn tool_label(tool: &str) -> &str {
    TOOL_LABELS.iter().find(|(t, _)| *t == tool).map(|(_, l)| *l).unwrap_or(tool)
}

/// A tool block: a fenced code block whose info names a tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    /// The parsed info string.
    pub info: FenceInfo,
    /// The text between the fences, without the last line break.
    pub content: String,
    /// The whole block as written, fences included.
    pub raw: String,
    /// The opening fence's characters (```` ``` ````, `~~~~`).
    pub fence: String,
    open_line: String,
    close_line: String,
}

impl Block {
    /// The info string as written after the opening fence.
    pub fn info_str(&self) -> &str {
        let ch = self.fence.chars().next().unwrap_or('`');
        strip_eol(&self.open_line).trim_start().trim_start_matches(ch).trim()
    }

    fn line_end(&self) -> &str {
        if self.open_line.ends_with("\r\n") { "\r\n" } else { "\n" }
    }

    fn rebuild(&mut self) {
        let eol = self.line_end().to_owned();
        let pad = " ".repeat(fence_indent(&self.open_line));
        let ch = self.fence.chars().next().unwrap_or('`');
        // A longer fence when the content holds a line that would close it.
        let longest = self
            .content
            .lines()
            .map(|l| l.trim_start().chars().take_while(|c| *c == ch).count())
            .max()
            .unwrap_or(0);
        if longest >= self.fence.chars().count() {
            let fence: String = std::iter::repeat_n(ch, longest + 1).collect();
            let info_part = self.open_line.trim_start().trim_start_matches(ch).to_owned();
            self.open_line = format!("{pad}{fence}{info_part}");
            let close_eol = if self.close_line.ends_with('\n') { eol.as_str() } else { "" };
            self.close_line = format!("{pad}{fence}{close_eol}");
            self.fence = fence;
        }
        let mut raw = self.open_line.clone();
        if !self.content.is_empty() {
            for line in self.content.split('\n') {
                let line = line.strip_suffix('\r').unwrap_or(line);
                if !line.is_empty() {
                    raw.push_str(&pad);
                }
                raw.push_str(line);
                raw.push_str(&eol);
            }
        }
        raw.push_str(&self.close_line);
        self.raw = raw;
    }
}

/// A run of the source: text kept as written, or a tool block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Segment {
    /// Text as written (prose, front matter, code that is not a tool).
    Raw(String),
    /// A tool block.
    Block(Block),
}

/// A parsed note.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Document {
    /// The front matter's text, between its `---` lines.
    pub front_matter: Option<String>,
    /// Whether the front matter says `toolbook: 1`.
    pub is_toolbook: bool,
    /// The source, in order.
    pub segments: Vec<Segment>,
}

fn strip_eol(line: &str) -> &str {
    line.strip_suffix('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .unwrap_or(line)
}

/// An opening fence: its characters and the info string after them.
fn open_fence(line: &str) -> Option<(char, usize, &str)> {
    let body = strip_eol(line);
    let indent = body.len() - body.trim_start_matches(' ').len();
    if indent > 3 {
        return None;
    }
    let body = &body[indent..];
    let ch = body.chars().next()?;
    if ch != '`' && ch != '~' {
        return None;
    }
    let n = body.chars().take_while(|c| *c == ch).count();
    if n < 3 {
        return None;
    }
    let info = body[n..].trim();
    if ch == '`' && info.contains('`') {
        return None;
    }
    Some((ch, n, info))
}

/// The spaces before a fence (0–3); content lines lose up to that many, as in CommonMark.
fn fence_indent(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

/// `line` without up to `n` leading spaces.
fn dedent(line: &str, n: usize) -> &str {
    let spaces = line.len() - line.trim_start_matches(' ').len();
    &line[spaces.min(n)..]
}

fn closes(line: &str, ch: char, n: usize) -> bool {
    let body = strip_eol(line);
    let indent = body.len() - body.trim_start_matches(' ').len();
    if indent > 3 {
        return false;
    }
    let body = &body[indent..];
    let m = body.chars().take_while(|c| *c == ch).count();
    m >= n && body[m..].trim().is_empty()
}

/// Whether a front matter line is `toolbook: 1` (or `true`), allowing what YAML allows around it:
/// any spacing, quotes, a trailing `# comment`.
fn marks_toolbook(line: &str) -> bool {
    let Some((key, value)) = line.split_once(':') else { return false };
    if key.trim() != "toolbook" {
        return false;
    }
    let value = match value.find(" #") {
        Some(i) => &value[..i],
        None => value,
    };
    let value = value.trim();
    let value = value
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .or_else(|| value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')))
        .unwrap_or(value);
    value == "1" || value == "true"
}

/// Whether a fence with `info` is a tool block, in a note marked `toolbook: 1` or not (spec §7).
pub fn is_tool(info: &FenceInfo, toolbook: bool) -> bool {
    if info.has_flag("static") || info.tool.is_empty() {
        return false;
    }
    let marked = info.name.is_some() || info.has_flag("param") || info.refs().next().is_some();
    if toolbook {
        TOOL_NAMES.contains(&info.tool.as_str()) || marked
    } else {
        marked
    }
}

/// `line` after the quote marks, list markers and spaces it starts with, and
/// how many quote marks those are.
fn past_containers(line: &str) -> (&str, usize) {
    let mut rest = line.trim_start();
    let mut quotes = 0;
    loop {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let after = &rest[digits..];
        let next = match after.as_bytes() {
            [b'>', ..] if digits == 0 => {
                quotes += 1;
                &after[1..]
            }
            [b'-' | b'*' | b'+', b' ' | b'\t', ..] if digits == 0 => &after[1..],
            [b'.' | b')', b' ' | b'\t', ..] if digits > 0 => &after[1..],
            _ => {
                // A footnote's text.
                match rest.strip_prefix("[^").and_then(|r| r.split_once("]:")) {
                    Some((_, text)) => text,
                    None => return (rest, quotes),
                }
            }
        };
        rest = next.trim_start();
    }
}

/// The columns `text` takes from the margin, tabs to the next stop of four.
fn columns(text: &str) -> usize {
    text.chars().fold(0, |n, c| if c == '\t' { n + 4 - n % 4 } else { n + 1 })
}

/// How deep a fence may stand to close one that opens after `prefix`: three
/// columns into what holds it, or as deep as the opening one.
fn closing_column(prefix: &str) -> usize {
    let marks = prefix.trim_end();
    let own = columns(prefix);
    let base = match marks.chars().next_back() {
        None => 0,
        Some('>') => columns(marks) + 1,
        // A footnote's text goes on four columns in.
        Some(':') => return 4 + 3,
        Some(_) => own,
    };
    base + own.saturating_sub(base).max(3)
}

/// `text` with the tabs that end a line as spaces, byte for byte: the
/// parser does not take a fence with a tab after it for a closing one.
fn spaces_at_ends(text: &str) -> String {
    text.split_inclusive('\n')
        .flat_map(|line| {
            let kept = line.trim_end_matches([' ', '\t', '\r', '\n']).len();
            [line[..kept].to_owned(), line[kept..].replace('\t', " ")]
        })
        .collect()
}

/// Where Markdown `text` holds blocks of HTML.
pub fn html_blocks(text: &str) -> Vec<Range<usize>> {
    use pulldown_cmark::{Event, Parser, Tag};
    Parser::new(text)
        .into_offset_iter()
        .filter(|(event, _)| matches!(event, Event::Start(Tag::HtmlBlock)))
        .map(|(_, range)| range)
        .collect()
}

/// A fenced code block of a Markdown text.
struct Fenced {
    secret: bool,
    /// Whether a fence ends it, not the end of the list or quote it is in.
    closed: bool,
    /// Where its text is, whole lines.
    text: Range<usize>,
}

/// The fenced code blocks of Markdown `text`, wherever they stand.
fn fenced_code(text: &str) -> Vec<Fenced> {
    use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
    let line_end = |at: usize| {
        text.as_bytes()[at..].iter().position(|b| *b == b'\n').map_or(text.len(), |n| at + n + 1)
    };
    let text = &spaces_at_ends(text);
    let mut out = Vec::new();
    // The block being read, and where its last line of text ends.
    let mut block: Option<(bool, Range<usize>, usize)> = None;
    for (event, range) in Parser::new_ext(text, Options::ENABLE_TABLES | Options::ENABLE_FOOTNOTES).into_offset_iter() {
        match event {
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) => {
                let start = line_end(range.start);
                block = Some((parse_info(&info).tool == "secret", range, start));
            }
            Event::Text(_) => {
                if let Some((_, _, end)) = &mut block
                    && !range.is_empty()
                {
                    *end = line_end(range.end - 1).max(*end);
                }
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some((secret, range, end)) = block.take() {
                    let closed = end < range.end && past_containers(&text[end..]).0.starts_with(['`', '~']);
                    out.push(Fenced { secret, closed, text: line_end(range.start)..end });
                }
            }
            _ => {}
        }
    }
    out
}

/// Where Markdown `text` holds the values of `secret` blocks, in order:
/// whole lines. Beside the blocks Markdown has, any line that reads as such
/// a block's fence counts, at any depth, in HTML and in other code too:
/// better to hold back an example than to give a secret away.
pub fn secret_values(text: &str) -> Vec<Range<usize>> {
    let code = fenced_code(text);
    let mut out: Vec<Range<usize>> = code.iter().filter(|b| b.secret).map(|b| b.text.clone()).collect();
    // The fence read last that no block closed by a fence has: its characters, how deep one
    // that closes it may stand, the quotes around it, where its value starts
    // and where it ends at the latest.
    let mut open: Option<(char, usize, usize, usize, usize, usize)> = None;
    // The first secret of its own after that fence: where the value ends when
    // nothing closes it.
    let mut other: Option<usize> = None;
    // How often lines were read again for the sake of `other`: at this many,
    // all that follows is held back.
    let mut unclosed = 0;
    let mut at = 0;
    loop {
        let Some(line) = text[at..].split_inclusive('\n').next() else {
            let Some((.., start, _)) = open.take() else { break };
            unclosed += 1;
            let end = other.take().filter(|_| unclosed < 20).unwrap_or(text.len());
            out.push(start..end);
            at = end;
            continue;
        };
        let body = strip_eol(line);
        let next = at + line.len();
        let holder = {
            let after = code.partition_point(|b| b.text.start < next);
            let within = code[..after].last().filter(|b| at < b.text.end);
            code.get(after).filter(|b| b.text.start == next).or(within)
        };
        // The first line of a block, not one of its text.
        let opens = holder.is_some_and(|b| b.text.start == next);
        if let Some((ch, n, deepest, quotes, start, last)) = open {
            // Only the quotes around it are taken off: a line of the value
            // that looks like a fence in a list does not end it.
            let inner = (0..quotes).try_fold(body, |l, _| l.trim_start().strip_prefix('>'));
            let closed = inner.is_some_and(|l| {
                let l = l.trim_start();
                columns(&body[..body.len() - l.len()]) <= deepest && closes(l, ch, n)
            });
            if closed || inner.is_none() || at >= last {
                out.push(start..at);
                open = None;
                // What closed it may be a line of the other's value: that
                // one is read again by itself.
                if let Some(from) = other.take() {
                    unclosed += 1;
                    if unclosed >= 20 {
                        out.push(from..text.len());
                        break;
                    }
                    at = from;
                    continue;
                }
            } else if other.is_none() && opens && holder.is_some_and(|b| b.secret) {
                other = Some(at);
            }
            if closed {
                at = next;
                continue;
            }
        }
        let (rest, quotes) = past_containers(body);
        if open.is_none()
            && let Some((ch, n, info)) = open_fence(rest)
            // Spaces and tabs as an escaping writer puts them.
            && parse_info(&info.replace("&#32;", " ").replace("&#9;", " ")).tool == "secret"
        {
            // A line of a value, or a closed block's own fence, is known
            // already. The value of one not closed may go on after it, not
            // as deep as its list asks for.
            if !holder.is_some_and(|b| b.secret && (b.closed || !opens)) {
                let last = holder.filter(|b| !b.secret && b.closed).map_or(text.len(), |b| b.text.end);
                open = Some((ch, n, closing_column(&body[..body.len() - rest.len()]), quotes, next, last));
            }
        }
        at = next;
    }
    // The note's own secret blocks, as the note is read.
    let mut at = 0;
    for seg in &Document::parse(text).segments {
        match seg {
            Segment::Raw(r) => at += r.len(),
            Segment::Block(b) => {
                if b.info.tool == "secret" {
                    out.push(at + b.open_line.len()..at + b.raw.len() - b.close_line.len());
                }
                at += b.raw.len();
            }
        }
    }
    out.sort_by_key(|r| r.start);
    out
}

/// `part`, which starts at byte `at` of a text, without that text's
/// `values` ([`secret_values`]).
pub fn without_values(part: &str, at: usize, values: &[Range<usize>]) -> String {
    let mut out = String::new();
    let mut from = 0;
    for value in values {
        let start = value.start.saturating_sub(at).clamp(from, part.len());
        let end = value.end.saturating_sub(at).clamp(start, part.len());
        out.push_str(&part[from..start]);
        from = end;
    }
    out.push_str(&part[from..]);
    out
}

impl Document {
    /// Parses a note.
    pub fn parse(src: &str) -> Document {
        let lines: Vec<&str> = src.split_inclusive('\n').collect();
        let mut doc = Document::default();
        let mut raw = String::new();
        let mut i = 0;

        if lines.first().is_some_and(|l| strip_eol(l) == "---")
            && let Some(end) = lines.iter().skip(1).position(|l| strip_eol(l) == "---")
        {
            let end = end + 1;
            let fm: String = lines[1..end].concat();
            doc.is_toolbook = fm.lines().any(marks_toolbook);
            doc.front_matter = Some(fm);
            for l in &lines[..=end] {
                raw.push_str(l);
            }
            i = end + 1;
        }

        while i < lines.len() {
            let line = lines[i];
            let Some((ch, n, info_str)) = open_fence(line) else {
                raw.push_str(line);
                i += 1;
                continue;
            };
            let Some(close) = (i + 1..lines.len()).find(|&j| closes(lines[j], ch, n)) else {
                // Unclosed: the rest of the file is text.
                for l in &lines[i..] {
                    raw.push_str(l);
                }
                break;
            };
            let block_text: String = lines[i..=close].concat();
            let info = parse_info(info_str);
            if is_tool(&info, doc.is_toolbook) {
                if !raw.is_empty() {
                    doc.segments.push(Segment::Raw(std::mem::take(&mut raw)));
                }
                let indent = fence_indent(line);
                let inner: String = lines[i + 1..close].iter().map(|l| dedent(l, indent)).collect();
                let content = inner
                    .strip_suffix('\n')
                    .map(|c| c.strip_suffix('\r').unwrap_or(c))
                    .unwrap_or(&inner)
                    .to_owned();
                doc.segments.push(Segment::Block(Block {
                    info,
                    content,
                    raw: block_text,
                    fence: std::iter::repeat_n(ch, n).collect(),
                    open_line: line.to_owned(),
                    close_line: lines[close].to_owned(),
                }));
            } else {
                raw.push_str(&block_text);
            }
            i = close + 1;
        }
        if !raw.is_empty() {
            doc.segments.push(Segment::Raw(raw));
        }
        doc
    }

    /// The note as Markdown: the source as written, edited blocks anew.
    pub fn serialize(&self) -> String {
        self.segments
            .iter()
            .map(|s| match s {
                Segment::Raw(r) => r.as_str(),
                Segment::Block(b) => b.raw.as_str(),
            })
            .collect()
    }

    /// The tool blocks with their index (0-based, in order).
    pub fn blocks(&self) -> impl Iterator<Item = (usize, &Block)> {
        self.segments
            .iter()
            .filter_map(|s| match s {
                Segment::Block(b) => Some(b),
                Segment::Raw(_) => None,
            })
            .enumerate()
    }

    /// Replaces block `idx`'s content; the rest of the source stays as written.
    pub fn set_block_content(&mut self, idx: usize, content: &str) {
        if let Some(b) = self
            .segments
            .iter_mut()
            .filter_map(|s| match s {
                Segment::Block(b) => Some(b),
                Segment::Raw(_) => None,
            })
            .nth(idx)
        {
            b.content = content.to_owned();
            b.rebuild();
        }
    }

    /// The first paragraph of prose (not a heading, not code), as plain text.
    pub fn description(&self) -> Option<String> {
        let mut para: Vec<String> = Vec::new();
        let mut fence: Option<(char, usize)> = None;
        let mut skip_front = self.front_matter.is_some();
        let values = secret_values(&self.serialize());
        let mut at = 0;
        for seg in &self.segments {
            let text = match seg {
                Segment::Raw(text) => {
                    let kept = without_values(text, at, &values);
                    at += text.len();
                    kept
                }
                Segment::Block(b) => {
                    if !para.is_empty() {
                        break;
                    }
                    at += b.raw.len();
                    continue;
                }
            };
            let mut lines = text.split_inclusive('\n').peekable();
            if skip_front {
                // The front matter opens the first raw segment.
                lines.next();
                for l in lines.by_ref() {
                    if strip_eol(l) == "---" {
                        break;
                    }
                }
                skip_front = false;
            }
            for l in lines {
                if let Some((ch, n)) = fence {
                    if closes(l, ch, n) {
                        fence = None;
                    }
                    continue;
                }
                if let Some((ch, n, _)) = open_fence(l) {
                    if !para.is_empty() {
                        return Some(para.join(" "));
                    }
                    fence = Some((ch, n));
                    continue;
                }
                let t = strip_eol(l).trim();
                if t.is_empty() {
                    if !para.is_empty() {
                        return Some(para.join(" "));
                    }
                } else if !t.starts_with('#') {
                    para.push(t.to_owned());
                }
            }
        }
        (!para.is_empty()).then(|| para.join(" "))
    }
}
