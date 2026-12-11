//! A readable view of an HTML response (the Preview tab), with no web engine: the page is cut
//! into blocks (headings, paragraphs, list items, code, quotes, tables) with bold, italic, code
//! and link runs, then drawn with plain egui labels. Scripts, styles and the page head are left
//! out, nothing is fetched, and links open in the system browser only when clicked.
use crate::theme::{self, p};
use eframe::egui::{self, RichText, Ui};

/// Most blocks kept from one page (the rest is cut, with a note).
const MAX_BLOCKS: usize = 4000;

/// A run of text with one style.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Span {
    /// The text (spaces already collapsed outside <pre>).
    pub text: String,
    /// Inside <b> or <strong>.
    pub bold: bool,
    /// Inside <i> or <em>.
    pub italic: bool,
    /// Inside <code>, <kbd> or <samp>.
    pub code: bool,
    /// Inside <a href="...">.
    pub link: Option<String>,
}

/// What a block is.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// <h1>..<h6> (1 to 6).
    Heading(u8),
    /// A paragraph or any other text.
    Para,
    /// A list item: nesting depth (0 = top) and its marker ("•", "3.").
    Item(u8, String),
    /// <pre>: kept as written, in a monospace font.
    Pre,
    /// <blockquote>.
    Quote,
    /// <hr>.
    Rule,
    /// A table: rows of cell texts; `true` when the first row is a header row.
    Table(Vec<Vec<String>>, bool),
}

/// One block of the page.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    /// Its kind.
    pub kind: Kind,
    /// Its text runs (empty for rules and tables).
    pub spans: Vec<Span>,
}

/// The parsed page, ready to draw.
#[derive(Clone, Debug, Default)]
pub struct Page {
    /// The blocks, in order.
    pub blocks: Vec<Block>,
    /// The page had more than `MAX_BLOCKS` blocks.
    pub cut: bool,
}

/// Lists being built: ordered or not, and the next number.
struct List {
    ordered: bool,
    next: u32,
}

/// The table being built.
#[derive(Default)]
struct Table {
    rows: Vec<Vec<String>>,
    header: bool,
    /// Nested tables are flattened into the outer one.
    depth: u32,
}

#[derive(Default)]
struct Parser {
    page: Page,
    kind: Option<Kind>,
    spans: Vec<Span>,
    bold: u32,
    italic: u32,
    code: u32,
    pre: u32,
    links: Vec<Option<String>>,
    lists: Vec<List>,
    table: Option<Table>,
    quote: u32,
}

impl Parser {
    /// End the block being built (if it has text) and start one of `kind`.
    fn start(&mut self, kind: Option<Kind>) {
        let spans = std::mem::take(&mut self.spans);
        let has_text = spans.iter().any(|s| !s.text.trim().is_empty());
        let default = if self.quote > 0 { Kind::Quote } else { Kind::Para };
        let done = std::mem::replace(&mut self.kind, kind).unwrap_or(default);
        if has_text {
            self.push(Block {
                kind: done,
                spans: trim_spans(spans),
            });
        }
    }

    fn push(&mut self, b: Block) {
        if self.page.blocks.len() < MAX_BLOCKS {
            self.page.blocks.push(b);
        } else {
            self.page.cut = true;
        }
    }

    fn text(&mut self, raw: &str) {
        let t = decode_entities(raw);
        if let Some(tb) = self.table.as_mut() {
            if let Some(cell) = tb.rows.last_mut().and_then(|r| r.last_mut()) {
                push_collapsed(cell, &t);
            }
            return;
        }
        let text = if self.pre > 0 {
            t
        } else {
            let prev_space = self.spans.last().is_none_or(|l| l.text.ends_with(' '));
            collapse(&t, prev_space)
        };
        if text.is_empty() {
            return;
        }
        let span = Span {
            text,
            bold: self.bold > 0,
            italic: self.italic > 0 || self.quote > 0,
            code: self.code > 0,
            link: self.links.iter().rev().flatten().next().cloned(),
        };
        match self.spans.last_mut() {
            Some(l) if same_style(l, &span) => l.text.push_str(&span.text),
            _ => self.spans.push(span),
        }
    }

