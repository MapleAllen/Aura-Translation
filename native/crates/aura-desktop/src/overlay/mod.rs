mod bubble;
mod icon;
mod placement;
pub(crate) mod theme;

use crate::{Event, Preferences, session::Panel, shared::CursorAnchor};
use bubble::Bubble;
use icon::IconState;
use placement::{HEIGHT, ICON, WIDTH};
use rune::{
    App, AppHandle, KeyPolicy, OverlayHandle, OverlayInput, OverlayOptions, OverlaySpec, Pixels,
    RendererKind, TrayIcon,
};
use std::sync::mpsc::Sender;

const MARK: &[u8] = include_bytes!("../../../../../static/aura-mark.png");

fn options() -> OverlayOptions {
    OverlayOptions {
        input: if crate::workload::active() {
            OverlayInput::None
        } else {
            OverlayInput::Regions
        },
        keys: KeyPolicy::None,
        follow_pointer: false,
        prewarm: false,
        ..Default::default()
    }
}

pub struct Windows {
    pub(crate) app: AppHandle<crate::editor::Editor>,
    icon: OverlayHandle<IconState>,
    bubble: OverlayHandle<Bubble>,
    events: Sender<Event>,
    visible: Option<u64>,
}

impl Windows {
    pub fn attach(
        app: &mut App<crate::editor::Editor>,
        prefs: Preferences,
        events: Sender<Event>,
    ) -> Result<(Self, TrayIcon), String> {
        let (w, h, rgba) =
            rune::image::png_rgba_bytes(MARK).ok_or("Aura mark could not be decoded")?;
        let tray = TrayIcon::rgba(w, h, rgba.clone());
        let icon = app.overlay(
            OverlaySpec::new("Aura · Selection", (ICON, ICON), icon::view)
                .options(options())
                .renderer(RendererKind::Cpu)
                .release_gpu_when_hidden(),
            IconState {
                token: None,
                mark: Pixels::from_rgba(w, h, rgba),
                preferences: prefs,
                send: events.clone(),
            },
        );
        let bubble = app.overlay(
            OverlaySpec::new("Aura · Translation", (WIDTH, HEIGHT), bubble::view)
                .options(options())
                .renderer(RendererKind::Cpu)
                .poll(bubble::poll)
                .release_gpu_when_hidden(),
            Bubble::new(prefs, events.clone()),
        );
        Ok((
            Self {
                app: app.handle(),
                icon,
                bubble,
                events,
                visible: None,
            },
            tray,
        ))
    }

    pub fn offer(&self, token: u64, point: CursorAnchor) {
        let icon = self.icon.clone();
        self.app.update_if(move |_, _| {
            if let Some((display, rect)) = placement::locate(point, (ICON, ICON), false) {
                icon.set_display(display);
                icon.set_placement(Some(rect));
                icon.update(move |s, tx| {
                    s.token = Some(token);
                    tx.instant();
                });
                icon.show();
            }
            false
        });
    }
    pub fn clear_icon(&self) {
        let icon = self.icon.clone();
        self.app.update_if(move |_, _| {
            icon.update(|s, _| s.token = None);
            icon.hide();
            false
        })
    }
    // Keep the previous result while waiting, but transfer the close target
    // immediately. A late click must not leave a new pinned stream running.
    pub fn rebind_pinned(&mut self, token: u64) {
        if self.visible.is_some() {
            self.visible = Some(token);
            let bubble = self.bubble.clone();
            self.app.update_if(move |_, _| {
                bubble.update(move |s, tx| s.rebind_pinned(token, tx));
                false
            });
        }
    }
    pub fn present(&mut self, panel: Panel) {
        let id = panel.token;
        let bubble = self.bubble.clone();
        let reveal = self.visible != Some(panel.token);
        let events = self.events.clone();
        let stay = panel.pinned && self.visible.is_some();
        self.visible = Some(panel.token);
        self.app.update_if(move |_, _| {
            if reveal && !stay {
                let Some((display, rect)) =
                    placement::locate(panel.anchor, (WIDTH, HEIGHT), panel.manual)
                else {
                    let _ = events.send(Event::DisplayFailed(id));
                    return false;
                };
                bubble.set_display(display);
                bubble.set_placement(Some(rect));
            }
            bubble.update(move |s, tx| s.show(panel, tx));
            if reveal && !stay {
                bubble.show();
            }
            // Observation only. A paint acknowledgment never advances a stream.
            if reveal || crate::workload::active() {
                bubble.after_presented(move |_, outcome, tx| {
                    tx.live_only();
                    if reveal && !outcome.is_presented() {
                        let _ = events.send(Event::DisplayFailed(id));
                    }
                    crate::workload::mark(
                        if outcome.is_presented() {
                            "present"
                        } else {
                            "skipped"
                        },
                        id,
                    );
                });
            }
            false
        });
    }
    pub fn clear_panel(&mut self) {
        if self.visible.take().is_none() {
            return;
        }
        let bubble = self.bubble.clone();
        self.app.update_if(move |_, _| {
            bubble.update(|s, _| s.panel = None);
            bubble.hide();
            false
        });
    }
    pub fn feedback(&self, token: u64, ok: bool) {
        let bubble = self.bubble.clone();
        self.app.update_if(move |_, _| {
            bubble.update(move |s, tx| s.feedback(token, ok, tx));
            false
        })
    }
    pub fn preferences(&self, prefs: Preferences) {
        let icon = self.icon.clone();
        let bubble = self.bubble.clone();
        self.app.update_if(move |editor, _| {
            icon.update(move |s, _| s.preferences = prefs);
            bubble.update(move |s, _| s.prefs = prefs);
            editor.preferences(prefs);
            true
        });
    }
    pub fn quit(&self) {
        self.app.quit();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mark_decodes_at_native_resolution() {
        let (w, h, bytes) = rune::image::png_rgba_bytes(MARK).unwrap();
        assert_eq!((w, h), (128, 128));
        assert_eq!(bytes.len(), w as usize * h as usize * 4);
        assert!(bytes.as_chunks::<4>().0.iter().any(|px| px[3] > 0));
        assert_eq!(ICON, 42.);
    }
    #[test]
    fn only_hit_regions_consume_clicks() {
        let config = options();
        assert_eq!(config.input, OverlayInput::Regions);
        assert_eq!(config.keys, KeyPolicy::None);
        assert!(!config.follow_pointer && !config.prewarm)
    }

    #[test]
    fn actual_icon_press_consumes_only_one_ticket() {
        let (send, receive) = std::sync::mpsc::channel();
        let (w, h, rgba) = rune::image::png_rgba_bytes(MARK).unwrap();
        let state = IconState {
            token: Some(24),
            mark: Pixels::from_rgba(w, h, rgba),
            preferences: Preferences::default(),
            send,
        };
        let mut rt = rune::Runtime::new(state, icon::view, (ICON, ICON), rune::Env::default());
        rt.set_renderer_kind(RendererKind::Cpu);
        rt.frame(0.);
        let (rect, _) = rt.presented("selection-icon").unwrap();
        assert_eq!(rect, [0., 0., 42., 42.]);
        for _ in 0..2 {
            rt.pointer_down(21., 21.);
            rt.pointer_up(21., 21.);
            rt.frame(0.02);
        }
        assert!(matches!(receive.try_recv(), Ok(Event::Accept(24))));
        assert!(receive.try_recv().is_err());
        assert!(rt.state.token.is_none());
    }
}
