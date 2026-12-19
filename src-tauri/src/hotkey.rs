use tauri_plugin_global_shortcut::{Code, Modifiers, Shortcut};

pub fn default_hotkey() -> &'static str {
    ""
}

pub fn normalize_persisted_hotkey(hotkey: &str) -> String {
    hotkey.trim().to_owned()
}

pub fn register_if_missing(
    hotkey: &str,
    is_registered: impl FnOnce(Shortcut) -> bool,
    register: impl FnOnce(Shortcut) -> Result<(), String>,
) -> Result<(), String> {
    let shortcut = parse_hotkey(hotkey)?;
    if is_registered(shortcut) {
        return Ok(());
    }
    register(shortcut)
}

/// Parse an Electron-style accelerator string into a Tauri `Shortcut`.
///
/// # Format
/// Tokens are joined by `+`. The last token is the key; all preceding tokens
/// are modifiers. Examples: `"CmdOrCtrl+T"`, `"Alt+Shift+F"`, `"Ctrl+Shift+5"`.
///
/// # Modifier tokens
/// | Token | Mapped to |
/// |---|---|
/// | `Ctrl` | `Modifiers::CONTROL` |
/// | `CmdOrCtrl` | `Modifiers::CONTROL` (Windows/Linux), `Modifiers::SUPER` (macOS) |
/// | `Alt` | `Modifiers::ALT` |
/// | `Shift` | `Modifiers::SHIFT` |
/// | `Meta` / `Super` / `Cmd` | `Modifiers::META` |
///
/// # Key tokens
/// Single alpha characters (`A`–`Z`, case-insensitive) → `Code::KeyA`…`Code::KeyZ`
/// Single digits (`0`–`9`) → `Code::Digit0`…`Code::Digit9`
/// F1–F12, Space and punctuation use the physical KeyboardEvent.code name.
///
/// # Errors
/// Returns `Err(String)` for empty input, missing modifiers, unknown modifiers,
/// unknown key codes, or input with no key token.
pub fn parse_hotkey(s: &str) -> Result<Shortcut, String> {
    let s = s.trim();
    if s.is_empty() {
        return Err("快捷键为空。".to_string());
    }

    let parts: Vec<&str> = s.split('+').collect();
    if parts.is_empty() {
        return Err("快捷键为空。".to_string());
    }

    // All tokens except the last are modifiers; the last is the key.
    let (modifier_tokens, key_tokens) = parts.split_at(parts.len() - 1);
    let key_token = key_tokens[0].trim();

    if modifier_tokens.is_empty() {
        return Err("快捷键至少需要包含一个修饰键。".to_string());
    }

    // Build modifier bitmask
    let mut modifiers = Modifiers::empty();
    for token in modifier_tokens {
        let token = token.trim();
        match token {
            "Ctrl" => modifiers |= Modifiers::CONTROL,
            "CmdOrCtrl" => {
                #[cfg(target_os = "macos")]
                {
                    modifiers |= Modifiers::SUPER;
                }
                #[cfg(not(target_os = "macos"))]
                {
                    modifiers |= Modifiers::CONTROL;
                }
            }
            "Alt" => modifiers |= Modifiers::ALT,
            "Shift" => modifiers |= Modifiers::SHIFT,
            "Meta" | "Super" | "Cmd" => modifiers |= Modifiers::SUPER,
            other => return Err(format!("未知修饰键：'{}'", other)),
        }
    }

    // Map key token to Code
    let code = parse_key_code(key_token)?;

    Ok(Shortcut::new(Some(modifiers), code))
}

fn parse_key_code(token: &str) -> Result<Code, String> {
    match token {
        "F1" => return Ok(Code::F1),
        "F2" => return Ok(Code::F2),
        "F3" => return Ok(Code::F3),
        "F4" => return Ok(Code::F4),
        "F5" => return Ok(Code::F5),
        "F6" => return Ok(Code::F6),
        "F7" => return Ok(Code::F7),
        "F8" => return Ok(Code::F8),
        "F9" => return Ok(Code::F9),
        "F10" => return Ok(Code::F10),
        "F11" => return Ok(Code::F11),
        "F12" => return Ok(Code::F12),
        "Space" => return Ok(Code::Space),
        "Comma" => return Ok(Code::Comma),
        "Period" => return Ok(Code::Period),
        "Slash" => return Ok(Code::Slash),
        "Backslash" => return Ok(Code::Backslash),
        "Semicolon" => return Ok(Code::Semicolon),
        "Quote" => return Ok(Code::Quote),
        "Backquote" => return Ok(Code::Backquote),
        "BracketLeft" => return Ok(Code::BracketLeft),
        "BracketRight" => return Ok(Code::BracketRight),
        "Minus" => return Ok(Code::Minus),
        "Equal" => return Ok(Code::Equal),
        _ => {}
    }
    // Single character: alpha or digit
    let mut chars = token.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => match c.to_ascii_uppercase() {
            'A' => Ok(Code::KeyA),
            'B' => Ok(Code::KeyB),
            'C' => Ok(Code::KeyC),
            'D' => Ok(Code::KeyD),
            'E' => Ok(Code::KeyE),
            'F' => Ok(Code::KeyF),
            'G' => Ok(Code::KeyG),
            'H' => Ok(Code::KeyH),
            'I' => Ok(Code::KeyI),
            'J' => Ok(Code::KeyJ),
            'K' => Ok(Code::KeyK),
            'L' => Ok(Code::KeyL),
            'M' => Ok(Code::KeyM),
            'N' => Ok(Code::KeyN),
            'O' => Ok(Code::KeyO),
            'P' => Ok(Code::KeyP),
            'Q' => Ok(Code::KeyQ),
            'R' => Ok(Code::KeyR),
            'S' => Ok(Code::KeyS),
            'T' => Ok(Code::KeyT),
            'U' => Ok(Code::KeyU),
            'V' => Ok(Code::KeyV),
            'W' => Ok(Code::KeyW),
            'X' => Ok(Code::KeyX),
            'Y' => Ok(Code::KeyY),
            'Z' => Ok(Code::KeyZ),
            '0' => Ok(Code::Digit0),
            '1' => Ok(Code::Digit1),
            '2' => Ok(Code::Digit2),
            '3' => Ok(Code::Digit3),
            '4' => Ok(Code::Digit4),
            '5' => Ok(Code::Digit5),
            '6' => Ok(Code::Digit6),
            '7' => Ok(Code::Digit7),
            '8' => Ok(Code::Digit8),
            '9' => Ok(Code::Digit9),
            other => Err(format!("不支持的按键：'{}'", other)),
        },
        _ => Err(format!("不支持的按键片段：'{}'", token)),
    }
}

