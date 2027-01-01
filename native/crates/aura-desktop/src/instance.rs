//! Session-local locks are held until the desktop worker has stopped.
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use windows::{
    Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, GetLastError},
        System::Threading::CreateMutexW,
    },
    core::HSTRING,
};

pub(super) struct Instance {
    _product: OwnedHandle,
    #[cfg(feature = "standalone-package")]
    _shared_profile: OwnedHandle,
}

fn try_lock(name: &str) -> Result<Option<OwnedHandle>, String> {
    // Tests exercise the same kernel objects without touching a running app.
    #[cfg(test)]
    let name = format!("{name}.test-{}", std::process::id());
    let name = HSTRING::from(name);
    // SAFETY: the name lives through CreateMutexW. Each successful call returns
    // one owned handle, including when opening an existing mutex.
    unsafe {
        let handle = CreateMutexW(None, false, &name).map_err(|_| "Cannot create instance lock")?;
        let exists = GetLastError() == ERROR_ALREADY_EXISTS;
        let lock = OwnedHandle::from_raw_handle(handle.0);
        Ok((!exists).then_some(lock))
    }
}

impl Instance {
    pub(super) fn claim() -> Result<Option<Self>, String> {
        let name = if cfg!(feature = "dsh-package") {
            r"Local\aura-translation-dsh-rune"
        } else if cfg!(feature = "standalone-package") {
            r"Local\aura-translation-rune"
        } else if cfg!(feature = "dsh-companion") {
            r"Local\aura-translation-dsh-native-dev"
        } else {
            r"Local\aura-translation-native-dev"
        };
        let Some(product) = try_lock(name)? else {
            return Ok(None);
        };
        // Only another Rune instance understands our activation events. The
        // Tauri single-instance plugin uses <identifier>-sim in this session.
        // A conflict there must stop startup before Service opens shared data.
        Ok(Some(Self {
            _product: product,
            #[cfg(feature = "standalone-package")]
            _shared_profile: try_lock("com.aura.translation-sim")?
                .ok_or("Exit the previous version of Aura Translation before starting Rune.")?,
        }))
    }
}

#[test]
fn shared_storage_excludes_the_other_shell_in_either_start_order() {
    let config: serde_json::Value =
        serde_json::from_str(include_str!("../../../../src-tauri/tauri.conf.json")).unwrap();
    let name = format!("{}-sim", config["identifier"].as_str().unwrap());
    let legacy = try_lock(&name).unwrap().unwrap();
    if cfg!(feature = "standalone-package") {
        assert!(Instance::claim().is_err(), "legacy owns the shared profile");
    } else {
        assert!(Instance::claim().unwrap().is_some(), "isolated profile");
    }
    drop(legacy);

    let primary = Instance::claim().unwrap().unwrap();
    assert!(
        Instance::claim().unwrap().is_none(),
        "duplicate Rune launch"
    );
    assert_eq!(
        try_lock(&name).unwrap().is_none(),
        cfg!(feature = "standalone-package")
    );
    drop(primary);
    assert!(try_lock(&name).unwrap().is_some());
}
