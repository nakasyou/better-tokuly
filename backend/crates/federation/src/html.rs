//! Another server's HTML (a post's `content`, an actor's `summary`) as
//! plain text and links. Pure functions, no I/O.
//!
//! The HTML is parsed as a browser parses it (html5ever, through scraper):
//! entities, unclosed and misnested tags, comments and raw-text elements
//! are the specification's, not ours. Of what it builds nothing of the
//! markup survives: tags are dropped and only their meaning for reading is
//! kept — paragraphs (`<p>`, `<div>`, headings, list items,
//! quotes), line breaks (`<br>`) and links (`<a href>` with an `http(s)`
//! URL; the label is its text). What a browser would never show is dropped
//! with everything inside it (`<script>`, `<style>`, `<template>`, `<head>`
//! …), and so is every attribute but a link's `href` — event handlers,
//! styles and classes mean nothing here. Entities are decoded once; the
//! result is text the clients render as text, never as HTML.
//!
//! A post ([`read_post`]) also shows where its links go: a label that reads
//! like an address of another site becomes the real address, and a link
//! off its author's server says its host after the label. Its size is
//! capped with the links' addresses counted.
use ego_tree::iter::Edge;
use icu_properties::{CodePointSetData, props::BidiControl};
use scraper::{Html, Node};
use url::Url;

use crate::notes::RemoteEmoji;

/// One piece of a paragraph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inline {
    /// Plain text; `\n` is a line break.
    Text(String),
    Link {
        url: String,
        label: String,
    },
    /// A custom emoji of the post's server ([`emojify`]): `:name:` in the
    /// text, its picture at `url` there.
    Emoji {
        name: String,
        url: String,
    },
}

/// A text read out of HTML: its paragraphs, and the same as plain text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Text {
    pub paragraphs: Vec<Vec<Inline>>,
    pub plain: String,
}

/// The longest text kept of a post, in characters, the links' addresses
/// counted (the rest is cut with `…`).
pub const MAX_TEXT_CHARS: usize = 5000;
/// The most of an HTML text that is parsed; the rest is not read. A post's
/// text is capped at [`MAX_TEXT_CHARS`] anyway, and the parsing algorithm
/// takes time that grows with the square of the nesting depth (the
/// specification checks the stack of open elements for each tag; browsers
/// cap the depth, html5ever does not): the cap keeps every input cheap.
pub const MAX_HTML_BYTES: usize = 32 * 1024;
/// The longest link kept as a link (longer ones stay text).
const MAX_LINK_BYTES: usize = 2048;

/// Elements whose content is never text to read.
const HIDDEN: &[&str] = &[
    "script",
    "style",
    "template",
    "head",
    "title",
    "noscript",
    "iframe",
    "object",
    "embed",
    "svg",
    "math",
    "textarea",
    "select",
    "button",
    "video",
    "audio",
    "canvas",
    "picture",
    "map",
    "frame",
    "frameset",
    "noembed",
    "noframes",
    "xmp",
    "plaintext",
];
/// Elements that start and end a paragraph.
const BLOCKS: &[&str] = &[
    "p",
    "div",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "li",
    "ul",
    "ol",
    "blockquote",
    "pre",
    "section",
    "article",
    "header",
    "footer",
    "aside",
    "table",
    "tr",
    "hr",
    "dl",
    "dt",
    "dd",
    "figure",
    "figcaption",
];

/// Characters never kept from another server's text: controls (but the
/// line break) and the bidirectional controls (Unicode's Bidi_Control: marks,
/// embeddings, overrides and isolates) that make text read as something else.
fn is_unwanted(c: char) -> bool {
    (c.is_control() && c != '\n') || CodePointSetData::new::<BidiControl>().contains(c)
}

/// An `http(s)` URL with a host, as a link may point to.
fn link_url(href: &str) -> Option<String> {
    if href.len() > MAX_LINK_BYTES {
        return None;
    }
    let url = Url::parse(href.trim()).ok()?;
    (matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none())
    .then(|| url.to_string())
}

/// Builds the paragraphs while the HTML is read.
#[derive(Default)]
struct Builder {
    paragraphs: Vec<Vec<Inline>>,
    current: Vec<Inline>,
    /// Whitespace was seen since the last character.
    space: bool,
    /// The link being read: its URL and label so far.
    link: Option<(String, String)>,
}

