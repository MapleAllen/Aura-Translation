//! Follow the management window's Workbench palette.
use rune::Color;

pub(crate) struct Palette {
    pub dark: bool,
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
                dark,
                paper: Color::srgb(0x38414a),
                ink: Color::srgb(0xf6f8fa),
                dim: Color::srgb(0xc7d1da),
                border: Color::srgb(0x57636e),
                accent: Color::srgb(0x8bc0ff),
                tint: Color::srgb(0x354c68),
                shadow: Color::srgba(0x00000072),
                error: Color::srgb(0xff8a95),
            }
        } else {
            Self {
                dark,
                paper: Color::WHITE,
                ink: Color::srgb(0x23262b),
                dim: Color::srgb(0x525862),
                border: Color::srgb(0xced1d6),
                accent: Color::srgb(0x1664bb),
                tint: Color::srgb(0xe5f0fd),
                shadow: Color::srgba(0x1a3d4126),
                error: Color::srgb(0xb43f4e),
            }
        }
    }
}