    fn tag(&mut self, name: &str, closing: bool, raw: &str) {
        if self.table.is_some() && self.table_tag(name, closing) {
            return;
        }
        match (name, closing) {
            ("b" | "strong", false) => self.bold += 1,
            ("b" | "strong", true) => self.bold = self.bold.saturating_sub(1),
            ("i" | "em", false) => self.italic += 1,
            ("i" | "em", true) => self.italic = self.italic.saturating_sub(1),
            ("code" | "kbd" | "samp", false) => self.code += 1,
            ("code" | "kbd" | "samp", true) => self.code = self.code.saturating_sub(1),
            ("a", false) => self.links.push(attr(raw, "href").filter(|h| h.starts_with("http"))),
            ("a", true) => {
                self.links.pop();
            }
            ("br", _) => self.start(None),
            ("hr", _) => {
                self.start(None);
                self.push(Block {
                    kind: Kind::Rule,
                    spans: vec![],
                });
            }
            ("h1" | "h2" | "h3" | "h4" | "h5" | "h6", false) => {
                let level = name.as_bytes()[1] - b'0';
                self.start(Some(Kind::Heading(level)));
            }
            ("pre", false) => {
                self.pre += 1;
                self.start(Some(Kind::Pre));
            }
            ("pre", true) => {
                self.start(None);
                self.pre = self.pre.saturating_sub(1);
            }
            ("blockquote", false) => {
                self.start(None);
                self.quote += 1;
            }
            ("blockquote", true) => {
                self.start(None);
                self.quote = self.quote.saturating_sub(1);
            }
            ("ul" | "ol", false) => {
                self.start(None);
                self.lists.push(List {
                    ordered: name == "ol",
                    next: attr(raw, "start").and_then(|s| s.parse().ok()).unwrap_or(1),
                });
            }
            ("ul" | "ol", true) => {
                self.start(None);
                self.lists.pop();
            }
            ("li", false) => {
                let depth = self.lists.len().saturating_sub(1).min(8) as u8;
                let marker = match self.lists.last_mut() {
                    Some(l) if l.ordered => {
                        l.next += 1;
                        format!("{}.", l.next - 1)
                    }
                    _ => "•".to_string(),
                };
                self.start(Some(Kind::Item(depth, marker)));
            }
            ("table", false) => {
                self.start(None);
                self.table = Some(Table::default());
            }
            (
                "p" | "div" | "li" | "section" | "article" | "header" | "footer" | "main" | "nav" | "aside" | "h1" | "h2" | "h3" | "h4"
                | "h5" | "h6" | "dt" | "dd" | "form" | "figure" | "figcaption" | "address" | "details" | "summary",
                _,
            ) => self.start(None),
            _ => {}
        }
    }

    /// Tags inside a table. True when the tag was handled.
    fn table_tag(&mut self, name: &str, closing: bool) -> bool {
        let Some(t) = self.table.as_mut() else { return false };
        match (name, closing) {
            ("table", false) => t.depth += 1,
            ("table", true) if t.depth > 0 => t.depth -= 1,
            ("table", true) => {
                let t = self.table.take().unwrap_or_default();
                let rows: Vec<Vec<String>> = t
                    .rows
                    .into_iter()
                    .map(|r| r.into_iter().map(|c| c.trim().to_string()).collect::<Vec<_>>())
                    .filter(|r| r.iter().any(|c| !c.is_empty()))
                    .collect();
                if !rows.is_empty() {
                    self.push(Block {
                        kind: Kind::Table(rows, t.header),
                        spans: vec![],
                    });
                }
            }
            ("tr", false) => t.rows.push(vec![]),
            ("td" | "th", false) => {
                if t.rows.is_empty() {
                    t.rows.push(vec![]);
                }
                if name == "th" && t.rows.len() == 1 {
                    t.header = true;
                }
                if let Some(r) = t.rows.last_mut() {
                    r.push(String::new());
                }
            }
            ("br" | "p" | "div" | "li", _) => {
                if let Some(c) = t.rows.last_mut().and_then(|r| r.last_mut()) {
                    if !c.ends_with(' ') && !c.is_empty() {
                        c.push(' ');
                    }
                }
            }
            _ => return false,
        }
        true
    }
}

