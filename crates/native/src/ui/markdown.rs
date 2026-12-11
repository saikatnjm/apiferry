//! A small Markdown view for descriptions (requests, folders, collections): headings, lists,
//! quotes, code blocks, rules, and inline **bold**, *italic*, `code` and [links](url). Not a
//! full CommonMark parser: enough for API docs, with no extra crates.
use crate::theme::{self, p};
use eframe::egui::{self, text::LayoutJob, Color32, RichText, TextFormat, Ui};

/// One inline piece of a line.
#[derive(Clone, Debug, PartialEq)]
pub enum Span {
    Text(String),
    Bold(String),
    Italic(String),
    Code(String),
    Link(String, String),
}

/// Split a line into inline pieces.
pub fn inline(s: &str) -> Vec<Span> {
    let mut out = vec![];
    let mut text = String::new();
    let mut rest = s;
    let flush = |text: &mut String, out: &mut Vec<Span>| {
        if !text.is_empty() {
            out.push(Span::Text(std::mem::take(text)));
        }
    };
    let mut prev: Option<char> = None;
    while let Some(c) = rest.chars().next() {
        // snake_case_names and 2*3 are not emphasis
        let word_inside = prev.is_some_and(|p| p.is_alphanumeric()) && (c == '_' || c == '*');
        let found = match c {
            _ if word_inside => None,
            '`' => rest[1..].find('`').map(|e| (Span::Code(rest[1..1 + e].to_string()), e + 2)),
            '*' | '_' if rest[1..].starts_with(c) => {
                let mark = &rest[..2];
                rest[2..]
                    .find(mark)
                    .filter(|&e| e > 0)
                    .map(|e| (Span::Bold(rest[2..2 + e].to_string()), e + 4))
            }
            '*' | '_' => rest[1..]
                .find(c)
                .filter(|&e| e > 0 && !rest[1..].starts_with(' '))
                .map(|e| (Span::Italic(rest[1..1 + e].to_string()), e + 2)),
            '[' => rest.find("](").and_then(|mid| {
                let close = rest[mid + 2..].find(')')?;
                Some((
                    Span::Link(rest[1..mid].to_string(), rest[mid + 2..mid + 2 + close].to_string()),
                    mid + 3 + close,
                ))
            }),
            _ => None,
        };
        match found {
            Some((span, used)) => {
                flush(&mut text, &mut out);
                out.push(span);
                prev = rest[..used].chars().last();
                rest = &rest[used..];
            }
            None => {
                text.push(c);
                prev = Some(c);
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    flush(&mut text, &mut out);
    out
}

fn line_job(spans: &[Span], size: f32, color: Color32, strong: bool) -> (LayoutJob, Vec<(String, String)>) {
    let mut job = LayoutJob::default();
    let mut links = vec![];
    for s in spans {
        let mut f = TextFormat {
            font_id: theme::body(size),
            color: if strong { p().text } else { color },
            ..Default::default()
        };
        let text = match s {
            Span::Text(t) => t,
            Span::Bold(t) => {
                f.color = p().text;
                f.font_id = egui::FontId::new(size, egui::FontFamily::Proportional);
                t
            }
            Span::Italic(t) => {
                f.italics = true;
                t
            }
            Span::Code(t) => {
                f.font_id = theme::mono(size - 1.0);
                f.background = p().raised;
                f.color = p().accent2;
                t
            }
            Span::Link(t, url) => {
                f.color = p().accent;
                f.underline = egui::Stroke::new(1.0, theme::alpha(p().accent, 0.5));
                links.push((t.clone(), url.clone()));
                t
            }
        };
        job.append(text, 0.0, f);
    }
    (job, links)
}

/// Draw Markdown text.
pub fn show(ui: &mut Ui, text: &str) {
    let mut in_code = false;
    let mut code = String::new();
    for raw in text.lines() {
        let line = raw.trim_end();
        if line.trim_start().starts_with("```") {
            if in_code {
                code_block(ui, &code);
                code.clear();
            }
            in_code = !in_code;
            continue;
        }
        if in_code {
            code.push_str(raw);
            code.push('\n');
            continue;
        }
        block_line(ui, line);
    }
    if in_code {
        code_block(ui, &code);
    }
}

fn block_line(ui: &mut Ui, line: &str) {
    let t = line.trim_start();
    if t.is_empty() {
        ui.add_space(6.0);
        return;
    }
    if t == "---" || t == "***" {
        ui.separator();
        return;
    }
    let level = t.chars().take_while(|c| *c == '#').count();
    if (1..=6).contains(&level) && t[level..].starts_with(' ') {
        let size = [20.0, 17.0, 15.0, 14.0, 13.0, 13.0][level - 1];
        ui.add_space(4.0);
        paragraph(ui, &t[level + 1..], size, true);
        ui.add_space(2.0);
        return;
    }
    let bullet = ["- ", "* ", "+ "].iter().find(|b| t.starts_with(**b));
    let number = t
        .split_once(". ")
        .filter(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
    if let Some(b) = bullet {
        let indent = (line.len() - t.len()) as f32 * 4.0;
        ui.horizontal_top(|ui| {
            ui.add_space(8.0 + indent);
            ui.label(RichText::new("•").color(p().text_weak));
            paragraph(ui, &t[b.len()..], 13.0, false);
        });
    } else if let Some((n, rest)) = number {
        ui.horizontal_top(|ui| {
            ui.add_space(8.0);
            ui.label(RichText::new(format!("{n}.")).color(p().text_weak));
            paragraph(ui, rest, 13.0, false);
        });
    } else if let Some(q) = t.strip_prefix('>') {
        egui::Frame::new()
            .stroke(egui::Stroke::NONE)
            .inner_margin(egui::Margin {
                left: 10,
                right: 0,
                top: 0,
                bottom: 0,
            })
            .show(ui, |ui| {
                let r = ui.min_rect();
                ui.painter()
                    .vline(r.min.x - 6.0, r.y_range(), egui::Stroke::new(2.0, p().border_strong));
                paragraph(ui, q.trim_start(), 13.0, false);
            });
    } else {
        paragraph(ui, t, 13.0, false);
    }
}

fn paragraph(ui: &mut Ui, text: &str, size: f32, strong: bool) {
    let (job, links) = line_job(&inline(text), size, p().text_weak, strong);
    ui.add(egui::Label::new(job).wrap());
    if !links.is_empty() {
        ui.horizontal_wrapped(|ui| {
            for (t, url) in links {
                if url.starts_with("http://") || url.starts_with("https://") {
                    ui.hyperlink_to(RichText::new(t).small(), url);
                }
            }
        });
    }
}

fn code_block(ui: &mut Ui, code: &str) {
    egui::Frame::new()
        .fill(p().surface)
        .stroke(egui::Stroke::new(1.0, p().border))
        .corner_radius(theme::RADIUS_SM)
        .inner_margin(8)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(egui::Label::new(RichText::new(code.trim_end()).font(theme::mono(12.0)).color(p().text)).wrap());
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_pieces() {
        assert_eq!(
            inline("Use **GET** with `id` and *care*, see [docs](https://d.test)."),
            vec![
                Span::Text("Use ".into()),
                Span::Bold("GET".into()),
                Span::Text(" with ".into()),
                Span::Code("id".into()),
                Span::Text(" and ".into()),
                Span::Italic("care".into()),
                Span::Text(", see ".into()),
                Span::Link("docs".into(), "https://d.test".into()),
                Span::Text(".".into()),
            ]
        );
    }

    #[test]
    fn unclosed_marks_stay_text() {
        assert_eq!(inline("a * b and `c"), vec![Span::Text("a * b and `c".into())]);
        assert_eq!(inline("snake_case_name"), vec![Span::Text("snake_case_name".into())]);
    }
}
