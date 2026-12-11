//! Small line icons drawn as SVG, so they look the same everywhere. Emoji and rare Unicode
//! symbols show as empty boxes on Linux systems without the right fonts (Mint, for one).
use leptos::prelude::*;

/// The SVG body of each icon (24×24 grid, 2px stroke, drawn with `currentColor`).
fn paths(name: &str) -> &'static str {
    match name {
        "globe" => r#"<circle cx="12" cy="12" r="9"/><ellipse cx="12" cy="12" rx="4" ry="9"/><path d="M3 12h18"/>"#,
        "users" => r#"<circle cx="9" cy="8" r="3.5"/><path d="M3 20c0-3.3 2.7-6 6-6s6 2.7 6 6"/><circle cx="17" cy="9" r="2.5"/><path d="M17 14c2.5 0 4 2 4 5"/>"#,
        "user" => r#"<circle cx="12" cy="8" r="4"/><path d="M4 21c0-4.4 3.6-7 8-7s8 2.6 8 7"/>"#,
        "lock" => r#"<rect x="5" y="11" width="14" height="10" rx="2"/><path d="M8 11V8a4 4 0 0 1 8 0v3"/>"#,
        "folder" => r#"<path d="M3 7a2 2 0 0 1 2-2h4l2 2.5h8a2 2 0 0 1 2 2V18a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>"#,
        "collection" => r#"<rect x="4" y="8" width="16" height="12" rx="2"/><path d="M6.5 5h11M9 2.5h6"/>"#,
        "laptop" => r#"<rect x="5" y="5" width="14" height="10" rx="1.5"/><path d="M2 19h20"/>"#,
        "save" => r#"<path d="M5 3h11l3 3v13a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2z"/><path d="M8 3v5h7V3M8 21v-6h8v6"/>"#,
        "bell" => r#"<path d="M6 16v-5a6 6 0 0 1 12 0v5l2 2H4z"/><path d="M10 21h4"/>"#,
        "search" => r#"<circle cx="11" cy="11" r="6.5"/><path d="M20 20l-4.4-4.4"/>"#,
        "import" => r#"<path d="M12 15V4M7 9l5-5 5 5M5 15v4h14v-4"/>"#,
        "download" => r#"<path d="M12 4v11M7 10l5 5 5-5M5 20h14"/>"#,
        "copy" => r#"<rect x="9" y="9" width="11" height="11" rx="2"/><path d="M15 9V6a2 2 0 0 0-2-2H6a2 2 0 0 0-2 2v7a2 2 0 0 0 2 2h3"/>"#,
        "moon" => r#"<path d="M20 14.5A8 8 0 0 1 9.5 4a8 8 0 1 0 10.5 10.5z"/>"#,
        "sun" => r#"<circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4"/>"#,
        "settings" => r#"<path d="M4 6h9M17 6h3M4 12h3M11 12h9M4 18h11M19 18h1"/><circle cx="15" cy="6" r="2"/><circle cx="9" cy="12" r="2"/><circle cx="17" cy="18" r="2"/>"#,
        "eye" => r#"<path d="M2 12s3.6-7 10-7 10 7 10 7-3.6 7-10 7S2 12 2 12z"/><circle cx="12" cy="12" r="3"/>"#,
        "layout" => r#"<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M9 4v16"/>"#,
        "pane-right" => r#"<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M13 4v16"/>"#,
        "pane-bottom" => r#"<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M3 13h18"/>"#,
        "plus" => r#"<path d="M12 5v14M5 12h14"/>"#,
        "ws" => r#"<path d="M3 9c3-4 6-4 9 0s6 4 9 0M3 15c3-4 6-4 9 0s6 4 9 0"/>"#,
        "grpc" => r#"<path d="M12 3l8 4.5v9L12 21l-8-4.5v-9z"/><path d="M8 12h8M12 8v8"/>"#,
        "mqtt" => r#"<circle cx="12" cy="12" r="2"/><path d="M8.5 15.5a5 5 0 0 1 0-7M15.5 8.5a5 5 0 0 1 0 7M5.6 18.4a9 9 0 0 1 0-12.8M18.4 5.6a9 9 0 0 1 0 12.8"/>"#,
        "http" => r#"<path d="M4 8h14M14 4l4 4-4 4M20 16H6M10 12l-4 4 4 4"/>"#,
        "updown" => r#"<path d="M8 20V4M4 8l4-4 4 4M16 4v16M12 16l4 4 4-4"/>"#,
        "env" => r#"<circle cx="12" cy="12" r="8.5"/><circle cx="12" cy="12" r="3"/>"#,
        "history" => r#"<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 2"/>"#,
        "trash" => r#"<path d="M4 7h16M10 11v6M14 11v6M6 7l1 13h10l1-13M9 7V4h6v3"/>"#,
        "fork" => r#"<circle cx="6" cy="5" r="2"/><circle cx="18" cy="5" r="2"/><circle cx="12" cy="19" r="2"/><path d="M6 7v2a3 3 0 0 0 3 3h6a3 3 0 0 0 3-3V7M12 12v5"/>"#,
        "comment" => r#"<path d="M4 5h16v11H9l-5 4z"/>"#,
        "activity" => r#"<path d="M3 12h4l3-7 4 14 3-7h4"/>"#,
        "filter" => r#"<path d="M4 5h16l-6 7.5V19l-4 2v-8.5z"/>"#,
        "wrap" => r#"<path d="M4 6h16M4 12h13a3 3 0 0 1 0 6h-4M15 16l-2 2 2 2M4 18h5"/>"#,
        _ => r#"<circle cx="12" cy="12" r="3"/>"#,
    }
}

/// An inline icon, sized to the text around it.
pub fn icon(name: &'static str) -> impl IntoView {
    view! {
        <svg class="ico-svg" viewBox="0 0 24 24" width="1em" height="1em" fill="none" stroke="currentColor"
            stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" inner_html=paths(name)></svg>
    }
}