fn same_style(a: &Span, b: &Span) -> bool {
    a.bold == b.bold && a.italic == b.italic && a.code == b.code && a.link == b.link
}

/// Append `t` with runs of white space made one space.
fn push_collapsed(out: &mut String, t: &str) {
    let prev_space = out.is_empty() || out.ends_with(' ');
    out.push_str(&collapse(t, prev_space));
}

/// `t` with runs of white space made one space; a leading one is dropped after a space.
fn collapse(t: &str, mut last_space: bool) -> String {
    let mut out = String::with_capacity(t.len());
    for c in t.chars() {
        if c.is_whitespace() {
            if !last_space {
                out.push(' ');
                last_space = true;
            }
        } else {
            out.push(c);
            last_space = false;
        }
    }
    out
}

/// Spaces at the start of the first run and the end of the last run go.
fn trim_spans(mut spans: Vec<Span>) -> Vec<Span> {
    if let Some(f) = spans.first_mut() {
        if !f.code {
            f.text = f.text.trim_start().to_string();
        }
    }
    if let Some(l) = spans.last_mut() {
        l.text = l.text.trim_end().to_string();
    }
    spans.retain(|s| !s.text.is_empty());
    spans
}

/// An attribute's value from a tag's text (`a href="x"` -> "x").
fn attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase(); // same byte positions as `tag`
    let bytes = lower.as_bytes();
    let mut from = 0;
    while let Some(i) = lower[from..].find(name) {
        let at = from + i;
        from = at + name.len();
        if at > 0 && !bytes[at - 1].is_ascii_whitespace() {
            continue;
        }
        let rest = tag[from..].trim_start();
        let Some(v) = rest.strip_prefix('=') else { continue };
        let v = v.trim_start();
        let val = match v.chars().next() {
            Some(q @ ('"' | '\'')) => v[1..].split(q).next().unwrap_or(""),
            _ => v.split(|c: char| c.is_whitespace() || c == '>').next().unwrap_or(""),
        };
        return Some(decode_entities(val));
    }
    None
}

/// Decode `&amp;`, `&#39;`, `&#x41;` and the common named entities.
pub fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest[1..].find(';').map(|e| e + 1).filter(|&e| e <= 10);
        let decoded = end.and_then(|e| entity(&rest[1..e]).map(|c| (c, e)));
        match decoded {
            Some((c, e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn entity(name: &str) -> Option<char> {
    if let Some(num) = name.strip_prefix('#') {
        let n = match num.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => num.parse().ok()?,
        };
        return char::from_u32(n);
    }
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        "copy" => '©',
        "reg" => '®',
        "trade" => '™',
        "hellip" => '…',
        "mdash" => '—',
        "ndash" => '–',
        "lsquo" => '‘',
        "rsquo" => '’',
        "ldquo" => '“',
        "rdquo" => '”',
        "laquo" => '«',
        "raquo" => '»',
        "bull" => '•',
        "middot" => '·',
        "times" => '×',
        "divide" => '÷',
        "deg" => '°',
        "euro" => '€',
        "pound" => '£',
        "yen" => '¥',
        "cent" => '¢',
        "sect" => '§',
        "para" => '¶',
        "larr" => '←',
        "rarr" => '→',
        "uarr" => '↑',
        "darr" => '↓',
        _ => return None,
    })
}

/// Tags whose content is never shown.
const SKIP: [&str; 7] = ["script", "style", "head", "noscript", "template", "svg", "iframe"];

