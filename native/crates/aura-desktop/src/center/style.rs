//! Logical points. The graphite rail and toolbar remain distinct from the
//! continuous work surface. Workbench uses separate blues for links,
//! selection indicators, and the text on a tinted row.
use rune::{Color, El, TextStyle, el, text};

pub const RAIL: f32 = 72.;
pub const HEADER: f32 = 52.;
pub const FOOTER: f32 = 36.;
pub const RADIUS: f32 = 5.;
pub const CONTROL: f32 = 34.;
pub const GROUP: f32 = 36.;

pub struct Style {
    pub rail: Color,
    pub bar: Color,
    pub canvas: Color,
    pub field: Color,
    pub popup: Color,
    pub line: Color,
    pub edge: Color,
    pub ink: Color,
    pub dim: Color,
    pub subtle: Color,
    pub accent: Color,
    pub indicator: Color,
    pub active: Color,
    pub active_ink: Color,
    pub primary: Color,
    pub primary_hover: Color,
    pub primary_pressed: Color,
    pub selection: Color,
    pub hover: Color,
    pub warning: Color,
    pub shadow: Color,
    pub inset: f32,
    pub row: f32,
    pub status_height: f32,
    pub before_config: f32,
    pub before_triggers: f32,
    pub compact: bool,
}
impl Style {
    pub fn new(dark: bool, (width, height): (f32, f32)) -> Self {
        let tone = |night, day| Color::srgb(if dark { night } else { day });
        let indicator = Color::srgb(0x2880f0);
        let compact = width < 880. || height < 635.;
        let (status_height, before_config, before_triggers) = if compact {
            (62., 10., 12.)
        } else {
            (80., 20., 24.)
        };
        // The overview has two group headings, six dividers and seven fields.
        let chrome =
            HEADER + FOOTER + status_height + before_config + before_triggers + 2. * GROUP + 6.;
        Self {
            rail: tone(0x242b33, 0xeaebee),
            bar: tone(0x2b323b, 0xf2f3f5),
            canvas: tone(0x38414a, 0xffffff),
            field: tone(0x323a43, 0xf5f6f8),
            popup: tone(0x303942, 0xffffff),
            line: Color::srgba(if dark { 0xffffff16 } else { 0x25282e1c }),
            edge: tone(0x57636e, 0xced1d6),
            ink: tone(0xf6f8fa, 0x23262b),
            dim: tone(0xc7d1da, 0x525862),
            subtle: tone(0xb4bfc9, 0x616873),
            accent: tone(0x8bc0ff, 0x1664bb),
            indicator,
            active: indicator.alpha(if dark { 0.18 } else { 0.12 }),
            active_ink: tone(0xc1e0ff, 0x185496),
            // Solid buttons need a slightly deeper blue for 14 pt white labels.
            primary: Color::srgb(0x2173dd),
            primary_hover: Color::srgb(0x1c68cc),
            primary_pressed: Color::srgb(0x1859b1),
            selection: tone(0x315c89, 0xbadaff),
            hover: Color::srgba(if dark { 0xffffff10 } else { 0x25282e0e }),
            warning: tone(0xffd088, 0x855315),
            shadow: Color::srgba(if dark { 0x060d1666 } else { 0x20232a26 }),
            inset: if compact { 20. } else { 32. },
            row: ((height - chrome) / 7.).clamp(40., 57.),
            status_height,
            before_config,
            before_triggers,
            compact,
        }
    }
}
pub fn font(size: f32, weight: f32) -> TextStyle {
    TextStyle::new(size, weight).lh((size * 1.47).round())
}
pub fn label(value: impl Into<String>, size: f32, weight: f32, color: Color) -> El {
    text(value.into()).font(font(size, weight)).color(color)
}
pub fn gap() -> El {
    el().grow(1.)
}
pub fn line(p: &Style) -> El {
    el().h(1.).w_full().fill(p.line)
}
pub fn mark(color: Color) -> El {
    el().size(8., 8.).radius(4.).fill(color)
}
