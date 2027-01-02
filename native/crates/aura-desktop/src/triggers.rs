//! Only explicit change notifications can dispatch a copy. Re-enabling the
//! listener, switching applications and our own writes establish a baseline.
use crate::{
    Event,
    selection::{ReadPolicy, Target, cursor},
    shared::{ReadError, Selection, Source, win32},
};
use aura_runtime::{config::AppConfig, windows_events::quiet};
use std::sync::mpsc::Sender;

pub const KEYS: [&str; 2] = ["Ctrl+Alt+T", "Ctrl+Shift+T"];
pub const INPUT_KEYS: [&str; 3] = ["Ctrl+Alt+I", "Ctrl+Shift+I", ""];

pub fn chord(key: &str) -> Option<rune::Shortcut> {
    let key = key.replace("CmdOrCtrl", "Ctrl");
    let parsed = rune::Shortcut::parse_on(&key, rune::KeyPlatform::Windows).ok()?;
    (parsed.mods != 0).then_some(parsed)
}

pub fn capture(event: &rune::KeyEvent) -> Option<String> {
    use rune::Key;
    let m = event.mods;
    if !m.ctrl && !m.alt {
        return None;
    }
    let name = match &event.key {
        Key::Command(c) if c.is_ascii_alphanumeric() => c.to_ascii_uppercase().to_string(),
        Key::Text(s) if s.len() == 1 && s.as_bytes()[0].is_ascii_alphanumeric() => {
            s.to_ascii_uppercase()
        }
        Key::Function(n @ 1..=24) => format!("F{n}"),
        Key::Text(s) if s == " " => "Space".into(),
        _ => return None,
    };
    let mut key = String::new();
    if m.ctrl {
        key.push_str("Ctrl+");
    }
    if m.alt {
        key.push_str("Alt+");
    }
    if m.shift {
        key.push_str("Shift+");
    }
    key.push_str(&name);
    chord(&key).map(|_| key)
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum Binding {
    #[default]
    Selection,
    Input,
}

impl Binding {
    // Presets populate the menu only. Restored chords use the same parser and
    // OS conflict checks as an edit via Shortcut::change.
    pub fn saved(self, config: &AppConfig, permitted: bool) -> &str {
        if !permitted {
            return "";
        }
        match self {
            Self::Selection => &config.hotkey,
            Self::Input => &config.desktop.manual_hotkey,
        }
    }
}

#[derive(Default)]
pub struct Shortcut {
    binding: Binding,
    current: Option<rune::ShortcutId>,
    pub generation: u64,
}
fn replace<T: Copy>(
    slot: &mut Option<T>,
    enable: bool,
    add: impl FnOnce() -> Result<T, ()>,
    remove: impl Fn(T) -> Result<(), ()>,
) -> Result<(), ()> {
    // Keep the previous OS registration until the replacement is active.
    let new = enable.then(add).transpose()?;
    if let Some(old) = *slot
        && remove(old).is_err()
    {
        if let Some(new) = new {
            let _ = remove(new);
        }
        return Err(());
    }
    *slot = new;
    Ok(())
}
impl Shortcut {
    pub fn input() -> Self {
        Self {
            binding: Binding::Input,
            ..Default::default()
        }
    }
    pub fn change<S: 'static>(
        &mut self,
        app: &rune::AppHandle<S>,
        send: Sender<Event>,
        key: &str,
    ) -> Result<(), ()> {
        let next = self.generation + 1;
        let binding = self.binding;
        replace(
            &mut self.current,
            !key.is_empty(),
            || {
                let chord = chord(key).ok_or(())?;
                app.register_shortcut(chord, move |_, _| {
                    let _ = send.send(Event::Hotkey(binding, next));
                })
                .map_err(|_| ())
            },
            |id| app.unregister_shortcut(id).map_err(|_| ()),
        )?;
        self.generation = next;
        Ok(())
    }
}

pub fn target(config: &AppConfig, restrict: Option<u32>) -> Option<Target> {
    let source = win32::explicit_source().ok()?;
    if restrict.is_some_and(|pid| pid != source.pid)
        || !config.desktop.allows(&source.id)
        || quiet()
    {
        return None;
    }
    Some(Target {
        source,
        point: cursor()?,
    })
}