/// Cut an HTML page into blocks.
pub fn parse(html: &str) -> Page {
    let mut ps = Parser::default();
    let mut rest = html;
    let mut skip: Option<&str> = None;
    while let Some(lt) = rest.find('<') {
        if skip.is_none() {
            ps.text(&rest[..lt]);
        }
        rest = &rest[lt..];
        // comments and doctype
        if let Some(after) = rest.strip_prefix("<!--") {
            rest = after.find("-->").map(|e| &after[e + 3..]).unwrap_or("");
            continue;
        }
        let Some(gt) = rest.find('>') else {
            if skip.is_none() {
                ps.text(rest);
            }
            rest = "";
            break;
        };
        let raw = &rest[1..gt];
        rest = &rest[gt + 1..];
        let closing = raw.starts_with('/');
        let name = raw
            .trim_start_matches('/')
            .split(|c: char| !c.is_ascii_alphanumeric())
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if let Some(s) = skip {
            if closing && name == s {
                skip = None;
            }
            continue;
        }
        if !closing && !raw.ends_with('/') {
            if let Some(s) = SKIP.iter().find(|s| **s == name) {
                skip = Some(s);
                continue;
            }
        }
        if name.is_empty() {
            continue; // <!doctype>, stray "<"
        }
        ps.tag(&name, closing, raw);
    }
    if skip.is_none() {
        ps.text(rest);
    }
    ps.start(None);
    if let Some(t) = ps.table.take() {
        if !t.rows.is_empty() {
            ps.push(Block {
                kind: Kind::Table(t.rows, t.header),
                spans: vec![],
            });
        }
    }
    ps.page
}

/// The page as plain text: one block per line, tables as tab-separated rows.
pub fn to_text(page: &Page) -> String {
    let mut out = vec![];
    for b in &page.blocks {
        let text: String = b.spans.iter().map(|s| s.text.as_str()).collect();
        match &b.kind {
            Kind::Item(depth, marker) => out.push(format!("{}{marker} {text}", "  ".repeat(*depth as usize))),
            Kind::Rule => out.push("---".into()),
            Kind::Table(rows, _) => out.extend(rows.iter().map(|r| r.join("\t"))),
            _ => out.push(text),
        }
    }
    out.join("\n")
}

/// Draw the page in a scroll area. Links open in the system browser.
pub fn show(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, page: &Page) {
    if page.blocks.is_empty() {
        ui.add_space(20.0);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("This page has no text to show.").color(p().text_faint));
        });
        return;
    }
    egui::ScrollArea::both().id_salt(id).auto_shrink(false).show(ui, |ui| {
        ui.set_max_width(ui.available_width().min(900.0));
        ui.spacing_mut().item_spacing.y = 2.0;
        for (i, b) in page.blocks.iter().enumerate() {
            block(ui, i, b);
        }
        if page.cut {
            ui.add_space(8.0);
            ui.label(RichText::new("The page is long; the rest is in Raw.").color(p().text_faint).small());
        }
    });
}

fn block(ui: &mut Ui, i: usize, b: &Block) {
    match &b.kind {
        Kind::Heading(level) => {
            let size = [0.0, 22.0, 19.0, 16.5, 15.0, 14.0, 13.0][(*level as usize).min(6)];
            ui.add_space(if *level <= 2 { 10.0 } else { 6.0 });
            spans(ui, &b.spans, size, true);
            ui.add_space(4.0);
        }
        Kind::Para => {
            spans(ui, &b.spans, 13.5, false);
            ui.add_space(6.0);
        }
        Kind::Quote => {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(3.0, 18.0), egui::Sense::hover());
                ui.painter().rect_filled(r, 1.0, p().accent2);
                ui.vertical(|ui| spans(ui, &b.spans, 13.5, false));
            });
            ui.add_space(6.0);
        }
        Kind::Item(depth, marker) => {
            let lead = (8.0 + *depth as f32 * 18.0, marker.as_str());
            spans_after(ui, Some(lead), &b.spans, 13.5, false);
            ui.add_space(3.0);
        }
        Kind::Pre => {
            let text: String = b.spans.iter().map(|s| s.text.as_str()).collect();
            egui::Frame::new()
                .fill(p().raised)
                .corner_radius(theme::RADIUS)
                .inner_margin(8)
                .show(ui, |ui| {
                    ui.label(RichText::new(text).font(theme::mono(12.5)).color(p().text));
                });
            ui.add_space(6.0);
        }
        Kind::Rule => {
            ui.separator();
        }
        Kind::Table(rows, header) => {
            egui::Grid::new(("html-table", i))
                .striped(true)
                .spacing([18.0, 4.0])
                .show(ui, |ui| {
                    for (r, row) in rows.iter().enumerate() {
                        for c in row {
                            let t = RichText::new(c).size(13.0).color(p().text);
                            ui.label(if r == 0 && *header { t.strong() } else { t });
                        }
                        ui.end_row();
                    }
                });
            ui.add_space(8.0);
        }
    }
}