impl Builder {
    fn push_text(&mut self, text: &str) {
        for c in text.chars() {
            if c.is_whitespace() {
                self.space = true;
                continue;
            }
            if is_unwanted(c) {
                continue;
            }
            let pending_space = std::mem::take(&mut self.space) && !self.at_line_start();
            let target = match &mut self.link {
                Some((_, label)) => label,
                None => {
                    if !matches!(self.current.last(), Some(Inline::Text(_))) {
                        self.current.push(Inline::Text(String::new()));
                    }
                    let Some(Inline::Text(text)) = self.current.last_mut() else { unreachable!() };
                    text
                }
            };
            if pending_space {
                target.push(' ');
            }
            target.push(c);
        }
    }

    fn at_line_start(&self) -> bool {
        match (&self.link, self.current.last()) {
            (Some((_, label)), _) => label.is_empty() && self.current.is_empty(),
            (None, None) => true,
            (None, Some(Inline::Text(text))) => text.is_empty() || text.ends_with('\n'),
            (None, Some(Inline::Link { .. } | Inline::Emoji { .. })) => false,
        }
    }

    fn line_break(&mut self) {
        self.end_link();
        self.space = false;
        match self.current.last_mut() {
            Some(Inline::Text(text)) => text.push('\n'),
            _ => self.current.push(Inline::Text("\n".into())),
        }
    }

    fn start_link(&mut self, href: Option<String>) {
        self.end_link();
        if let Some(url) = href.as_deref().and_then(link_url) {
            // The space before the link belongs to the text before it.
            if std::mem::take(&mut self.space) && !self.at_line_start() {
                match self.current.last_mut() {
                    Some(Inline::Text(text)) => text.push(' '),
                    _ => self.current.push(Inline::Text(" ".into())),
                }
            }
            self.link = Some((url, String::new()));
        }
    }

    fn end_link(&mut self) {
        if let Some((url, label)) = self.link.take() {
            let label = if label.is_empty() { url.clone() } else { label };
            self.current.push(Inline::Link { url, label });
        }
    }

    fn end_paragraph(&mut self) {
        self.end_link();
        self.space = false;
        // A paragraph does not end in line breaks, and an empty one is none.
        while let Some(Inline::Text(text)) = self.current.last_mut() {
            let trimmed = text.trim_end_matches('\n').len();
            text.truncate(trimmed);
            if !text.is_empty() {
                break;
            }
            self.current.pop();
        }
        if !self.current.is_empty() {
            self.paragraphs.push(std::mem::take(&mut self.current));
        }
    }

    fn finish(mut self) -> Vec<Vec<Inline>> {
        self.end_paragraph();
        self.paragraphs
    }
}

