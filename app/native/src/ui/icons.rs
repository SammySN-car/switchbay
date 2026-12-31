//! Lucide 0.460.0 (ISC, see `THIRD_PARTY_NOTICES.md`), the one icon set in the app.

use rune::Icon;

macro_rules! lucide {
    ($($id:ident, $name:literal, $body:literal;)*) => {
        $(pub static $id: Icon = Icon {
            name: $name,
            view: 24.0,
            body: concat!(
                r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">"#,
                $body,
                "</g>"
            ),
        };)*
    };
}

lucide! {
    LAYOUT_GRID, "lucide-layout-grid", r#"<rect width="7" height="7" x="3" y="3" rx="1"/><rect width="7" height="7" x="14" y="3" rx="1"/><rect width="7" height="7" x="14" y="14" rx="1"/><rect width="7" height="7" x="3" y="14" rx="1"/>"#;
    MENU, "lucide-menu", r#"<line x1="4" x2="20" y1="12" y2="12"/><line x1="4" x2="20" y1="6" y2="6"/><line x1="4" x2="20" y1="18" y2="18"/>"#;
    CIRCLE_ALERT, "lucide-circle-alert", r#"<circle cx="12" cy="12" r="10"/><line x1="12" x2="12" y1="8" y2="12"/><line x1="12" x2="12.01" y1="16" y2="16"/>"#;
    TRIANGLE_ALERT, "lucide-triangle-alert", r#"<path d="m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3"/><path d="M12 9v4"/><path d="M12 17h.01"/>"#;
    CIRCLE_CHECK, "lucide-circle-check", r#"<circle cx="12" cy="12" r="10"/><path d="m9 12 2 2 4-4"/>"#;
    LOADER_CIRCLE, "lucide-loader-circle", r#"<path d="M21 12a9 9 0 1 1-6.219-8.56"/>"#;
    CIRCLE, "lucide-circle", r#"<circle cx="12" cy="12" r="10"/>"#;
    CIRCLE_DASHED, "lucide-circle-dashed", r#"<path d="M10.1 2.182a10 10 0 0 1 3.8 0"/><path d="M13.9 21.818a10 10 0 0 1-3.8 0"/><path d="M17.609 3.721a10 10 0 0 1 2.69 2.7"/><path d="M2.182 13.9a10 10 0 0 1 0-3.8"/><path d="M20.279 17.609a10 10 0 0 1-2.7 2.69"/><path d="M21.818 10.1a10 10 0 0 1 0 3.8"/><path d="M3.721 6.391a10 10 0 0 1 2.7-2.69"/><path d="M6.391 20.279a10 10 0 0 1-2.69-2.7"/>"#;
    CIRCLE_HELP, "lucide-circle-help", r#"<circle cx="12" cy="12" r="10"/><path d="M9.09 9a3 3 0 0 1 5.83 1c0 2-3 3-3 3"/><path d="M12 17h.01"/>"#;
    CIRCLE_MINUS, "lucide-circle-minus", r#"<circle cx="12" cy="12" r="10"/><path d="M8 12h8"/>"#;
    CHEVRON_UP, "lucide-chevron-up", r#"<path d="m18 15-6-6-6 6"/>"#;
    CHEVRON_DOWN, "lucide-chevron-down", r#"<path d="m6 9 6 6 6-6"/>"#;
    X, "lucide-x", r#"<path d="M18 6 6 18"/><path d="m6 6 12 12"/>"#;
}
