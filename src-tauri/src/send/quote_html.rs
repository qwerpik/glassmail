use std::collections::HashSet;

use dom_query::{Document, NodeRef};
use percent_encoding::percent_decode_str;

use super::escape_markup;

pub(super) struct CleanQuote {
    pub html: String,
    pub cids: HashSet<String>,
}

/// Parse as HTML and emit only allowed elements, attributes and URLs.
pub(super) fn clean(html: &str) -> CleanQuote {
    const TAGS: &[&str] = &[
        "a", "abbr", "b", "blockquote", "br", "caption", "center", "code", "col", "colgroup", "dd", "del",
        "div", "dl", "dt", "em", "font", "h1", "h2", "h3", "h4", "h5", "h6", "hr", "i", "img", "ins",
        "li", "ol", "p", "pre", "s", "small", "span", "strong", "sub", "sup", "table", "tbody", "td",
        "tfoot", "th", "thead", "tr", "u", "ul",
    ];
    const DROP: &[&str] = &[
        "embed", "form", "iframe", "noscript", "object", "script", "style", "template", "textarea",
    ];
    const VOID: &[&str] = &["br", "col", "hr", "img"];
    const ATTRS: &[&str] = &[
        "align", "alt", "bgcolor", "border", "cellpadding", "cellspacing", "color", "colspan", "dir",
        "face", "height", "rowspan", "size", "span", "title", "valign", "width",
    ];

    enum Visit<'a> {
        Node(NodeRef<'a>),
        Close(&'static str),
    }

    let doc = Document::from(html);
    let mut quote = CleanQuote { html: String::new(), cids: HashSet::new() };
    let Some(body) = doc.body() else { return quote };
    let mut pending = Vec::new();
    pending.extend(body.children_it(true).map(Visit::Node));
    while let Some(visit) = pending.pop() {
        let node = match visit {
            Visit::Close(tag) => {
                quote.html.push_str("</");
                quote.html.push_str(tag);
                quote.html.push('>');
                continue;
            }
            Visit::Node(node) => node,
        };
        if node.is_text() {
            quote.html.push_str(&escape_markup(&node.text()));
            continue;
        }
        let Some(name) = node.qual_name_ref() else { continue };
        let tag = name.local.as_ref();
        if name.ns.as_ref() != "http://www.w3.org/1999/xhtml" || DROP.contains(&tag) {
            continue;
        }
        let Some(tag) = TAGS.iter().copied().find(|known| *known == tag) else {
            pending.extend(node.children_it(true).map(Visit::Node));
            continue;
        };
        let mut src = None;
        if tag == "img" {
            let raw = node.attr("src").unwrap_or_default();
            let Some((source, cid)) = image_source(raw.trim()) else {
                quote.html.push_str(&escape_markup(&node.attr("alt").unwrap_or_default()));
                continue;
            };
            if let Some(cid) = cid {
                quote.cids.insert(cid);
            }
            src = Some(source);
        }
        quote.html.push('<');
        quote.html.push_str(tag);
        for attr in node.attrs() {
            let name = attr.name.local.as_ref();
            let value = attr.value.as_ref();
            if attr.name.ns.as_ref().is_empty() && (ATTRS.contains(&name) || (tag == "a" && name == "href" && safe_link(value))) {
                attribute(&mut quote.html, name, value);
            }
        }
        if let Some(src) = src {
            attribute(&mut quote.html, "src", &src);
        }
        quote.html.push('>');
        if !VOID.contains(&tag) {
            pending.push(Visit::Close(tag));
            pending.extend(node.children_it(true).map(Visit::Node));
        }
    }
    quote
}

fn attribute(html: &mut String, name: &str, value: &str) {
    html.push(' ');
    html.push_str(name);
    html.push_str("=\"");
    html.push_str(&escape_markup(value));
    html.push('"');
}

fn safe_link(value: &str) -> bool {
    !value.chars().any(char::is_control)
        && value.trim().split_once(':').is_some_and(|(scheme, _)| {
            ["http", "https", "mailto"].iter().any(|allowed| scheme.eq_ignore_ascii_case(allowed))
        })
}

fn image_source(src: &str) -> Option<(String, Option<String>)> {
    let (scheme, value) = src.split_once(':')?;
    if scheme.eq_ignore_ascii_case("cid")
        && !value.is_empty()
    {
        let cid = percent_decode_str(value).decode_utf8().ok()?;
        if [value, &cid].iter().all(|value| {
            value.bytes().all(|c| c.is_ascii_graphic() && !b"<>\"'\\".contains(&c))
        }) {
            return Some((format!("cid:{value}"), Some(cid.into_owned())));
        }
    }
    if scheme.eq_ignore_ascii_case("data") {
        let (mime, bytes) = value.split_once(',')?;
        if let Some(kind) = mime.to_ascii_lowercase().strip_suffix(";base64")
            && raster(kind)
            && !bytes.is_empty()
            && bytes.bytes().all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b))
        {
            return Some((src.to_string(), None));
        }
    }
    None
}

pub(super) fn raster(mime: &str) -> bool {
    matches!(mime, "image/avif" | "image/bmp" | "image/gif" | "image/jpeg" | "image/jpg" | "image/png" | "image/tiff" | "image/webp" | "image/x-icon")
}
