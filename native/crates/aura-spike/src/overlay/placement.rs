//! Sample once on the UI thread. Rune Rect uses display-local points, not desktop pixels.
use super::{HEIGHT, WIDTH};
use crate::telemetry as t;
use rune::{DisplayTarget, OverlayPlacement};
use serde_json::json;

#[cfg(windows)]
#[allow(unsafe_code)]
fn cursor() -> Option<(i32, i32)> {
    use rune_win32::Win32::{Foundation::POINT, UI::WindowsAndMessaging::GetCursorPos};
    let mut p = POINT::default();
    // SAFETY: GetCursorPos writes a single POINT to the live stack slot and retains nothing.
    (unsafe { GetCursorPos(&mut p) } != 0).then_some((p.x, p.y))
}

#[cfg(not(windows))]
fn cursor() -> Option<(i32, i32)> {
    None
}

// Keep the full canvas inside the work area. A line appearing later cannot change the side.
fn axis(pointer: i32, origin: i32, start: i32, extent: u32, scale: f64, size: f32) -> f32 {
    let gap = (8.0 * scale).round();
    let edge = f64::from(start);
    let last = (edge + f64::from(extent) - (f64::from(size) * scale).ceil()).max(edge);
    let after = f64::from(pointer) + gap;
    let before = f64::from(pointer) - gap - (f64::from(size) * scale).ceil();
    let pixel = (if after <= last { after } else { before }).clamp(edge, last);
    ((pixel - f64::from(origin)) / scale) as f32
}

pub(super) fn snapshot(cycle: usize, manual: bool) -> Option<(DisplayTarget, OverlayPlacement)> {
    let pointer = if manual { Some(cursor()?) } else { None };
    let screens = rune::displays();
    let display = match pointer {
        Some((x, y)) => screens.iter().find(|d| {
            let dx = i64::from(x) - i64::from(d.position.0);
            let dy = i64::from(y) - i64::from(d.position.1);
            (0..i64::from(d.size.0)).contains(&dx) && (0..i64::from(d.size.1)).contains(&dy)
        })?,
        None => screens
            .iter()
            .find(|d| d.primary)
            .or_else(|| screens.first())?,
    };
    let ((left, top), (w, h)) = display.work_area();
    let scale = display.scale;
    if !scale.is_finite() || scale <= 0. {
        return None;
    }
    let (px, py) = pointer.unwrap_or_else(|| {
        let x = left + w as i32 - 32;
        (
            x,
            if cycle % 2 == 0 {
                top + 60
            } else {
                top + h as i32 - 32
            },
        )
    });
    let (ox, oy) = display.position;
    let x = axis(px, ox, left, w, scale, WIDTH);
    let y = axis(py, oy, top, h, scale, HEIGHT);
    let origin = [
        ox + (f64::from(x) * scale).round() as i32,
        oy + (f64::from(y) * scale).round() as i32,
    ];
    t::log(
        "anchor",
        json!({"cycle":cycle,"origin_px":origin,"scale":scale,
        "work_px":[left,top,w,h],"canvas":[WIDTH,HEIGHT],"above":origin[1]<py,"left":origin[0]<px}),
    );
    Some((
        DisplayTarget::Id(display.id.clone()?),
        OverlayPlacement::Rect {
            x,
            y,
            width: WIDTH,
            height: HEIGHT,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn near_edge_flips_and_accounts_for_taskbar_on_negative_origin() {
        for scale in [1., 1.25, 1.5, 2.] {
            for (origin, start, size) in [(-1920, -1880, 1880), (0, 0, 1040), (1920, 1956, 1884)] {
                for offset in [0, 1, 40, 500, size - 1] {
                    let p = start + offset;
                    let local = axis(p, origin, start, size as u32, scale, WIDTH);
                    let actual = origin + (f64::from(local) * scale).round() as i32;
                    let right = actual + (f64::from(WIDTH) * scale).ceil() as i32;
                    assert!(actual >= start && right <= start + size);
                    if offset < 40 {
                        assert!(actual > p)
                    }
                    if offset == size - 1 {
                        assert!(right < p)
                    }
                }
            }
        }
    }
}
