//! Icons: the SVG icons of crates/web/src/icons.rs, drawn with egui's painter. (Owned by the icons agent.)
//!
//! No WebView means no SVG renderer, so this file has a tiny SVG subset parser (path data plus
//! circle/ellipse/rect/line/polyline/polygon elements) that flattens everything into polylines in
//! viewBox units (24x24). Each icon is parsed once (OnceLock) and then painted as stroked lines,
//! the same look as the web's `stroke="currentColor" stroke-linecap="round"`. Elements carrying
//! `fill="currentColor"` are also filled (they must be convex: dots, triangles).

use eframe::egui::{Color32, Painter, Pos2, Rect, Response, Sense, Shape as EShape, Stroke, Ui, Vec2};
use std::collections::HashMap;
use std::sync::OnceLock;

/// The icon grid, in viewBox units.
pub const VIEW: f32 = 24.0;

// ---------------------------------------------------------------------------------------------
// Icon set. Bodies are SVG fragments on a 24x24 grid, 2px stroke, round caps and joins.
// The first block is copied from the web app; the rest are new, in the same style.
// ---------------------------------------------------------------------------------------------

const ICONS: &[(&str, &str)] = &[
    // ---- chat (new) ----
    (
        "code",
        r#"<polyline points="8 7 3 12 8 17"/><polyline points="16 7 21 12 16 17"/><line x1="13.5" y1="5" x2="10.5" y2="19"/>"#,
    ),
    (
        "paperclip",
        r#"<path d="M20.5 11.5l-8.2 8.2a5 5 0 0 1-7.1-7.1l8.6-8.6a3.4 3.4 0 0 1 4.8 4.8l-8.6 8.6a1.7 1.7 0 0 1-2.4-2.4l7.9-7.9"/>"#,
    ),
    (
        "smile",
        r#"<circle cx="12" cy="12" r="9"/><path d="M8 14.5c1 1.4 2.4 2 4 2s3-.6 4-2"/><path d="M9 9.5v.5M15 9.5v.5"/>"#,
    ),
    (
        "file",
        r#"<path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z"/><path d="M14 3v5h5"/>"#,
    ),
    // ---- from crates/web/src/icons.rs ----
    (
        "globe",
        r#"<circle cx="12" cy="12" r="9"/><ellipse cx="12" cy="12" rx="4" ry="9"/><path d="M3 12h18"/>"#,
    ),
    (
        "users",
        r#"<circle cx="9" cy="8" r="3.5"/><path d="M3 20c0-3.3 2.7-6 6-6s6 2.7 6 6"/><circle cx="17" cy="9" r="2.5"/><path d="M17 14c2.5 0 4 2 4 5"/>"#,
    ),
    (
        "user",
        r#"<circle cx="12" cy="8" r="4"/><path d="M4 21c0-4.4 3.6-7 8-7s8 2.6 8 7"/>"#,
    ),
    (
        "lock",
        r#"<rect x="5" y="11" width="14" height="10" rx="2"/><path d="M8 11V8a4 4 0 0 1 8 0v3"/>"#,
    ),
    (
        "folder",
        r#"<path d="M3 7a2 2 0 0 1 2-2h4l2 2.5h8a2 2 0 0 1 2 2V18a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>"#,
    ),
    (
        "collection",
        r#"<rect x="4" y="8" width="16" height="12" rx="2"/><path d="M6.5 5h11M9 2.5h6"/>"#,
    ),
    (
        "laptop",
        r#"<rect x="5" y="5" width="14" height="10" rx="1.5"/><path d="M2 19h20"/>"#,
    ),
    (
        "building",
        r#"<path d="M3 21h18M5 21V5a2 2 0 0 1 2-2h6a2 2 0 0 1 2 2v16M15 9h2a2 2 0 0 1 2 2v10M9 7h2M9 11h2M9 15h2"/>"#,
    ),
    (
        "save",
        r#"<path d="M5 3h11l3 3v13a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2z"/><path d="M8 3v5h7V3M8 21v-6h8v6"/>"#,
    ),
    ("bell", r#"<path d="M6 16v-5a6 6 0 0 1 12 0v5l2 2H4z"/><path d="M10 21h4"/>"#),
    ("search", r#"<circle cx="11" cy="11" r="6.5"/><path d="M20 20l-4.4-4.4"/>"#),
    ("import", r#"<path d="M12 15V4M7 9l5-5 5 5M5 15v4h14v-4"/>"#),
    ("download", r#"<path d="M12 4v11M7 10l5 5 5-5M5 20h14"/>"#),
    (
        "copy",
        r#"<rect x="9" y="9" width="11" height="11" rx="2"/><path d="M15 9V6a2 2 0 0 0-2-2H6a2 2 0 0 0-2 2v7a2 2 0 0 0 2 2h3"/>"#,
    ),
    ("moon", r#"<path d="M20 14.5A8 8 0 0 1 9.5 4a8 8 0 1 0 10.5 10.5z"/>"#),
    (
        "sun",
        r#"<circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4"/>"#,
    ),
    (
        "settings",
        r#"<path d="M4 6h9M17 6h3M4 12h3M11 12h9M4 18h11M19 18h1"/><circle cx="15" cy="6" r="2"/><circle cx="9" cy="12" r="2"/><circle cx="17" cy="18" r="2"/>"#,
    ),
    (
        "eye",
        r#"<path d="M2 12s3.6-7 10-7 10 7 10 7-3.6 7-10 7S2 12 2 12z"/><circle cx="12" cy="12" r="3"/>"#,
    ),
    ("layout", r#"<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M9 4v16"/>"#),
    (
        "pane-right",
        r#"<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M13 4v16"/>"#,
    ),
    (
        "pane-bottom",
        r#"<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M3 13h18"/>"#,
    ),
    ("plus", r#"<path d="M12 5v14M5 12h14"/>"#),
    ("ws", r#"<path d="M3 9c3-4 6-4 9 0s6 4 9 0M3 15c3-4 6-4 9 0s6 4 9 0"/>"#),
    ("grpc", r#"<path d="M12 3l8 4.5v9L12 21l-8-4.5v-9z"/><path d="M8 12h8M12 8v8"/>"#),
    (
        "mqtt",
        r#"<circle cx="12" cy="12" r="2"/><path d="M8.5 15.5a5 5 0 0 1 0-7M15.5 8.5a5 5 0 0 1 0 7M5.6 18.4a9 9 0 0 1 0-12.8M18.4 5.6a9 9 0 0 1 0 12.8"/>"#,
    ),
    ("http", r#"<path d="M4 8h14M14 4l4 4-4 4M20 16H6M10 12l-4 4 4 4"/>"#),
    ("updown", r#"<path d="M8 20V4M4 8l4-4 4 4M16 4v16M12 16l4 4 4-4"/>"#),
    ("env", r#"<circle cx="12" cy="12" r="8.5"/><circle cx="12" cy="12" r="3"/>"#),
    ("history", r#"<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 2"/>"#),
    ("trash", r#"<path d="M4 7h16M10 11v6M14 11v6M6 7l1 13h10l1-13M9 7V4h6v3"/>"#),
    (
        "fork",
        r#"<circle cx="6" cy="5" r="2"/><circle cx="18" cy="5" r="2"/><circle cx="12" cy="19" r="2"/><path d="M6 7v2a3 3 0 0 0 3 3h6a3 3 0 0 0 3-3V7M12 12v5"/>"#,
    ),
    ("comment", r#"<path d="M4 5h16v11H9l-5 4z"/>"#),
    ("activity", r#"<path d="M3 12h4l3-7 4 14 3-7h4"/>"#),
    ("filter", r#"<path d="M4 5h16l-6 7.5V19l-4 2v-8.5z"/>"#),
    ("wrap", r#"<path d="M4 6h16M4 12h13a3 3 0 0 1 0 6h-4M15 16l-2 2 2 2M4 18h5"/>"#),
    // ---- new, same style ----
    (
        "more",
        r#"<circle cx="5" cy="12" r="1.7" fill="currentColor"/><circle cx="12" cy="12" r="1.7" fill="currentColor"/><circle cx="19" cy="12" r="1.7" fill="currentColor"/>"#,
    ),
    ("chevron-right", r#"<path d="M9 6l6 6-6 6"/>"#),
    ("chevron-down", r#"<path d="M6 9l6 6 6-6"/>"#),
    ("close", r#"<path d="M6 6l12 12M18 6L6 18"/>"#),
    (
        "folder-open",
        r#"<path d="M3 19V6a1 1 0 0 1 1-1h5l2 2.5h7a1 1 0 0 1 1 1V10"/><path d="M3 19l3-8a1 1 0 0 1 1-1h14.2a1 1 0 0 1 .95 1.3L19.5 18a1.5 1.5 0 0 1-1.4 1z"/>"#,
    ),
    (
        "play",
        r#"<path d="M7 4.5v15l12-7.5z" fill="currentColor"/><path d="M7 4.5v15l12-7.5z"/>"#,
    ),
    ("send", r#"<path d="M21 3L10 14M21 3l-7 18-4-7-7-4z"/>"#),
    ("edit", r#"<path d="M4 20l1-4L16 5a2.1 2.1 0 0 1 3 3L8 19z"/><path d="M14 7l3 3"/>"#),
    (
        "eye-off",
        r#"<path d="M2 12s3.6-7 10-7 10 7 10 7-3.6 7-10 7S2 12 2 12z"/><circle cx="12" cy="12" r="3"/><path d="M4 4l16 16"/>"#,
    ),
    (
        "cookie",
        r#"<path d="M12 3a9 9 0 1 0 9 9a3 3 0 0 1-3-3a3 3 0 0 1-3-3a3 3 0 0 1-3-3z"/><circle cx="8.5" cy="11" r="1" fill="currentColor"/><circle cx="11.5" cy="16" r="1" fill="currentColor"/><circle cx="15.5" cy="15" r="1" fill="currentColor"/>"#,
    ),
    (
        "console",
        r#"<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M7 9l3 3-3 3M13 15h4"/>"#,
    ),
    ("runner", r#"<circle cx="12" cy="12" r="9"/><path d="M10 8.5v7l5.5-3.5z"/>"#),
    (
        "mock",
        r#"<rect x="3" y="4" width="18" height="7" rx="2"/><rect x="3" y="13" width="18" height="7" rx="2"/><path d="M7 7.5h2M7 16.5h2"/>"#,
    ),
    (
        "monitor",
        r#"<rect x="3" y="4" width="18" height="12" rx="2"/><path d="M8 20h8M12 16v4M6 10h3l1.5-3 3 6 1.5-3h3"/>"#,
    ),
    (
        "share",
        r#"<circle cx="18" cy="5" r="3"/><circle cx="6" cy="12" r="3"/><circle cx="18" cy="19" r="3"/><path d="M8.6 13.5l6.8 4M15.4 6.5l-6.8 4"/>"#,
    ),
    (
        "workspace",
        r#"<rect x="4" y="4" width="7" height="7" rx="1.5"/><rect x="13" y="4" width="7" height="7" rx="1.5"/><rect x="4" y="13" width="7" height="7" rx="1.5"/><rect x="13" y="13" width="7" height="7" rx="1.5"/>"#,
    ),
    (
        "export",
        r#"<path d="M10 4H6a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h4M15 8l4 4-4 4M19 12H9"/>"#,
    ),
    ("check", r#"<path d="M5 12.5l4.5 4.5L19 7"/>"#),
    ("x-circle", r#"<circle cx="12" cy="12" r="9"/><path d="M9 9l6 6M15 9l-6 6"/>"#),
    (
        "alert",
        r#"<path d="M12 3l10 18H2z"/><path d="M12 10v5"/><circle cx="12" cy="18" r="0.9" fill="currentColor"/>"#,
    ),
    (
        "info",
        r#"<circle cx="12" cy="12" r="9"/><path d="M12 11v6"/><circle cx="12" cy="7.6" r="0.9" fill="currentColor"/>"#,
    ),
    (
        "drag-handle",
        r#"<circle cx="9" cy="6" r="1.5" fill="currentColor"/><circle cx="15" cy="6" r="1.5" fill="currentColor"/><circle cx="9" cy="12" r="1.5" fill="currentColor"/><circle cx="15" cy="12" r="1.5" fill="currentColor"/><circle cx="9" cy="18" r="1.5" fill="currentColor"/><circle cx="15" cy="18" r="1.5" fill="currentColor"/>"#,
    ),
    (
        "split-vertical",
        r#"<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M12 4v16"/>"#,
    ),
    (
        "split-horizontal",
        r#"<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M3 12h18"/>"#,
    ),
    (
        "sidebar-toggle",
        r#"<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M9 4v16M15 9l-3 3 3 3"/>"#,
    ),
    (
        "refresh",
        r#"<path d="M4 12a8 8 0 0 1 14-5.3L20 9M20 4v5h-5M20 12a8 8 0 0 1-14 5.3L4 15M4 20v-5h5"/>"#,
    ),
    (
        "external-link",
        r#"<path d="M14 4h6v6M20 4l-9 9M18 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5"/>"#,
    ),
    (
        "star",
        r#"<polygon points="12 3 14.8 8.6 21 9.5 16.5 13.9 17.6 20 12 17.1 6.4 20 7.5 13.9 3 9.5 9.2 8.6"/>"#,
    ),
    (
        "coffee",
        r#"<path d="M4 9h12v5a5 5 0 0 1-5 5H9a5 5 0 0 1-5-5zM16 10h2a2.5 2.5 0 0 1 0 5h-2M8 3v3M12 3v3"/>"#,
    ),
    (
        "rust-gear",
        r#"<circle cx="12" cy="12" r="3"/><circle cx="12" cy="12" r="6.5"/><path d="M12 2v3.5M12 18.5V22M2 12h3.5M18.5 12H22M4.9 4.9l2.6 2.6M16.5 16.5l2.6 2.6M4.9 19.1l2.6-2.6M16.5 7.5l2.6-2.6"/>"#,
    ),
    ("lightning", r#"<path d="M13 2L4 14h7l-1 8 9-12h-7z"/>"#),
    (
        "memory-chip",
        r#"<rect x="6" y="6" width="12" height="12" rx="2"/><rect x="9.5" y="9.5" width="5" height="5" rx="0.5"/><path d="M9 2v4M15 2v4M9 18v4M15 18v4M2 9h4M2 15h4M18 9h4M18 15h4"/>"#,
    ),
];

/// Other names for the same drawing (the names the UI asked for).
const ALIASES: &[(&str, &str)] = &[("collections", "collection"), ("environments", "env"), ("team", "users")];

/// Every icon name (aliases excluded).
pub fn names() -> impl Iterator<Item = &'static str> {
    ICONS.iter().map(|(n, _)| *n)
}

fn canonical(name: &str) -> &str {
    ALIASES.iter().find(|(a, _)| *a == name).map(|(_, t)| *t).unwrap_or(name)
}

// ---------------------------------------------------------------------------------------------
// Flattened shapes
// ---------------------------------------------------------------------------------------------

/// One polyline in viewBox units.
#[derive(Clone, Debug, PartialEq)]
pub struct Poly {
    /// Points in viewBox units.
    pub pts: Vec<[f32; 2]>,
    /// Whether the last point joins back to the first.
    pub closed: bool,
    /// Also fill (only for convex outlines).
    pub fill: bool,
}

type P = [f32; 2];

const CURVE_STEPS: usize = 16;

fn cubic(p0: P, p1: P, p2: P, p3: P, out: &mut Vec<P>) {
    for i in 1..=CURVE_STEPS {
        let t = i as f32 / CURVE_STEPS as f32;
        let u = 1.0 - t;
        let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
        out.push([
            a * p0[0] + b * p1[0] + c * p2[0] + d * p3[0],
            a * p0[1] + b * p1[1] + c * p2[1] + d * p3[1],
        ]);
    }
}

fn quad(p0: P, p1: P, p2: P, out: &mut Vec<P>) {
    for i in 1..=CURVE_STEPS {
        let t = i as f32 / CURVE_STEPS as f32;
        let u = 1.0 - t;
        let (a, b, c) = (u * u, 2.0 * u * t, t * t);
        out.push([a * p0[0] + b * p1[0] + c * p2[0], a * p0[1] + b * p1[1] + c * p2[1]]);
    }
}

/// SVG elliptical arc (endpoint form, SVG 1.1 appendix F.6), flattened; pushes points after `p0`.
#[allow(clippy::too_many_arguments)]
fn arc(p0: P, mut rx: f32, mut ry: f32, phi_deg: f32, large: bool, sweep: bool, p1: P, out: &mut Vec<P>) {
    if p0 == p1 {
        return;
    }
    rx = rx.abs();
    ry = ry.abs();
    if rx < 1e-6 || ry < 1e-6 {
        out.push(p1);
        return;
    }
    let phi = phi_deg.to_radians();
    let (sp, cp) = phi.sin_cos();
    let dx = (p0[0] - p1[0]) / 2.0;
    let dy = (p0[1] - p1[1]) / 2.0;
    let x1 = cp * dx + sp * dy;
    let y1 = -sp * dx + cp * dy;
    let lam = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
    if lam > 1.0 {
        let s = lam.sqrt();
        rx *= s;
        ry *= s;
    }
    let num = rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1;
    let den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
    let mut coef = if den == 0.0 { 0.0 } else { (num / den).max(0.0).sqrt() };
    if large == sweep {
        coef = -coef;
    }
    let cxp = coef * rx * y1 / ry;
    let cyp = -coef * ry * x1 / rx;
    let cx = cp * cxp - sp * cyp + (p0[0] + p1[0]) / 2.0;
    let cy = sp * cxp + cp * cyp + (p0[1] + p1[1]) / 2.0;
    let ang = |ux: f32, uy: f32, vx: f32, vy: f32| (ux * vy - uy * vx).atan2(ux * vx + uy * vy);
    let th1 = ang(1.0, 0.0, (x1 - cxp) / rx, (y1 - cyp) / ry);
    let mut dth = ang((x1 - cxp) / rx, (y1 - cyp) / ry, (-x1 - cxp) / rx, (-y1 - cyp) / ry);
    if !sweep && dth > 0.0 {
        dth -= std::f32::consts::TAU;
    } else if sweep && dth < 0.0 {
        dth += std::f32::consts::TAU;
    }
    let n = ((dth.abs() / (std::f32::consts::PI / 16.0)).ceil() as usize).max(1);
    for i in 1..n {
        let t = th1 + dth * i as f32 / n as f32;
        let (st, ct) = t.sin_cos();
        out.push([cx + rx * ct * cp - ry * st * sp, cy + rx * ct * sp + ry * st * cp]);
    }
    out.push(p1);
}

struct Scan<'a> {
    b: &'a [u8],
    i: usize,
}

impl Scan<'_> {
    fn skip(&mut self) {
        while self.i < self.b.len() && (self.b[self.i].is_ascii_whitespace() || self.b[self.i] == b',') {
            self.i += 1;
        }
    }
    fn cmd(&mut self) -> Option<u8> {
        self.skip();
        match self.b.get(self.i) {
            Some(c) if c.is_ascii_alphabetic() => {
                self.i += 1;
                Some(*c)
            }
            _ => None,
        }
    }
    fn at_end(&mut self) -> bool {
        self.skip();
        self.i >= self.b.len()
    }
    fn number(&mut self) -> Option<f32> {
        self.skip();
        let s = self.i;
        let b = self.b;
        let mut i = s;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        let mut digits = 0;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
            digits += 1;
        }
        if i < b.len() && b[i] == b'.' {
            i += 1;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
                digits += 1;
            }
        }
        if digits == 0 {
            return None;
        }
        if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
            let mut j = i + 1;
            if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
                j += 1;
            }
            if j < b.len() && b[j].is_ascii_digit() {
                while j < b.len() && b[j].is_ascii_digit() {
                    j += 1;
                }
                i = j;
            }
        }
        self.i = i;
        std::str::from_utf8(&b[s..i]).ok()?.parse().ok()
    }
    /// Arc flags may be packed ("a1 1 0 011 1").
    fn flag(&mut self) -> Option<bool> {
        self.skip();
        let c = *self.b.get(self.i)?;
        if c == b'0' || c == b'1' {
            self.i += 1;
            Some(c == b'1')
        } else {
            None
        }
    }
    fn point(&mut self) -> Option<P> {
        Some([self.number()?, self.number()?])
    }
}

fn finish(pts: &mut Vec<P>, closed: bool, out: &mut Vec<Poly>) {
    let mut v = std::mem::take(pts);
    if closed && v.len() > 2 {
        let (f, l) = (v[0], v[v.len() - 1]);
        if (f[0] - l[0]).abs() < 1e-4 && (f[1] - l[1]).abs() < 1e-4 {
            v.pop();
        }
    }
    if v.len() >= 2 {
        v.shrink_to_fit();
        out.push(Poly {
            pts: v,
            closed,
            fill: false,
        });
    }
}

/// Parse SVG path data into flattened polylines. Stops quietly at the first malformed token.
pub fn parse_path(d: &str) -> Vec<Poly> {
    let mut sc = Scan { b: d.as_bytes(), i: 0 };
    let mut out = Vec::new();
    let mut pts: Vec<P> = Vec::new();
    let (mut cur, mut start): (P, P) = ([0.0; 2], [0.0; 2]);
    let mut cmd = 0u8;
    let (mut prev_c, mut prev_q): (Option<P>, Option<P>) = (None, None);
    let mut first = true;

    'outer: loop {
        if sc.at_end() {
            break;
        }
        if let Some(c) = sc.cmd() {
            cmd = c;
            if c == b'Z' || c == b'z' {
                if !pts.is_empty() {
                    finish(&mut pts, true, &mut out);
                }
                cur = start;
                prev_c = None;
                prev_q = None;
                continue;
            }
        } else if cmd == 0 || cmd == b'Z' || cmd == b'z' {
            break;
        }
        let rel = cmd.is_ascii_lowercase();
        let base = if rel { cur } else { [0.0, 0.0] };
        if first && cmd != b'M' && cmd != b'm' {
            break;
        }
        first = false;
        macro_rules! get {
            ($e:expr) => {
                match $e {
                    Some(v) => v,
                    None => break 'outer,
                }
            };
        }
        // A drawing command after Z starts a new subpath at the old start point.
        if pts.is_empty() && !matches!(cmd, b'M' | b'm') {
            pts.push(cur);
        }
        let (mut nc, mut nq) = (None, None);
        match cmd.to_ascii_uppercase() {
            b'M' => {
                let p = get!(sc.point());
                let p = [base[0] + p[0], base[1] + p[1]];
                finish(&mut pts, false, &mut out);
                pts.push(p);
                cur = p;
                start = p;
                // Further pairs are implicit line-tos.
                cmd = if rel { b'l' } else { b'L' };
            }
            b'L' => {
                let p = get!(sc.point());
                cur = [base[0] + p[0], base[1] + p[1]];
                pts.push(cur);
            }
            b'H' => {
                let x = get!(sc.number());
                cur = [if rel { cur[0] + x } else { x }, cur[1]];
                pts.push(cur);
            }
            b'V' => {
                let y = get!(sc.number());
                cur = [cur[0], if rel { cur[1] + y } else { y }];
                pts.push(cur);
            }
            b'C' | b'S' => {
                let c1 = if cmd.eq_ignore_ascii_case(&b'C') {
                    let p = get!(sc.point());
                    [base[0] + p[0], base[1] + p[1]]
                } else {
                    match prev_c {
                        Some(pc) => [2.0 * cur[0] - pc[0], 2.0 * cur[1] - pc[1]],
                        None => cur,
                    }
                };
                let c2 = get!(sc.point());
                let e = get!(sc.point());
                let c2 = [base[0] + c2[0], base[1] + c2[1]];
                let e = [base[0] + e[0], base[1] + e[1]];
                cubic(cur, c1, c2, e, &mut pts);
                cur = e;
                nc = Some(c2);
            }
            b'Q' | b'T' => {
                let c1 = if cmd.eq_ignore_ascii_case(&b'Q') {
                    let p = get!(sc.point());
                    [base[0] + p[0], base[1] + p[1]]
                } else {
                    match prev_q {
                        Some(pq) => [2.0 * cur[0] - pq[0], 2.0 * cur[1] - pq[1]],
                        None => cur,
                    }
                };
                let e = get!(sc.point());
                let e = [base[0] + e[0], base[1] + e[1]];
                quad(cur, c1, e, &mut pts);
                cur = e;
                nq = Some(c1);
            }
            b'A' => {
                let rx = get!(sc.number());
                let ry = get!(sc.number());
                let rot = get!(sc.number());
                let large = get!(sc.flag());
                let sweep = get!(sc.flag());
                let e = get!(sc.point());
                let e = [base[0] + e[0], base[1] + e[1]];
                arc(cur, rx, ry, rot, large, sweep, e, &mut pts);
                cur = e;
            }
            _ => break,
        }
        prev_c = nc;
        prev_q = nq;
    }
    finish(&mut pts, false, &mut out);
    out
}

fn ellipse_poly(cx: f32, cy: f32, rx: f32, ry: f32) -> Poly {
    const N: usize = 40;
    let pts = (0..N)
        .map(|i| {
            let t = i as f32 / N as f32 * std::f32::consts::TAU;
            [cx + rx * t.cos(), cy + ry * t.sin()]
        })
        .collect();
    Poly {
        pts,
        closed: true,
        fill: false,
    }
}

/// `key="value"` pairs of a tag's attribute text.
fn attrs(s: &str) -> Vec<(&str, &str)> {
    let mut v = Vec::new();
    let mut rest = s;
    while let Some(eq) = rest.find('=') {
        let key = rest[..eq].trim().rsplit(char::is_whitespace).next().unwrap_or("");
        let after = rest[eq + 1..].trim_start();
        let Some(q) = after.chars().next().filter(|c| *c == '"' || *c == '\'') else {
            break;
        };
        let body = &after[1..];
        let Some(end) = body.find(q) else { break };
        v.push((key, &body[..end]));
        rest = &body[end + 1..];
    }
    v
}

fn points_attr(s: &str) -> Vec<P> {
    let mut sc = Scan { b: s.as_bytes(), i: 0 };
    let mut v = Vec::new();
    while let Some(p) = sc.point() {
        v.push(p);
    }
    v
}

/// Parse an icon body (a sequence of SVG shape elements) into polylines.
pub fn parse_body(body: &str) -> Vec<Poly> {
    let mut out = Vec::new();
    let mut rest = body;
    while let Some(lt) = rest.find('<') {
        let Some(gt) = rest[lt..].find('>') else { break };
        let tag = rest[lt + 1..lt + gt].trim_end_matches('/').trim();
        rest = &rest[lt + gt + 1..];
        let (name, at) = match tag.find(char::is_whitespace) {
            Some(i) => (&tag[..i], &tag[i..]),
            None => (tag, ""),
        };
        let a = attrs(at);
        let num = |k: &str, d: f32| {
            a.iter()
                .find(|(n, _)| *n == k)
                .and_then(|(_, v)| v.trim().parse().ok())
                .unwrap_or(d)
        };
        let text = |k: &str| a.iter().find(|(n, _)| *n == k).map(|(_, v)| *v);
        let mut shapes: Vec<Poly> = match name {
            "path" => text("d").map(parse_path).unwrap_or_default(),
            "circle" => {
                let r = num("r", 0.0);
                vec![ellipse_poly(num("cx", 0.0), num("cy", 0.0), r, r)]
            }
            "ellipse" => vec![ellipse_poly(num("cx", 0.0), num("cy", 0.0), num("rx", 0.0), num("ry", 0.0))],
            "rect" => {
                let (x, y, w, h) = (num("x", 0.0), num("y", 0.0), num("width", 0.0), num("height", 0.0));
                let r = num("rx", num("ry", 0.0)).min(w / 2.0).min(h / 2.0).max(0.0);
                let d = if r > 0.0 {
                    format!(
                        "M{} {}H{}A{r} {r} 0 0 1 {} {}V{}A{r} {r} 0 0 1 {} {}H{}A{r} {r} 0 0 1 {} {}V{}A{r} {r} 0 0 1 {} {}Z",
                        x + r,
                        y,
                        x + w - r,
                        x + w,
                        y + r,
                        y + h - r,
                        x + w - r,
                        y + h,
                        x + r,
                        x,
                        y + h - r,
                        y + r,
                        x + r,
                        y
                    )
                } else {
                    format!("M{x} {y}H{}V{}H{x}Z", x + w, y + h)
                };
                parse_path(&d)
            }
            "line" => vec![Poly {
                pts: vec![[num("x1", 0.0), num("y1", 0.0)], [num("x2", 0.0), num("y2", 0.0)]],
                closed: false,
                fill: false,
            }],
            "polyline" | "polygon" => {
                let pts = text("points").map(points_attr).unwrap_or_default();
                if pts.len() >= 2 {
                    vec![Poly {
                        pts,
                        closed: name == "polygon",
                        fill: false,
                    }]
                } else {
                    vec![]
                }
            }
            _ => vec![],
        };
        if text("fill") == Some("currentColor") {
            for s in &mut shapes {
                s.fill = true;
            }
        }
        out.extend(shapes);
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Cache and painting
// ---------------------------------------------------------------------------------------------

fn cache() -> &'static HashMap<&'static str, Vec<Poly>> {
    static CACHE: OnceLock<HashMap<&'static str, Vec<Poly>>> = OnceLock::new();
    CACHE.get_or_init(|| ICONS.iter().map(|(n, b)| (*n, parse_body(b))).collect())
}

/// The parsed polylines of an icon (aliases resolved); unknown names give a small dot, like the web.
pub fn shapes(name: &str) -> &'static [Poly] {
    static FALLBACK: OnceLock<Vec<Poly>> = OnceLock::new();
    match cache().get(canonical(name)) {
        Some(v) => v,
        None => FALLBACK.get_or_init(|| parse_body(r#"<circle cx="12" cy="12" r="3"/>"#)),
    }
}

/// Draw icon `name` scaled to fit `rect` (centred, square). `stroke_width` is in screen points.
pub fn paint(painter: &Painter, name: &str, rect: Rect, color: Color32, stroke_width: f32) {
    let side = rect.width().min(rect.height());
    if side <= 0.0 || color == Color32::TRANSPARENT {
        return;
    }
    let scale = side / VIEW;
    let origin = rect.center() - Vec2::splat(side / 2.0);
    let map = |p: &P| Pos2::new(origin.x + p[0] * scale, origin.y + p[1] * scale);
    let stroke = Stroke::new(stroke_width, color);
    let round_caps = stroke_width >= 1.5;
    for s in shapes(name) {
        let pts: Vec<Pos2> = s.pts.iter().map(map).collect();
        if s.fill && s.closed {
            painter.add(EShape::convex_polygon(pts, color, Stroke::NONE));
            continue;
        }
        if s.closed {
            painter.add(EShape::closed_line(pts, stroke));
        } else {
            if round_caps {
                // epaint line ends are butt; dots at the ends give the web's round caps.
                painter.circle_filled(pts[0], stroke_width / 2.0, color);
                painter.circle_filled(pts[pts.len() - 1], stroke_width / 2.0, color);
            }
            painter.add(EShape::line(pts, stroke));
        }
    }
}

/// A square, non-interactive icon of `size` points.
pub fn icon(ui: &mut Ui, name: &str, size: f32, color: Color32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    if ui.is_rect_visible(rect) {
        paint(ui.painter(), name, rect, color, (size / 12.0).max(1.25));
    }
    resp
}

/// A Postman-style icon button: quiet until hovered, tinted when `selected`.
pub fn icon_button(ui: &mut Ui, name: &str, tooltip: &str, selected: bool) -> Response {
    icon_button_tint(ui, name, tooltip, selected, None)
}

/// [`icon_button`] with the icon in `tint` (the green ✓ of a Copy button).
pub fn icon_button_tint(ui: &mut Ui, name: &str, tooltip: &str, selected: bool, tint: Option<Color32>) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let v = ui.visuals();
        let (bg, fg) = if selected {
            (v.selection.bg_fill.gamma_multiply(0.45), v.selection.stroke.color)
        } else if resp.is_pointer_button_down_on() {
            (v.widgets.active.weak_bg_fill, v.widgets.active.fg_stroke.color)
        } else if resp.hovered() {
            (v.widgets.hovered.weak_bg_fill, v.widgets.hovered.fg_stroke.color)
        } else {
            (Color32::TRANSPARENT, v.widgets.inactive.fg_stroke.color)
        };
        let p = ui.painter();
        if bg != Color32::TRANSPARENT {
            p.rect_filled(rect, 5.0, bg);
        }
        paint(
            p,
            name,
            Rect::from_center_size(rect.center(), Vec2::splat(16.0)),
            tint.unwrap_or(fg),
            1.4,
        );
    }
    let resp = resp.on_hover_cursor(eframe::egui::CursorIcon::PointingHand);
    if tooltip.is_empty() {
        resp
    } else {
        resp.on_hover_text(tooltip)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: P, b: P) -> bool {
        (a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3
    }

    #[test]
    fn numbers_pack_tightly() {
        let v = parse_path("M1.5-2L.5.5-3 4");
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].pts, vec![[1.5, -2.0], [0.5, 0.5], [-3.0, 4.0]]);
    }

    #[test]
    fn exponents_and_separators() {
        let v = parse_path("M1e1,2E0 l 1e-1 +.5");
        assert!(near(v[0].pts[0], [10.0, 2.0]));
        assert!(near(v[0].pts[1], [10.1, 2.5]));
    }

    #[test]
    fn relative_and_implicit_repeats() {
        let v = parse_path("m1 1 2 0 0 2h-2v-2z");
        assert_eq!(v.len(), 1);
        assert!(v[0].closed);
        assert_eq!(v[0].pts, vec![[1.0, 1.0], [3.0, 1.0], [3.0, 3.0], [1.0, 3.0]]);
    }

    #[test]
    fn multiple_subpaths_and_draw_after_close() {
        let v = parse_path("M0 0h2v2z l3 0");
        assert_eq!(v.len(), 2);
        assert!(v[0].closed && !v[1].closed);
        assert_eq!(v[1].pts, vec![[0.0, 0.0], [3.0, 0.0]]);
    }

    #[test]
    fn arc_hits_endpoint_and_stays_on_circle() {
        let v = parse_path("M3 12a9 9 0 0 1 18 0");
        let pts = &v[0].pts;
        assert!(near(*pts.last().unwrap(), [21.0, 12.0]));
        assert!(pts.len() > 8);
        for p in pts {
            let r = ((p[0] - 12.0).powi(2) + (p[1] - 12.0).powi(2)).sqrt();
            assert!((r - 9.0).abs() < 1e-2, "{p:?}");
            assert!(p[1] <= 12.001, "sweep=1 from left to right goes over the top: {p:?}");
        }
    }

    #[test]
    fn packed_arc_flags_and_large_arc() {
        // flags written without separators: "a3 3 0 0121 4" is large=0 sweep=1 then 2 1... use explicit packing
        let v = parse_path("M0 0a2 2 0 1118 0");
        assert!(near(*v[0].pts.last().unwrap(), [18.0, 0.0]));
        let v = parse_path("M12 3a9 9 0 1 0 9 9");
        assert!(v[0].pts.iter().any(|p| p[0] < 4.0), "large arc goes round the left side");
    }

    #[test]
    fn too_small_radii_scale_up() {
        let v = parse_path("M0 0A1 1 0 0 1 10 0");
        let top = v[0].pts.iter().map(|p| p[1]).fold(0.0f32, |a, b| a.max(b.abs()));
        assert!((top - 5.0).abs() < 0.1);
    }

    #[test]
    fn smooth_curves_reflect() {
        let v = parse_path("M0 0C0 4 4 4 4 0S8-4 8 0");
        assert!(near(*v[0].pts.last().unwrap(), [8.0, 0.0]));
        assert!(v[0].pts.iter().any(|p| p[1] < -0.5), "second half mirrors below the axis");
        let q = parse_path("M0 0Q2 4 4 0T8 0");
        assert!(q[0].pts.iter().any(|p| p[1] < -0.5));
    }

    #[test]
    fn garbage_does_not_panic() {
        assert!(parse_path("").is_empty());
        assert!(parse_path("L1 1").is_empty());
        assert!(parse_path("M1").is_empty());
        let _ = parse_path("M0 0 L 1");
        let _ = parse_path("M0 0 Q");
        let _ = parse_path("M0 0 a1 1 0 2 0 1 1");
    }

    #[test]
    fn elements_parse() {
        let v = parse_body(
            r#"<circle cx="12" cy="12" r="3"/><line x1="1" y1="2" x2="3" y2="4"/><polyline points="1,1 2,2 3,1"/><rect x="2" y="2" width="4" height="4"/><rect x="2" y="2" width="8" height="8" rx="2"/>"#,
        );
        assert_eq!(v.len(), 5);
        assert!(v[0].closed && v[3].closed && v[4].closed);
        assert_eq!(v[3].pts.len(), 4);
        assert!(v[4].pts.len() > 8);
        let f = parse_body(r#"<circle cx="5" cy="5" r="1" fill="currentColor"/>"#);
        assert!(f[0].fill);
    }

    #[test]
    fn every_icon_parses_and_stays_in_view() {
        let mut seen = std::collections::HashSet::new();
        for (name, _) in ICONS {
            assert!(seen.insert(*name), "duplicate icon {name}");
            let s = shapes(name);
            assert!(!s.is_empty(), "{name} has no shapes");
            for poly in s {
                assert!(poly.pts.len() >= 2, "{name} has a degenerate polyline");
                for p in &poly.pts {
                    assert!(p[0].is_finite() && p[1].is_finite(), "{name}: {p:?}");
                    assert!(
                        p[0] >= -0.5 && p[0] <= VIEW + 0.5 && p[1] >= -0.5 && p[1] <= VIEW + 0.5,
                        "{name} out of viewBox: {p:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn web_names_and_aliases_resolve() {
        for n in [
            "globe",
            "users",
            "user",
            "lock",
            "folder",
            "collection",
            "laptop",
            "building",
            "save",
            "bell",
            "search",
            "import",
            "download",
            "copy",
            "moon",
            "sun",
            "settings",
            "eye",
            "layout",
            "pane-right",
            "pane-bottom",
            "plus",
            "ws",
            "grpc",
            "mqtt",
            "http",
            "updown",
            "env",
            "history",
            "trash",
            "fork",
            "comment",
            "activity",
            "filter",
            "wrap",
        ] {
            assert!(names().any(|x| x == n), "missing web icon {n}");
        }
        for (a, t) in ALIASES {
            assert!(names().any(|x| x == *t), "alias {a} -> missing {t}");
            assert_eq!(shapes(a).as_ptr(), shapes(t).as_ptr());
        }
        // Unknown names fall back to a dot rather than panicking.
        assert_eq!(shapes("nope").len(), 1);
    }

    #[test]
    fn paints_into_a_painter() {
        let ctx = eframe::egui::Context::default();
        let out = ctx.run_ui(Default::default(), |ui| {
            for n in names() {
                icon(ui, n, 16.0, Color32::WHITE);
            }
            icon_button(ui, "plus", "Add", true);
            icon_button(ui, "plus", "", false);
        });
        out.drop_without_applying_deltas();
    }
}
