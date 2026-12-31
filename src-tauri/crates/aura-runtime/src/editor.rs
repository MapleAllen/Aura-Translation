//! Explicitly saved drafts and geometry belong to the native development
//! scope. Never persist a request, response, provider key or launch arguments.
use crate::{config, scope};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Draft {
    pub text: String,
    pub source: String,
    pub target: String,
    pub profile: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Placement {
    pub x: i32,
    pub y: i32,
    pub width: f32,
    pub height: f32,
    pub pinned: bool,
}

fn file(name: &str) -> Result<PathBuf, String> {
    let ctx = scope::context();
    if !ctx.scope.development() {
        return Err("Editor storage requires a development scope".into());
    }
    let path = ctx.settings.join(name);
    scope::check(&path)?;
    Ok(path)
}

pub fn load_placement() -> Option<Placement> {
    config::read_json::<Placement>(&file("editor-window.json").ok()?)
        .ok()
        .flatten()
        .filter(|p| p.width.is_finite() && p.height.is_finite() && p.width > 0. && p.height > 0.)
}
pub fn save_placement(value: &Placement) -> Result<(), String> {
    config::write_json(&file("editor-window.json")?, value)
}
pub fn load_draft() -> Result<Option<Draft>, String> {
    let draft = config::read_json::<Option<Draft>>(&file("editor-draft.json")?)?.flatten();
    if let Some(d) = &draft {
        validate_draft(d)?
    }
    Ok(draft)
}
fn validate_draft(d: &Draft) -> Result<(), String> {
    if d.text.chars().count() > 32000
        || d.text.contains('\0')
        || crate::aura_guard::detect_sensitive_clipboard(&d.text).is_some()
    {
        return Err("无法保存此草稿，请检查长度或敏感信息。".into());
    }
    Ok(())
}
pub fn save_draft(draft: Option<&Draft>) -> Result<(), String> {
    if let Some(d) = draft {
        validate_draft(d)?
    }
    let path = file("editor-draft.json")?;
    // Leave a damaged draft untouched.
    config::read_json::<Option<Draft>>(&path)?;
    config::write_json(&path, &draft)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn draft_and_placement_are_independent_and_failed_save_keeps_previous_text() {
        let mut d = Draft {
            text: "  草稿\n🦀  ".into(),
            source: "auto".into(),
            target: "English".into(),
            profile: "default".into(),
        };
        assert!(load_draft().unwrap().is_none());
        save_draft(Some(&d)).unwrap();
        let old = d.clone();
        d.text = "x".repeat(32001);
        assert!(save_draft(Some(&d)).is_err());
        d.text = "password=not-a-real-secret".into();
        assert!(save_draft(Some(&d)).is_err());
        assert_eq!(load_draft().unwrap(), Some(old));
        let p = Placement {
            x: -1400,
            y: 50,
            width: 880.,
            height: 565.,
            pinned: true,
        };
        save_placement(&p).unwrap();
        save_draft(None).unwrap();
        assert_eq!(load_placement(), Some(p));
        assert!(load_draft().unwrap().is_none());
    }
    #[test]
    fn unreadable_draft_is_never_overwritten() {
        let path = file("editor-draft.json").unwrap();
        std::fs::write(&path, b"{").unwrap();
        assert!(save_draft(None).is_err());
        assert_eq!(std::fs::read(path).unwrap(), b"{");
    }
}
