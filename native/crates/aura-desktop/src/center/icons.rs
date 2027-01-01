//! Stroke icons adapted from ui/lib/dashboardArt.ts (Lucide 0.468.0,
//! static/Lucide-LICENSE.txt). Paths are bundled for Rune's CPU renderer.
use rune::Icon;

macro_rules! glyph {
    ($name:ident, $path:literal) => {
        pub static $name: Icon = Icon {
            name: concat!("center-", stringify!($name)),
            view: 24.,
            body: concat!(
                r#"<path fill="none" stroke="currentColor" stroke-width="1.75" "#,
                r#"stroke-linecap="round" stroke-linejoin="round" d=""#,
                $path,
                r#""/>"#,
            ),
        };
    };
}
glyph!(GRID, "M3 3h7v9H3zM14 3h7v5h-7zM14 12h7v9h-7zM3 16h7v5H3z");
glyph!(
    LAYERS,
    "M12 2 2 7l10 5 10-5z M2 12l10 5 10-5 M2 17l10 5 10-5"
);
glyph!(
    APPS_ICON,
    "M4 3h16q1 0 1 1v16q0 1-1 1H4q-1 0-1-1V4q0-1 1-1 M3 9h18 M9 9v12"
);
glyph!(
    HISTORY,
    "M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8 M3 3v5h5 M12 7v5l4 2"
);
glyph!(
    SETTINGS,
    "M20 7h-9M14 17H5M10 7a3 3 0 1 1-6 0 3 3 0 1 1 6 0M20 17a3 3 0 1 1-6 0 3 3 0 1 1 6 0"
);
glyph!(
    HELP,
    "M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0 M9 9a3 3 0 1 1 4 2.83q-1 .45-1 2.17 M12 17h.01"
);
glyph!(
    SUN,
    "M16 12a4 4 0 1 1-8 0 4 4 0 1 1 8 0 M12 2v2 M12 20v2 M4.93 4.93l1.41 1.41 M17.66 17.66l1.41 1.41 M2 12h2 M20 12h2 M6.34 17.66l-1.41 1.41 M19.07 4.93l-1.41 1.41"
);
glyph!(MOON, "M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z");
glyph!(MONITOR, "M2 4h20v13H2z M12 17v4 M8 21h8");
glyph!(
    GLOBE,
    "M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0 M12 2a14.5 14.5 0 0 0 0 20 14.5 14.5 0 0 0 0-20 M2 12h20"
);
glyph!(
    LANGUAGES,
    "m5 8 6 6 M4 14l6-6 2-3 M2 5h12 M7 2h1 M12 22l5-10 5 10 M14 18h6"
);
glyph!(SERVICE, "M3 3h18v7H3z M3 14h18v7H3z M6 6.5h.01 M6 17.5h.01");
glyph!(
    SELECT,
    "M3 7V5a2 2 0 0 1 2-2h2 M17 3h2a2 2 0 0 1 2 2v2 M21 17v2a2 2 0 0 1-2 2h-2 M7 21H5a2 2 0 0 1-2-2v-2 M7 8h10 M7 12h10 M7 16h6"
);
glyph!(COPY, "M8 8h13v13H8z M4 16H3V3h13v1");
glyph!(
    KEYBOARD,
    "M2 5h20v14H2z M6 9h.01 M10 9h.01 M14 9h.01 M18 9h.01 M6 12h.01 M10 12h.01 M14 12h.01 M18 12h.01 M8 15h8"
);
glyph!(
    BUBBLE,
    "M21 15a3 3 0 0 1-3 3H9l-6 4V6a3 3 0 0 1 3-3h12a3 3 0 0 1 3 3z M8 9h8 M8 13h5"
);
glyph!(PAUSE, "M6 4h4v16H6z M14 4h4v16h-4z");
glyph!(PLAY, "M6 4l14 8-14 8z");
glyph!(RESET, "M3 11a9 9 0 1 1 2 7 M3 5v6h6");
glyph!(
    REFRESH,
    "M21 4v6h-6 M3 20v-6h6 M4 9a8.5 8.5 0 0 1 16.5 0 M20 15a8.5 8.5 0 0 1-16.5 0"
);
glyph!(CHECK, "M20 6 9 17l-5-5");
glyph!(PLUS, "M12 5v14M5 12h14");
glyph!(TRASH, "M3 6h18M9 6V3h6v3M5 6l1 15h12l1-15M10 10v7M14 10v7");
glyph!(DOWN, "m6 9 6 6 6-6");
glyph!(RIGHT, "m9 18 6-6-6-6");
glyph!(SEARCH, "M19 11a8 8 0 1 1-16 0 8 8 0 1 1 16 0 M17 17l5 5");
glyph!(
    SHIELD,
    "M12 2q4 3 8 3v7q0 6-8 10-8-4-8-10V5q4 0 8-3 M9 12l2 2 4-4"
);
