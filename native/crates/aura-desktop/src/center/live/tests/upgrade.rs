//! v0.4.0 persisted field names (d0552476). Use JSON independent of today's
//! serializers so a renamed field cannot silently update both sides of a test.
use super::*;
use aura_runtime::config::settings_dir;
use serde_json::json;
use std::fs;

#[test]
fn v040_profile_pair_survives_first_launch_edit_and_restart() {
    let root = settings_dir();
    let config = root.join("config.json");
    let profiles = root.join("profiles.json");
    let history = root.join("history.json");
    let recipe = json!({
        "preset": "", "terms": "Aura=极光", "prompt": "Keep figures", "second": "",
        "stream": "json", "timeout": 90, "approved": "", "args": [], "env_name": ""
    });
    let c = json!({
        "desktop": {
            "version": 1, "selection": "modifier", "modifier": "Ctrl", "default_on": false,
            "local_only": true, "history": "manual", "check_updates": false, "dictionary": true,
            "rules": {"fixture": {"enabled": true, "name": "Fixture", "profile": "work"}}
        },
        "recipe": recipe, "api_key_storage": "system", "active_profile_id": "work",
        "provider": "compatible", "api_base_url": "http://127.0.0.1:8091/v1",
        "available_models": ["legacy"], "model": "legacy",
        "source_lang": "auto", "target_lang": "Japanese",
        "hotkey": "CmdOrCtrl+Shift+U", "aura_mode_enabled": false,
        "aura_guard_enabled": true, "window_pinned": false, "setup_completed": true,
        "notifications_enabled": false
    });
    let store = json!({"active_profile_id":"work","profiles":[{
        "id":"work", "name":"Work", "recipe":recipe, "api_key_storage":"system", "api_key":"",
        "provider":"compatible", "api_base_url":"http://127.0.0.1:8091/v1",
        "available_models":["legacy"], "model":"legacy", "source_lang":"auto", "target_lang":"Japanese"
    }]});
    let rows = json!([{
        "id":"fixture", "source_text":"read", "translated_text":"読む", "source_lang":"English",
        "target_lang":"Japanese", "model":"legacy", "provider":"compatible",
        "api_base_url":"http://127.0.0.1:8091/v1", "profile_id":"work",
        "status":"success", "created_at_ms":1
    }]);
    for (path, value) in [(&config, &c), (&profiles, &store), (&history, &rows)] {
        fs::write(path, serde_json::to_vec(value).unwrap()).unwrap();
    }
    let mut session = Session::restart();
    assert_eq!(fs::read(&config).unwrap(), serde_json::to_vec(&c).unwrap());
    assert_eq!(
        fs::read(&profiles).unwrap(),
        serde_json::to_vec(&store).unwrap()
    );
    assert_eq!(
        session.service.config.desktop.trigger("fixture"),
        "modifier"
    );
    assert!(session.service.config.desktop.manual_hotkey.is_empty());
    assert!(
        session
            .service
            .config
            .desktop
            .rules
            .values()
            .any(|rule| rule.profile == "work")
    );
    session.ui.click("service");
    session.ui.click("api-key");
    session.ui.paste("upgrade-test-key");
    session.ui.frame(0.1);
    session.ui.click("connection-save");
    session.ui.click("confirm");
    session.apply();
    assert!(session.ui.state.connection.is_none());
    drop(session);

    let mut restarted = Session::restart();
    let mut loaded = restarted.service.config.clone();
    assert!(loaded.desktop.dictionary && loaded.desktop.local_only);
    assert!(!loaded.notifications_enabled && !loaded.aura_mode_enabled);
    assert_eq!(loaded.hotkey, "CmdOrCtrl+Shift+U");
    assert_eq!(loaded.active_profile_id, "work");
    assert!(loaded.api_key.is_empty());
    aura_runtime::secrets::hydrate_api_key(&mut loaded).unwrap();
    assert_eq!(loaded.api_key, "upgrade-test-key");
    for file in [&config, &profiles, &history] {
        assert!(
            !fs::read_to_string(file)
                .unwrap()
                .contains("upgrade-test-key")
        );
    }
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(config).unwrap()).unwrap();
    let back: serde_json::Value = serde_json::from_slice(&fs::read(profiles).unwrap()).unwrap();
    assert_eq!(saved["desktop"]["version"], 1);
    assert_eq!(saved["recipe"], recipe);
    assert_eq!(back, store);
    restarted.history();
    assert!(restarted.events.try_recv().is_err());
    let entries = TranslationHistoryStore::load_with_issues().0.list();
    assert_eq!(entries[0].translated_text, "読む");
    assert_eq!(entries[0].profile_id.as_deref(), Some("work"));
}