/// Cuts the paragraphs to [`MAX_TEXT_CHARS`] (a link costs its label and its
/// address) and writes the plain text.
fn cap(paragraphs: Vec<Vec<Inline>>) -> Text {
    let mut left = MAX_TEXT_CHARS;
    let mut kept = Vec::new();
    'paragraphs: for paragraph in paragraphs {
        let mut pieces = Vec::new();
        for piece in paragraph {
            let len = match &piece {
                Inline::Text(text) => text.chars().count(),
                Inline::Link { label, url } => label.chars().count() + url.chars().count(),
                Inline::Emoji { name, .. } => name.chars().count() + 2,
            };
            if len > left {
                if let Inline::Text(text) = piece {
                    pieces.push(Inline::Text(text.chars().take(left).collect::<String>() + "…"));
                } else {
                    pieces.push(Inline::Text("…".into()));
                }
                kept.push(pieces);
                break 'paragraphs;
            }
            left -= len;
            pieces.push(piece);
        }
        kept.push(pieces);
    }
    let plain = kept
        .iter()
        .map(|paragraph| {
            paragraph
                .iter()
                .map(|piece| match piece {
                    Inline::Text(text) => text.clone(),
                    Inline::Link { label, .. } => label.clone(),
                    Inline::Emoji { name, .. } => format!(":{name}:"),
                })
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    Text { paragraphs: kept, plain }
}

/// Reads another server's HTML.
pub fn read(html: &str) -> Text {
    cap(paragraphs(html))
}

/// Reads a post of an account on `author_host` (`host[:port]`), its links
/// showing where they go.
pub fn read_post(html: &str, author_host: &str) -> Text {
    cap(paragraphs(html).into_iter().map(|paragraph| show_targets(paragraph, author_host)).collect())
}

/// The text with the `:name:`s of `emojis` (the post's own, from its `tag`)
/// as emoji; any other colon stays text. The plain text keeps `:name:`.
pub fn emojify(mut text: Text, emojis: &[RemoteEmoji]) -> Text {
    if emojis.is_empty() {
        return text;
    }
    for paragraph in &mut text.paragraphs {
        *paragraph = std::mem::take(paragraph)
            .into_iter()
            .flat_map(|piece| match piece {
                Inline::Text(text) => split_emojis(&text, emojis),
                other => vec![other],
            })
            .collect();
    }
    text
}

fn split_emojis(text: &str, emojis: &[RemoteEmoji]) -> Vec<Inline> {
    let mut out = Vec::new();
    let mut plain = String::new();
    let mut rest = text;
    while let Some(start) = rest.find(':') {
        let after = &rest[start + 1..];
        let found = after.find(':').and_then(|end| {
            let name = &after[..end];
            emojis.iter().find(|emoji| emoji.name == name).map(|emoji| (end, emoji))
        });
        match found {
            Some((end, emoji)) => {
                plain.push_str(&rest[..start]);
                if !plain.is_empty() {
                    out.push(Inline::Text(std::mem::take(&mut plain)));
                }
                out.push(Inline::Emoji { name: emoji.name.clone(), url: emoji.url.clone() });
                rest = &after[end + 1..];
            }
            // Not an emoji: the colon is text, and the next one may open one.
            None => {
                plain.push_str(&rest[..=start]);
                rest = after;
            }
        }
    }
    plain.push_str(rest);
    if !plain.is_empty() {
        out.push(Inline::Text(plain));
    }
    out
}

/// `host[:port]` of a URL.
fn authority_of(url: &Url) -> Option<String> {
    let host = url.host_str()?.to_ascii_lowercase();
    Some(match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host,
    })
}

/// The host a link's label names, when it reads like an address
/// (`example.com/x`, `https://example.com`); `None` for words.
fn named_host(label: &str) -> Option<String> {
    let label = label.trim().trim_end_matches('…');
    if label.is_empty() || label.contains(char::is_whitespace) || !label.contains('.') {
        return None;
    }
    let with_scheme =
        if label.contains("://") { label.to_owned() } else { format!("https://{}", label.trim_start_matches("//")) };
    let url = Url::parse(&with_scheme).ok()?;
    // `bank.example@evil.example` names evil.example but reads as bank.example: it names no
    // host it can be trusted to name (an empty one, which no link goes to).
    if !url.username().is_empty() || url.password().is_some() {
        return Some(String::new());
    }
    authority_of(&url).filter(|host| host.contains('.'))
}

/// Whether a host is written with letters that only look like ASCII ones
/// may be (an internationalised name, kept as `xn--…`).
fn international(host: &str) -> bool {
    host.split(['.', ':']).any(|part| part.starts_with("xn--"))
}

/// Makes a paragraph's links say where they go: a label naming another host
/// than its target becomes the target itself; a link to a host other than
/// the author's own is followed by that host (`ラベル (example.org)`).
fn show_targets(paragraph: Vec<Inline>, author_host: &str) -> Vec<Inline> {
    let mut out = Vec::with_capacity(paragraph.len());
    for piece in paragraph {
        let Inline::Link { url, label } = piece else {
            out.push(piece);
            continue;
        };
        let Some(target) = Url::parse(&url).ok().and_then(|parsed| authority_of(&parsed)) else { continue };
        match named_host(&label) {
            Some(named)
                if named.strip_prefix("www.").unwrap_or(&named) == target.strip_prefix("www.").unwrap_or(&target) =>
            {
                out.push(Inline::Link { url, label });
                // A label in letters that look like others' (`bаnk.example`, a Cyrillic а) names
                // its own host faithfully but reads as another: the host follows as it is spelt.
                if international(&target) && !target.eq_ignore_ascii_case(author_host) {
                    out.push(Inline::Text(format!(" ({target})")));
                }
            }
            // It reads like an address, of another site: show the real one.
            Some(_) => out.push(Inline::Link { label: url.clone(), url }),
            None if target.eq_ignore_ascii_case(author_host) => out.push(Inline::Link { url, label }),
            None => {
                out.push(Inline::Link { url, label });
                out.push(Inline::Text(format!(" ({target})")));
            }
        }
    }
    out
}

