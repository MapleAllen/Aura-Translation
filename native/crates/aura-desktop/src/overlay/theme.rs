//! Colors and type sizes follow ui/app.css and AuraBubble.svelte.
use rune::Color;

pub(crate) struct Palette {
    pub paper: Color,
    pub ink: Color,
    pub dim: Color,
    pub border: Color,
    pub accent: Color,
    pub tint: Color,
    pub shadow: Color,
    pub error: Color,
}
impl Palette {
    pub fn new(dark: bool) -> Self {
        if dark {
            Self {
                paper: Color::srgb(0x263639),
                ink: Color::srgb(0xeef7f3),
                dim: Color::srgb(0xbdcfcd),
                border: Color::srgba(0xcbe8e426),
                accent: Color::srgb(0x49c9c7),
                tint: Color::srgb(0x2d474a),
                shadow: Color::srgba(0x00000072),
                error: Color::srgb(0xff8a95),
            }
        } else {
            Self {
                paper: Color::WHITE,
                ink: Color::srgb(0x173238),
                dim: Color::srgb(0x52676b),
                border: Color::srgba(0x1d3e431f),
                accent: Color::srgb(0x087984),
                tint: Color::srgb(0xe6f3f4),
                shadow: Color::srgba(0x1a3d4126),
                error: Color::srgb(0xb43f4e),
            }
        }
    }
}