// ── Tests ──────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_conflict_can_retry_the_saved_hotkey_once_without_fallback() {
        let mut registered = None;
        let mut attempts = Vec::new();
        let saved = "Ctrl+K";
        let mut bind = |occupied| {
            let current = registered;
            register_if_missing(
                saved,
                |key| current == Some(key),
                |key| {
                    attempts.push(key);
                    if occupied {
                        return Err("occupied".into());
                    }
                    registered = Some(key);
                    Ok(())
                },
            )
        };
        assert_eq!(bind(true), Err("occupied".into()));
        bind(false).unwrap();
        bind(false).unwrap();
        let key = parse_hotkey(saved).unwrap();
        assert_eq!(attempts, vec![key, key]);
        assert_eq!(registered, Some(key));
    }

    #[test]
    fn ctrl_t_parses() {
        let s = parse_hotkey("CmdOrCtrl+T").expect("should parse");
        #[cfg(target_os = "macos")]
        assert_eq!(s.mods, Modifiers::SUPER);
        #[cfg(not(target_os = "macos"))]
        assert_eq!(s.mods, Modifiers::CONTROL);
        assert_eq!(s.key, Code::KeyT);
    }

    #[test]
    fn explicit_control_and_command_bind_distinct_keys() {
        for (input, expected) in [
            ("Ctrl+K", Modifiers::CONTROL),
            ("Cmd+K", Modifiers::SUPER),
            ("Ctrl+Cmd+K", Modifiers::CONTROL | Modifiers::SUPER),
            (
                "Ctrl+Meta+Alt+Shift+K",
                Modifiers::CONTROL | Modifiers::SUPER | Modifiers::ALT | Modifiers::SHIFT,
            ),
        ] {
            let shortcut = parse_hotkey(&normalize_persisted_hotkey(input)).unwrap();
            assert_eq!(shortcut.mods, expected);
            assert_eq!(shortcut.key, Code::KeyK);
        }
    }

    #[test]
    fn alt_shift_f_parses() {
        let s = parse_hotkey("Alt+Shift+F").expect("should parse");
        let expected = Modifiers::ALT | Modifiers::SHIFT;
        assert_eq!(s.mods, expected);
        assert_eq!(s.key, Code::KeyF);
    }

    #[test]
    fn lowercase_key_parses() {
        let s = parse_hotkey("Ctrl+t").expect("should parse");
        assert_eq!(s.key, Code::KeyT);
    }

    #[test]
    fn digit_key_parses() {
        let s = parse_hotkey("Alt+5").expect("should parse");
        assert_eq!(s.key, Code::Digit5);
    }

    #[test]
    fn empty_string_errors() {
        assert!(parse_hotkey("").is_err());
    }

    #[test]
    fn whitespace_only_errors() {
        assert!(parse_hotkey("   ").is_err());
    }

    #[test]
    fn unknown_modifier_errors() {
        assert!(parse_hotkey("Win+T").is_err());
    }

    #[test]
    fn single_key_errors() {
        assert!(parse_hotkey("T").is_err());
    }

    #[test]
    fn extended_windows_accelerators_are_recordable() {
        for (key, expected) in [
            ("F1", Code::F1),
            ("F12", Code::F12),
            ("Space", Code::Space),
            ("Comma", Code::Comma),
            ("Slash", Code::Slash),
            ("Equal", Code::Equal),
        ] {
            let shortcut = parse_hotkey(&format!("Ctrl+{key}")).unwrap();
            assert_eq!(shortcut.key, expected);
        }
    }

    #[test]
    fn unsupported_key_errors() {
        // Multi-char tokens that aren't handled
        assert!(parse_hotkey("Ctrl+F13").is_err());
    }

    #[test]
    fn meta_modifier_parses() {
        let s = parse_hotkey("Meta+Space").unwrap();
        assert_eq!(s.mods, Modifiers::SUPER);
    }

    #[test]
    fn unbound_by_default_and_preserves_existing_bindings() {
        assert_eq!(default_hotkey(), "");
        assert_eq!(normalize_persisted_hotkey("   "), "");
        for key in ["CmdOrCtrl+T", "Alt+Shift+T", "Cmd+Shift+J", "Ctrl+5"] {
            assert_eq!(normalize_persisted_hotkey(key), key);
            assert!(parse_hotkey(key).is_ok());
        }
    }
}
