//! HTML5 is parsed, never served. Build a small, inert reading view and a
//! searchable text representation from exactly the same visible nodes.
use ego_tree::NodeRef;
use scraper::{node::Node, Html};
use std::fmt::Write as _;

pub const HTML_LIMIT: usize = 8 * 1024 * 1024;
pub const TEXT_LIMIT: usize = 16 * 1024 * 1024;
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}
pub fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char)
        } else {
            write!(out, "%{b:02X}").unwrap();
        }
    }
    out
}
pub fn decode(s: &str, plus: bool) -> Option<String> {
    let raw = s.as_bytes();
    let mut i = 0;
    let mut out = Vec::with_capacity(raw.len());
    while i < raw.len() {
        match raw[i] {
            b'%' => {
                let hi = (*raw.get(i + 1)? as char).to_digit(16)?;
                let lo = (*raw.get(i + 2)? as char).to_digit(16)?;
                out.push((hi * 16 + lo) as u8);
                i += 3;
            }
            b'+' if plus => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out)
        .ok()
        .filter(|v| !v.chars().any(char::is_control))
}

fn fragment(s: &str) -> String {
    // Stable inert ASCII id. A prefix prevents archive ids from colliding
    // with application elements. No untrusted CSS or attribute names.
    let mut out = String::from("fd-");
    for b in s.bytes() {
        write!(out, "{b:02x}").unwrap();
    }
    out
}
pub fn local_target(base: &str, href: &str, image: bool) -> Option<String> {
    let raw = href.trim();
    if raw.is_empty() || raw.len() > 4096 || raw.chars().any(char::is_control) {
        return None;
    }
    let (path_hash, hash) = raw
        .split_once('#')
        .map_or((raw, None), |(a, b)| (a, Some(b)));
    let path = decode(path_hash.split('?').next()?, false)?;
    if path.is_empty() && image {
        return None;
    }
    if path.starts_with("//") || path.contains('\\') || path.split('/').next()?.contains(':') {
        return None;
    }
    let key = if path.is_empty() {
        base.to_owned()
    } else {
        let mut pieces: Vec<&str> = Vec::new();
        if !path.starts_with('/') {
            if let Some((dir, _)) = base.rsplit_once('/') {
                pieces.extend(dir.split('/'));
            }
        }
        for piece in path.split('/') {
            match piece {
                "" | "." => {}
                ".." => {
                    pieces.pop()?;
                }
                _ => pieces.push(piece),
            }
        }
        if pieces.is_empty() {
            return None;
        }
        pieces.join("/")
    };
    let route = if image { "/asset?p=" } else { "/article?p=" };
    let mut result = format!("{route}{}", enc(&key));
    if !image {
        if let Some(hash) = hash {
            if !hash.is_empty() {
                result.push('#');
                result.push_str(&fragment(&decode(hash, false)?));
            }
        }
    }
    Some(result)
}

pub fn mime_base(m: &str) -> &str {
    m.split(';').next().unwrap_or("").trim()
}
pub fn is_html(m: &str) -> bool {
    let m = mime_base(m);
    m.eq_ignore_ascii_case("text/html") || m.eq_ignore_ascii_case("application/xhtml+xml")
}
pub fn is_plain(m: &str) -> bool {
    mime_base(m).eq_ignore_ascii_case("text/plain")
        || mime_base(m).eq_ignore_ascii_case("text/markdown")
}
pub fn is_article(m: &str) -> bool {
    is_html(m) || is_plain(m)
}
pub fn normalized(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
fn block(tag: &str) -> bool {
    matches!(
        tag,
        "h1" | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "p"
            | "div"
            | "section"
            | "main"
            | "article"
            | "aside"
            | "header"
            | "footer"
            | "li"
            | "ul"
            | "ol"
            | "dd"
            | "dt"
            | "dl"
            | "br"
            | "hr"
            | "pre"
            | "table"
            | "tr"
            | "td"
            | "th"
            | "figcaption"
            | "figure"
            | "blockquote"
    )
}
fn kept(tag: &str) -> bool {
    matches!(
        tag,
        "h1" | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "p"
            | "div"
            | "section"
            | "strong"
            | "b"
            | "em"
            | "i"
            | "u"
            | "s"
            | "small"
            | "sub"
            | "sup"
            | "code"
            | "pre"
            | "kbd"
            | "blockquote"
            | "ol"
            | "ul"
            | "li"
            | "dl"
            | "dd"
            | "dt"
            | "table"
            | "thead"
            | "tbody"
            | "tr"
            | "td"
            | "th"
            | "caption"
            | "figure"
            | "figcaption"
            | "span"
            | "abbr"
            | "ruby"
            | "rt"
    )
}
pub struct Doc {
    pub html: String,
    pub text: String,
}
struct Work<'a> {
    displayed_title: Option<&'a str>,
    seen_heading: bool,
    path: &'a str,
    view: bool,
    doc: Doc,
}
impl Work<'_> {
    fn walk(&mut self, node: NodeRef<'_, Node>, depth: usize) {
        // Independent of parser recursion; nesting beyond this point is ignored.
        if depth > 192 {
            return;
        }
        let elem = match node.value() {
            Node::Text(t) => {
                self.doc.text.push_str(t);
                if self.view {
                    self.doc.html.push_str(&escape(t));
                }
                return;
            }
            Node::Element(e) => Some(e),
            Node::Document | Node::Fragment => None,
            _ => return,
        };
        let tag = elem.map_or("", |e| e.name());
        if matches!(
            tag,
            "head"
                | "script"
                | "style"
                | "iframe"
                | "frame"
                | "object"
                | "embed"
                | "svg"
                | "math"
                | "canvas"
                | "template"
                | "noscript"
                | "audio"
                | "video"
                | "form"
                | "input"
                | "button"
                | "select"
                | "textarea"
        ) {
            return;
        }
        if let Some(e) = elem {
            if e.attr("hidden").is_some() || e.attr("aria-hidden") == Some("true") {
                return;
            }
        }
        // The application already supplies the article title; avoid repeating
        // a matching archive heading and a lone self-link used for navigation.
        if self.view && matches!(tag, "h1" | "nav") {
            if let Some(shown) = self.displayed_title {
                let first_h1 = tag == "h1" && !self.seen_heading;
                if tag == "h1" {
                    self.seen_heading = true;
                }
                if first_h1 || tag == "nav" {
                    let mut text = String::new();
                    for child in node.descendants() {
                        if let Node::Text(t) = child.value() {
                            text.push_str(t);
                        }
                    }
                    if normalized(&text) == normalized(shown) {
                        let self_link = if tag == "nav" {
                            let mut anchors = node
                                .descendants()
                                .filter_map(|n| n.value().as_element())
                                .filter(|e| e.name() == "a");
                            let href = anchors
                                .next()
                                .and_then(|a| a.attr("href"))
                                .and_then(|a| local_target(self.path, a, false));
                            href == Some(format!("/article?p={}", enc(self.path)))
                                && anchors.next().is_none()
                        } else {
                            false
                        };
                        if first_h1 || self_link {
                            if let Some(id) = elem
                                .and_then(|e| e.attr("id"))
                                .filter(|s| !s.is_empty() && s.len() <= 1024)
                            {
                                write!(self.doc.html, "<span id=\"{}\"></span>", fragment(id))
                                    .unwrap();
                            }
                            return;
                        }
                    }
                }
            }
        }
        let divider = block(tag);
        if divider {
            self.doc.text.push('\n');
        }
        let mut emitted = None;
        if let Some(e) = elem {
            if tag == "img" {
                if let Some(alt) = e.attr("alt").filter(|s| !s.is_empty()) {
                    self.doc.text.push(' ');
                    self.doc.text.push_str(alt);
                    self.doc.text.push(' ');
                }
                if self.view {
                    if let Some(src) = e.attr("src").and_then(|s| local_target(self.path, s, true))
                    {
                        write!(
                            self.doc.html,
                            "<img loading=\"lazy\" decoding=\"async\" src=\"{}\" alt=\"{}\">",
                            escape(&src),
                            escape(e.attr("alt").unwrap_or(""))
                        )
                        .unwrap();
                    } else if let Some(alt) = e.attr("alt").filter(|s| !s.is_empty()) {
                        write!(self.doc.html, "<span class=\"alt\">{}</span>", escape(alt))
                            .unwrap();
                    }
                }
                return;
            }
            if self.view {
                if let Some(id) = e.attr("id").filter(|s| !s.is_empty() && s.len() <= 1024) {
                    write!(self.doc.html, "<span id=\"{}\"></span>", fragment(id)).unwrap();
                }
                if tag == "br" || tag == "hr" {
                    write!(self.doc.html, "<{tag}>").unwrap();
                } else if tag == "a" {
                    if let Some(link) = e
                        .attr("href")
                        .and_then(|s| local_target(self.path, s, false))
                    {
                        write!(self.doc.html, "<a href=\"{}\">", escape(&link)).unwrap();
                        emitted = Some(tag);
                    }
                } else if kept(tag) {
                    write!(self.doc.html, "<{tag}>").unwrap();
                    emitted = Some(tag);
                }
            }
        }
        for child in node.children() {
            self.walk(child, depth + 1);
        }
        if let Some(t) = emitted {
            write!(self.doc.html, "</{t}>").unwrap();
        }
        if divider {
            self.doc.text.push('\n');
        }
    }
}
pub fn document(path: &str, mime: &str, bytes: &[u8], view: bool) -> Option<Doc> {
    document_for(path, mime, bytes, view, None)
}
pub fn document_for(
    path: &str,
    mime: &str,
    bytes: &[u8],
    view: bool,
    displayed_title: Option<&str>,
) -> Option<Doc> {
    if is_html(mime) {
        if bytes.len() > HTML_LIMIT {
            return None;
        }
        let dom = Html::parse_document(&String::from_utf8_lossy(bytes));
        let mut w = Work {
            displayed_title,
            seen_heading: false,
            path,
            view,
            doc: Doc {
                html: String::new(),
                text: String::new(),
            },
        };
        w.walk(dom.tree.root(), 0);
        Some(w.doc)
    } else if is_plain(mime) {
        if bytes.len() > TEXT_LIMIT {
            return None;
        }
        let text = String::from_utf8_lossy(bytes).into_owned();
        Some(Doc {
            html: if view {
                format!("<pre class=\"plain\">{}</pre>", escape(&text))
            } else {
                String::new()
            },
            text,
        })
    } else {
        None
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn routes_relative_and_fragments() {
        assert_eq!(
            local_target("C/Dir/File", "../Picture%20One.png", true).unwrap(),
            "/asset?p=C%2FPicture%20One.png"
        );
        assert_eq!(
            local_target("A/B", "#É", false).unwrap(),
            "/article?p=A%2FB#fd-c389"
        );
        assert_eq!(
            local_target("A/B", "/C/Home", false).unwrap(),
            "/article?p=C%2FHome"
        );
        assert!(local_target("A", "../Outside", false).is_none());
        assert!(local_target("A", "%2F%2Fexample.org/x", false).is_none());
        assert!(local_target("A", "https://example.org/", false).is_none());
    }
    #[test]
    fn archive_markup_is_inert() {
        let a=document("C/X","text/html",br#"<title>private</title><h2 id="one">Hello</h2><p>water <b>cycle</b></p><script>hidden()</script><a href="javascript:bad()" onclick="bad()">label</a><img src="https://invalid.example/x" alt="diagram"><a href="Second">Next</a>"#,true).unwrap();
        assert_eq!(normalized(&a.text), "Hello water cycle label diagram Next");
        assert!(a.html.contains("/article?p=C%2FSecond"));
        for x in [
            "hidden()",
            "onclick",
            "<script",
            "invalid.example",
            "javascript:",
            "private",
        ] {
            assert!(!a.html.contains(x));
        }
    }
    #[test]
    fn encoded_path_round_trip() {
        let path = "Ü/в+ #?%";
        assert_eq!(decode(&enc(path), true).unwrap(), path);
        assert!(decode("%00", false).is_none());
    }
}