#[derive(Default)]
pub struct Clipboard {
    last: Option<(Source, u64)>,
    pub writing: bool,
}
impl Clipboard {
    pub fn reset(&mut self) {
        self.last = None;
    }
    pub fn observe(
        &mut self,
        enabled: bool,
        changed: bool,
        source: impl FnOnce() -> Option<Target>,
        counter: impl FnOnce() -> Option<u64>,
    ) -> Option<(Target, u64)> {
        let current = || {
            if !enabled || self.writing {
                return None;
            }
            let t = source()?;
            Some((t, counter().filter(|s| *s != 0)?))
        };
        let Some((target, sequence)) = current() else {
            self.reset();
            return None;
        };
        let (previous, id) = self.last.replace((target.source.clone(), sequence))?;
        (changed && previous == target.source && sequence != id).then_some((target, sequence))
    }
}

pub fn read_copy(
    policy: ReadPolicy,
    allowed: impl Fn() -> bool,
    read: impl FnOnce() -> Option<String>,
) -> Selection {
    if !allowed() {
        return Err(ReadError::Blocked);
    }
    let text = read().ok_or(ReadError::Empty)?;
    if !allowed() {
        return Err(ReadError::Blocked);
    }
    policy.checked(text)
}

#[cfg(all(
    debug_assertions,
    feature = "standalone",
    not(feature = "standalone-package")
))]
pub fn verify_registration() {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    rune::orderly_exit();
    let app = rune::App::new(rune::AppSpec::new(
        "Aura shortcut test",
        (1., 1.),
        || (),
        |_, _| rune::el(),
    ))
    .args(vec![])
    .windowless()
    .keep_running()
    .cpu_first(rune::CpuFirst::Only);
    let handle = app.handle();
    let (report, rx) = std::sync::mpsc::channel();
    app.handle().update(move |_, _| {
        let (tx, _) = std::sync::mpsc::channel();
        let mut key = Shortcut::default();
        let mods = MOD_CONTROL | MOD_SHIFT | MOD_ALT;
        // Register on this thread only. Never synthesize a keypress or
        // unregister a chord unless the test itself acquired it.
        let ok = unsafe {
            let acquired = RegisterHotKey(None, 27851, mods, VK_F10.0.into()).is_ok();
            let first = key.change(&handle, tx.clone(), "Ctrl+Shift+Alt+F9").is_ok();
            let conflict = key
                .change(&handle, tx.clone(), "Ctrl+Shift+Alt+F10")
                .is_err();
            let old_blocked = RegisterHotKey(None, 27852, mods, VK_F9.0.into()).is_err();
            if !old_blocked {
                let _ = UnregisterHotKey(None, 27852);
            }
            if acquired {
                let _ = UnregisterHotKey(None, 27851);
            }
            acquired
                && first
                && conflict
                && old_blocked
                && key.generation == 1
                && key.change(&handle, tx, "").is_ok()
        };
        let _ = report.send(ok);
        handle.quit();
    });
    app.try_run().unwrap();
    assert!(rx.try_recv().unwrap());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::CursorAnchor;
    #[test]
    fn shortcut_conflict_preserves_registration_and_rollback_releases_new_id() {
        let mut key = Some(3);
        assert!(replace(&mut key, true, || Err(()), |_| panic!("lost old key")).is_err());
        assert_eq!(key, Some(3));
        let removed = std::cell::RefCell::new(vec![]);
        assert!(
            replace(
                &mut key,
                true,
                || Ok(7),
                |id| {
                    removed.borrow_mut().push(id);
                    (id != 3).then_some(()).ok_or(())
                }
            )
            .is_err()
        );
        assert_eq!(key, Some(3));
        assert_eq!(*removed.borrow(), [3, 7]);
    }
    #[test]
    fn disabled_and_self_copy_never_read_or_replay() {
        let mut c = Clipboard::default();
        let target = || {
            Some(Target {
                source: Source::fixture("editor", 1, 1),
                point: CursorAnchor { x: 0., y: 0. },
            })
        };
        assert!(c.observe(false, true, || panic!(), || panic!()).is_none());
        assert!(c.observe(true, true, target, || Some(1)).is_none());
        c.writing = true;
        assert!(c.observe(true, true, target, || panic!()).is_none());
        c.writing = false;
        assert!(c.observe(true, false, target, || Some(2)).is_none());
        assert!(c.observe(true, true, target, || Some(2)).is_none());
        assert!(c.observe(true, true, target, || Some(3)).is_some());
        assert!(c.observe(true, true, || None, || panic!()).is_none());
    }
    #[test]
    fn denies_before_and_after_clipboard_access_and_filters_credentials() {
        let policy = ReadPolicy::automatic(&AppConfig::default());
        assert!(read_copy(policy, || false, || panic!()).is_err());
        let live = std::cell::Cell::new(true);
        assert!(read_copy(policy, || live.replace(false), || Some("sample".into())).is_err());
        assert!(
            read_copy(
                policy,
                || true,
                || Some("password=not-a-real-secret".into())
            )
            .is_err()
        );
    }
}