/// The paragraphs of `html` (its first [`MAX_HTML_BYTES`]), read by the HTML parsing algorithm of the
/// specification (html5ever, through scraper): what a browser would build,
/// entities decoded, then walked without recursion (a deeply nested input
/// does not exhaust the stack).
fn paragraphs(html: &str) -> Vec<Vec<Inline>> {
    let end = html.floor_char_boundary(MAX_HTML_BYTES);
    let document = Html::parse_fragment(&html[..end]);
    let mut out = Builder::default();
    // Elements open inside a hidden one (itself included).
    let mut hidden = 0usize;
    for edge in document.tree.root().traverse() {
        match edge {
            Edge::Open(node) => match node.value() {
                Node::Element(element) => {
                    let name = element.name();
                    if hidden > 0 || HIDDEN.contains(&name) {
                        hidden += 1;
                        continue;
                    }
                    match name {
                        "br" => out.line_break(),
                        "a" => out.start_link(element.attr("href").map(str::to_owned)),
                        _ if BLOCKS.contains(&name) => out.end_paragraph(),
                        _ => {}
                    }
                }
                Node::Text(text) if hidden == 0 => out.push_text(text),
                _ => {}
            },
            Edge::Close(node) => {
                if let Node::Element(element) = node.value() {
                    if hidden > 0 {
                        hidden -= 1;
                        continue;
                    }
                    match element.name() {
                        "a" => out.end_link(),
                        name if BLOCKS.contains(&name) => out.end_paragraph(),
                        _ => {}
                    }
                }
            }
        }
    }
    out.finish()
}

/// Another server's HTML as one line of plain text, at most `max` characters
/// (an actor's profile text).
pub fn plain(html: &str, max: usize) -> String {
    let text = read(html).plain;
    let mut out: String = text.chars().take(max).collect();
    if text.chars().count() > max {
        out.push('…');
    }
    out
}

