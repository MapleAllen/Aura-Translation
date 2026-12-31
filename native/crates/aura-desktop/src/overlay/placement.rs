use crate::shared::{CursorAnchor, place};
use rune::{DisplayTarget, OverlayPlacement};

pub const ICON: f32 = 42.;
pub const WIDTH: f32 = 414.;
pub const HEIGHT: f32 = 350.;

#[derive(Clone, Copy)]
struct Work {
    origin: (i32, i32),
    area: ((i32, i32), (u32, u32)),
    scale: f64,
}

impl Work {
    fn rect(self, at: CursorAnchor, size: (f32, f32)) -> OverlayPlacement {
        let ((left, top), (w, h)) = self.area;
        let scale = self.scale;
        let width = (size.0 as f64 * scale).ceil().min(w as f64);
        let height = (size.1 as f64 * scale).ceil().min(h as f64);
        let x = place(at.x, left.into(), w.into(), width, 0., false);
        let y = place(at.y, top.into(), h.into(), height, 14. * scale, true);
        // Rune Rect is relative to the display. Never scale a desktop origin.
        OverlayPlacement::Rect {
            x: ((x.round() - self.origin.0 as f64) / scale) as f32,
            y: ((y.round() - self.origin.1 as f64) / scale) as f32,
            width: (width / scale) as f32,
            height: (height / scale) as f32,
        }
    }
}

/// Called on Rune's event thread, once per show. The anchor comes from the
/// selection release, not the pointer's later location over a button.
pub fn locate(at: CursorAnchor, size: (f32, f32)) -> Option<(DisplayTarget, OverlayPlacement)> {
    let displays = rune::displays();
    let d = displays.iter().find(|d| {
        let x = at.x - d.position.0 as f64;
        let y = at.y - d.position.1 as f64;
        (0. ..d.size.0 as f64).contains(&x) && (0. ..d.size.1 as f64).contains(&y)
    })?;
    let work = Work {
        origin: d.position,
        area: d.work_area(),
        scale: d.scale,
    };
    Some((DisplayTarget::Id(d.id.clone()?), work.rect(at, size)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_shot_placement_flips_and_clamps_on_negative_dpi_scaled_screens() {
        for scale in [1., 1.25, 1.5, 2.] {
            let work = Work {
                origin: (-1920, -300),
                area: ((-1880, -300), (1880, 1010)),
                scale,
            };
            for size in [(ICON, ICON), (WIDTH, HEIGHT)] {
                let OverlayPlacement::Rect {
                    x,
                    y,
                    width,
                    height,
                } = work.rect(CursorAnchor { x: -1919., y: 709. }, size)
                else {
                    unreachable!()
                };
                assert!((x as f64 * scale - 40.).abs() < 0.001);
                assert!((y + height) as f64 * scale <= 1009.);
                assert!(y >= 0. && (width - size.0).abs() < 1.);
            }
        }
    }
}