fn spans(ui: &mut Ui, list: &[Span], size: f32, heading: bool) {
    spans_after(ui, None, list, size, heading);
}

/// Text runs on wrapping lines, after an optional (indent, marker) for list items.
fn spans_after(ui: &mut Ui, lead: Option<(f32, &str)>, list: &[Span], size: f32, heading: bool) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        if let Some((indent, marker)) = lead {
            ui.add_space(indent);
            ui.label(RichText::new(format!("{marker}  ")).color(p().text_weak).size(size));
        }
        for s in list {
            let mut t = RichText::new(&s.text).size(size).color(p().text);
            if s.bold || heading {
                t = t.strong();
            }
            if s.italic {
                t = t.italics();
            }
            if s.code {
                t = t.font(theme::mono(size - 1.0)).background_color(p().raised);
            }
            match &s.link {
                Some(url) => {
                    let r = ui.add(egui::Link::new(t.color(p().accent))).on_hover_text(url);
                    if r.clicked() {
                        crate::oauth::open_in_browser(url);
                    }
                }
                None => {
                    ui.label(t);
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_scripts_styles_and_head() {
        let page = parse("<html><head><title>x</title><style>p{}</style></head><body><h1>Hi</h1><script>var a = '<p>';</script><p>a &amp; b</p></body></html>");
        assert_eq!(to_text(&page), "Hi\na & b");
        assert_eq!(page.blocks[0].kind, Kind::Heading(1));
    }

    #[test]
    fn keeps_bold_and_links() {
        let page = parse(r#"<p>Go <b>now</b> to <a href="https://x.dev/a?b=1&amp;c=2">the site</a>.</p>"#);
        let s = &page.blocks[0].spans;
        assert_eq!(s.len(), 5);
        assert!(s[1].bold && s[1].text == "now");
        assert_eq!(s[2].text, " to ");
        assert_eq!(s[3].link.as_deref(), Some("https://x.dev/a?b=1&c=2"));
        assert_eq!(to_text(&page), "Go now to the site.");
    }

    #[test]
    fn lists_number_and_nest() {
        let page = parse("<ol><li>one</li><li>two<ul><li>inner</li></ul></li></ol>");
        assert_eq!(to_text(&page), "1. one\n2. two\n  • inner");
    }

    #[test]
    fn tables_become_rows() {
        let page = parse("<table><tr><th>Name</th><th>Age</th></tr><tr><td>Ann</td><td> 3 </td></tr></table><p>after</p>");
        assert_eq!(
            page.blocks[0].kind,
            Kind::Table(vec![vec!["Name".into(), "Age".into()], vec!["Ann".into(), "3".into()]], true)
        );
        assert_eq!(to_text(&page), "Name\tAge\nAnn\t3\nafter");
    }

    #[test]
    fn pre_keeps_spacing_and_text_collapses() {
        let page = parse("<p>a\n   b</p><pre>x  y\n z</pre>");
        assert_eq!(to_text(&page), "a b\nx  y\n z");
    }

    #[test]
    fn entities_decode() {
        assert_eq!(decode_entities("&lt;a&gt; &#65;&#x42; &copy; &bogus; &"), "<a> AB © &bogus; &");
    }

    #[test]
    fn comments_and_plain_text_work() {
        assert_eq!(to_text(&parse("<!-- <p>hidden</p> -->just text")), "just text");
        assert_eq!(to_text(&parse("no tags at all")), "no tags at all");
    }
}