/// A plain text as one short line: whitespace runs made one space, at most
/// `max` characters (a notification's quote).
pub fn excerpt(text: &str, max: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out: String = line.chars().take(max).collect();
    if line.chars().count() > max {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_posts_own_emoji_are_drawn_and_nothing_else() {
        let blob = RemoteEmoji { name: "blobcat".into(), url: "https://m.example/emoji/blobcat.png".into() };
        let text = emojify(
            read_post("<p>やっほー:blobcat: 12:30 :unknown: :blobcat::blobcat:</p>", "m.example"),
            std::slice::from_ref(&blob),
        );
        let emoji = || Inline::Emoji { name: "blobcat".into(), url: blob.url.clone() };
        assert_eq!(
            text.paragraphs[0],
            [Inline::Text("やっほー".into()), emoji(), Inline::Text(" 12:30 :unknown: ".into()), emoji(), emoji(),]
        );
        assert_eq!(text.plain, "やっほー:blobcat: 12:30 :unknown: :blobcat::blobcat:", "plain text keeps the codes");
        // Without emoji of its own, a post's colons are text.
        assert_eq!(
            emojify(read_post("<p>:blobcat:</p>", "m.example"), &[]).paragraphs[0],
            [Inline::Text(":blobcat:".into())]
        );
    }

    fn text(value: &str) -> Inline {
        Inline::Text(value.into())
    }

    fn link(url: &str, label: &str) -> Inline {
        Inline::Link { url: url.into(), label: label.into() }
    }

    #[test]
    fn paragraphs_breaks_and_links_are_kept() {
        let read = read(
            r#"<p>こんにちは<br>二行目 &amp; <b>太字</b></p><p><a href="https://m.example/@bob" class="u-url mention">@<span>bob</span></a> 見て <a href="https://x.example/a?b=1&amp;c=2" rel="nofollow">https://x.example/a…</a></p>"#,
        );
        assert_eq!(
            read.paragraphs,
            [
                vec![text("こんにちは\n二行目 & 太字")],
                vec![
                    link("https://m.example/@bob", "@bob"),
                    text(" 見て "),
                    link("https://x.example/a?b=1&c=2", "https://x.example/a…")
                ],
            ]
        );
        assert_eq!(read.plain, "こんにちは\n二行目 & 太字\n\n@bob 見て https://x.example/a…");
    }

    #[test]
    fn scripts_styles_and_handlers_leave_nothing() {
        let read = read(
            r#"<script>alert(1)</script><style>p{display:none}</style><p onclick="alert(2)" style="color:red">ok<img src=x onerror="alert(3)"></p><template><p>hidden</p></template><svg><script>alert(4)</script></svg><!-- <p>comment</p> -->"#,
        );
        assert_eq!(read.paragraphs, [vec![text("ok")]]);
        assert!(!read.plain.contains("alert"));
        // Raw text ends where a browser ends it.
        assert_eq!(read_plain("<noscript><noscript>a</noscript>b</noscript>c"), "bc");
        // A hidden element that never ends hides the rest.
        assert_eq!(read_plain("ok<script>alert(1)"), "ok");
    }

    fn read_plain(html: &str) -> String {
        read(html).plain
    }

    #[test]
    fn only_web_links_are_links() {
        for href in [
            "javascript:alert(1)",
            "JaVaScRiPt:alert(1)",
            "data:text/html,<script>",
            "vbscript:x",
            "/relative",
            "https://user:pw@x.example/",
            "",
        ] {
            let read = read(&format!(r#"<a href="{href}">label</a>"#));
            assert_eq!(read.paragraphs, [vec![text("label")]], "{href}");
        }
        // Entities cannot smuggle a scheme in.
        assert_eq!(read(r#"<a href="&#106;avascript:alert(1)">x</a>"#).paragraphs, [vec![text("x")]]);
        // A link without a label shows its URL.
        assert_eq!(
            read(r#"<a href="https://x.example/"></a>"#).paragraphs,
            [vec![link("https://x.example/", "https://x.example/")]]
        );
    }

    #[test]
    fn markup_in_text_stays_text() {
        // Escaped markup is decoded once into text, never read as tags.
        assert_eq!(read_plain("&lt;script&gt;alert(1)&lt;/script&gt;"), "<script>alert(1)</script>");
        assert_eq!(read_plain("a < b &amp;lt; c"), "a < b &lt; c");
        // Every entity of the specification, and what it does with broken ones.
        assert_eq!(read_plain("&hellip; &mdash; &copy; &#x1F600;"), "… — © 😀");
        assert_eq!(read_plain("x &#0; &#x110000; &bogus; y"), "x \u{FFFD} \u{FFFD} &bogus; y");
        // Direction overrides and controls go.
        assert_eq!(read_plain("evil\u{202E}txt.exe\u{0007}"), "eviltxt.exe");
        // Every Bidi_Control, the marks and the Arabic letter mark too.
        assert_eq!(read_plain("a\u{200E}b\u{200F}c\u{061C}d\u{2067}e\u{2069}"), "abcde");
        // Attribute values may hold `>`.
        assert_eq!(read_plain(r#"<span title="a>b">c</span>"#), "c");
    }

    #[test]
    fn a_tag_that_never_ends_ends_the_text() {
        assert_eq!(read_plain("ok <b"), "ok");
        assert_eq!(read_plain(r#"ok <a href="https://x.example/>more <b>bold</b>"#), "ok");
        // Not a tag: still text (`</ …>` is a comment, as in a browser).
        assert_eq!(read_plain("1 < 2 and 3 <= 4"), "1 < 2 and 3 <= 4");
        assert_eq!(read_plain("a </ b> c"), "a c");
    }

    #[test]
    fn hostile_markup_takes_linear_time() {
        // Each of these made every `<` look to the end of the input again.
        // The parser's own worst cases too: deep nesting, misnested
        // formatting elements, tables, unclosed comments and raw text.
        for unit in [
            "<a",
            "<a x='>'",
            "<a x=\"",
            "</b",
            "<div>",
            "<b>",
            "<a><p>",
            "<b><i></b></i>",
            "<table><tr><td>",
            "<!--",
            "<script>",
            "<p>x",
            "&amp",
            "<select><option>",
        ] {
            let html = unit.repeat(256 * 1024 / unit.len());
            let start = std::time::Instant::now();
            let _ = read(&html);
            assert!(start.elapsed() < std::time::Duration::from_secs(2), "{unit}: {:?}", start.elapsed());
        }
    }

    #[test]
    fn only_the_first_part_of_a_huge_input_is_read() {
        let html = format!("<p>{}</p><p>never read</p>", "a".repeat(MAX_HTML_BYTES));
        assert!(!read_plain(&html).contains("never"));
        // Cut inside a character: still a valid text.
        let html = "あ".repeat(MAX_HTML_BYTES);
        assert!(read_plain(&html).starts_with("あ"));
    }

    #[test]
    fn long_texts_are_cut() {
        let long = "あ".repeat(MAX_TEXT_CHARS + 10);
        let read = read(&format!("<p>{long}</p><p>more</p>"));
        assert_eq!(read.paragraphs.len(), 1);
        assert_eq!(read.plain.chars().count(), MAX_TEXT_CHARS + 1);
        assert!(read.plain.ends_with('…'));
        assert_eq!(plain("<p>abcdef</p>", 3), "abc…");
    }

    #[test]
    fn links_in_posts_say_where_they_go() {
        let post = |html: &str| read_post(html, "m.example").paragraphs;
        // The author's own server (mentions, hashtags): as they are.
        assert_eq!(
            post(r#"<p><a href="https://m.example/@bob">@bob</a></p>"#),
            [vec![link("https://m.example/@bob", "@bob")]]
        );
        // Words leading elsewhere: the host follows.
        assert_eq!(
            post(r#"<p><a href="https://evil.example/login">ここ</a></p>"#),
            [vec![link("https://evil.example/login", "ここ"), text(" (evil.example)")]]
        );
        // A label that reads like another site's address shows the real one.
        assert_eq!(
            post(r#"<p><a href="https://evil.example/login">https://bank.example/login</a></p>"#),
            [vec![link("https://evil.example/login", "https://evil.example/login")]]
        );
        assert_eq!(
            post(r#"<p><a href="https://evil.example/">bank.example</a></p>"#),
            [vec![link("https://evil.example/", "https://evil.example/")]]
        );
        // A shortened label of the same site stays.
        assert_eq!(
            post(r#"<p><a href="https://www.example.org/a/long/path">example.org/a/lo…</a></p>"#),
            [vec![link("https://www.example.org/a/long/path", "example.org/a/lo…")]]
        );
        assert_eq!(post("<p>ok</p>"), read("<p>ok</p>").paragraphs);
    }

    #[test]
    fn a_label_cannot_borrow_another_sites_name() {
        let post = |html: &str| read_post(html, "m.example").paragraphs;
        // The part before `@` is a user name, not the host: the real address shows.
        assert_eq!(
            post(r#"<p><a href="https://evil.example/login">https://bank.example@evil.example/login</a></p>"#),
            [vec![link("https://evil.example/login", "https://evil.example/login")]]
        );
        assert_eq!(
            post(r#"<p><a href="https://evil.example/">bank.example:pw@evil.example</a></p>"#),
            [vec![link("https://evil.example/", "https://evil.example/")]]
        );
        // Letters that look like ASCII ones (a Cyrillic а): the host follows as it is spelt.
        assert_eq!(
            post(r#"<p><a href="https://bаnk.example/login">bаnk.example/login</a></p>"#),
            [vec![link("https://xn--bnk-6cd.example/login", "bаnk.example/login"), text(" (xn--bnk-6cd.example)")]]
        );
        // A port is part of where a link goes.
        assert_eq!(
            post(r#"<p><a href="https://bank.example:8443/">bank.example</a></p>"#),
            [vec![link("https://bank.example:8443/", "https://bank.example:8443/")]]
        );
    }

    #[test]
    fn link_addresses_count_towards_the_size() {
        let long = format!("https://x.example/{}", "a".repeat(2000));
        let html = format!(r#"<p><a href="{long}">1</a><a href="{long}">2</a><a href="{long}">3</a></p>"#);
        let read = read(&html);
        let links = read.paragraphs[0].iter().filter(|piece| matches!(piece, Inline::Link { .. })).count();
        assert_eq!(links, 2, "the third would go past the cap");
        assert!(read.plain.ends_with('…'));
    }
}
