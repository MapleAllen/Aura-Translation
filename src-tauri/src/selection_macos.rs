//! Accessibility reads are scoped to the frontmost process. No simulated copy.
use super::*;
use objc2::rc::autoreleasepool;
use objc2_app_kit::{
    NSApplicationActivationPolicy, NSBitmapImageFileType, NSBitmapImageRep, NSWorkspace,
};
use objc2_foundation::{NSBundle, NSDictionary, NSSize, NSString};
use std::ffi::c_void;

type Ref = *const c_void;
#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXUIElementCreateApplication(pid: i32) -> Ref;
    fn AXUIElementCopyAttributeValue(element: Ref, attribute: Ref, value: *mut Ref) -> i32;
    fn AXUIElementSetMessagingTimeout(element: Ref, timeout: f32) -> i32;
    fn AXUIElementGetTypeID() -> usize;
    fn AXUIElementGetPid(element: Ref, pid: *mut i32) -> i32;
    fn CGEventSourceButtonState(state: i32, button: u32) -> bool;
    fn CGEventSourceKeyState(state: i32, key: u16) -> bool;
    fn CGEventSourceFlagsState(state: i32) -> u64;
}
#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(value: Ref);
    fn CFGetTypeID(value: Ref) -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFStringGetLength(value: Ref) -> isize;
    fn CFHash(value: Ref) -> usize;
    fn CFEqual(a: Ref, b: Ref) -> u8;
}

// Own only +1 Create/Copy references. AX strings are toll-free bridged NSStrings.
struct Owned(Ref);
impl Drop for Owned {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0) }
    }
}
impl Owned {
    fn attribute(&self, key: &str) -> Option<Self> {
        let key = NSString::from_str(key);
        let mut result = std::ptr::null();
        unsafe {
            if CFGetTypeID(self.0) != AXUIElementGetTypeID() {
                return None;
            }
            if AXUIElementCopyAttributeValue(self.0, (&*key as *const NSString).cast(), &mut result)
                != 0
                || result.is_null()
            {
                return None;
            }
        }
        Some(Self(result))
    }
    fn string(&self, limit: usize) -> Option<String> {
        unsafe {
            if CFGetTypeID(self.0) != CFStringGetTypeID()
                || CFStringGetLength(self.0) as usize > limit.saturating_mul(2)
            {
                return None;
            }
            let text = (&*self.0.cast::<NSString>()).to_string();
            (text.chars().count() <= limit).then_some(text)
        }
    }
}
pub fn trusted() -> bool {
    unsafe { AXIsProcessTrusted() }
}
fn ax(pid: u32) -> Option<Owned> {
    unsafe {
        if !AXIsProcessTrusted() {
            return None;
        }
        let raw = AXUIElementCreateApplication(pid as i32);
        if raw.is_null() {
            return None;
        }
        let app = Owned(raw);
        AXUIElementSetMessagingTimeout(app.0, 0.25);
        Some(app)
    }
}
pub fn tray_source() -> Option<Source> {
    autoreleasepool(|_| {
        let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
        let pid = app.processIdentifier() as u32;
        if pid == 0 || pid == std::process::id() {
            return None;
        }
        Some(Source {
            id: app.bundleIdentifier()?.to_string(),
            pid,
            window: 0,
        })
    })
}
pub fn source() -> Option<Source> {
    let mut s = tray_source()?;
    let window = ax(s.pid)?.attribute("AXFocusedWindow")?;
    s.window = unsafe { CFHash(window.0) };
    Some(s)
}
pub fn tray_active() -> bool {
    tray_source().is_some_and(|s| {
        matches!(
            s.id.as_str(),
            "com.apple.controlcenter" | "com.apple.systemuiserver"
        )
    })
}
fn focused(s: &Source) -> Option<Owned> {
    if source().as_ref() != Some(s) {
        return None;
    }
    let element = ax(s.pid)?.attribute("AXFocusedUIElement")?;
    unsafe {
        let mut pid = 0;
        if CFGetTypeID(element.0) != AXUIElementGetTypeID()
            || AXUIElementGetPid(element.0, &mut pid) != 0
            || pid as u32 != s.pid
        {
            return None;
        }
    }
    let role = element.attribute("AXRole")?.string(128)?;
    let subrole = element.attribute("AXSubrole").and_then(|v| v.string(128));
    if role == "AXSecureTextField" || subrole.as_deref() == Some("AXSecureTextField") {
        return None;
    }
    Some(element)
}
pub fn readable(s: &Source) -> bool {
    autoreleasepool(|_| focused(s).is_some())
}
pub fn selected(s: &Source, limit: usize, _: Option<CursorAnchor>) -> Selection {
    autoreleasepool(|_| {
        let element = focused(s).ok_or(ReadError::Blocked)?;
        let text = element
            .attribute("AXSelectedText")
            .ok_or(ReadError::Unsupported)?
            .string(limit)
            .ok_or(ReadError::Blocked)?;
        let after = focused(s).ok_or(ReadError::Blocked)?;
        if unsafe { CFEqual(element.0, after.0) } == 0 {
            return Err(ReadError::Blocked);
        }
        Ok(text)
    })
}
pub fn left() -> bool {
    unsafe { CGEventSourceButtonState(0, 0) }
}
pub fn other_button() -> bool {
    unsafe { CGEventSourceButtonState(0, 1) || CGEventSourceButtonState(0, 2) }
}
pub fn esc() -> bool {
    if !unsafe { CGEventSourceKeyState(0, 53) } {
        return false;
    }
    source()
        .and_then(|s| focused(&s))
        .is_some_and(|el| el.attribute("AXMarkedTextRange").is_none())
}
pub fn modifier(key: &str) -> bool {
    let bit = match key {
        "Shift" => 17,
        "Ctrl" => 18,
        "Alt" => 19,
        _ => return false,
    };
    unsafe { CGEventSourceFlagsState(0) & (1 << bit) != 0 }
}
pub fn display(id: &str) -> (Application, String) {
    autoreleasepool(|_| {
        let name = NSWorkspace::sharedWorkspace()
            .frontmostApplication()
            .filter(|a| a.bundleIdentifier().is_some_and(|b| b.to_string() == id))
            .and_then(|a| a.localizedName())
            .map(|v| v.to_string())
            .unwrap_or_else(|| id.to_owned());
        (
            Application {
                id: id.into(),
                name,
                icon: None,
            },
            String::new(),
        )
    })
}
fn icon(path: &NSString) -> Option<String> {
    use base64::Engine;
    let img = NSWorkspace::sharedWorkspace().iconForFile(path);
    img.setSize(NSSize::new(32., 32.));
    let bitmap = NSBitmapImageRep::imageRepWithData(&*img.TIFFRepresentation()?)?;
    let png = unsafe {
        bitmap
            .representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())?
    };
    if png.len() > 128 * 1024 {
        return None;
    }
    Some(format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(png.to_vec())
    ))
}
fn installed(path: &Path) -> Option<Application> {
    let full = NSString::from_str(path.to_str()?);
    let bundle = NSBundle::bundleWithPath(&full)?;
    let id = bundle.bundleIdentifier()?.to_string();
    let name = ["CFBundleDisplayName", "CFBundleName"]
        .iter()
        .find_map(|key| {
            bundle
                .objectForInfoDictionaryKey(&NSString::from_str(key))?
                .downcast_ref::<NSString>()
                .map(|s| s.to_string())
        })
        .unwrap_or_else(|| {
            path.file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        });
    Some(Application {
        id,
        name,
        icon: icon(&full),
    })
}
pub fn applications() -> Vec<(Application, String)> {
    autoreleasepool(|_| {
        let mut items = BTreeMap::new();
        let own = NSBundle::mainBundle()
            .bundleIdentifier()
            .map(|id| id.to_string());
        let mut roots = vec![
            Path::new("/Applications").to_owned(),
            Path::new("/System/Applications").to_owned(),
        ];
        if let Some(home) = dirs::home_dir() {
            roots.push(home.join("Applications"))
        }
        for root in roots {
            visit_files(&root, "app", 3, &mut |path| {
                if let Some(a) = autoreleasepool(|_| installed(path)) {
                    items.insert(a.id.clone(), a);
                }
            })
        }
        for app in NSWorkspace::sharedWorkspace().runningApplications().iter() {
            if app.activationPolicy() != NSApplicationActivationPolicy::Regular
                || app.processIdentifier() as u32 == std::process::id()
            {
                continue;
            }
            if let (Some(id), Some(name)) = (app.bundleIdentifier(), app.localizedName()) {
                let id = id.to_string();
                items.entry(id.clone()).or_insert_with(|| Application {
                    id,
                    name: name.to_string(),
                    icon: app
                        .bundleURL()
                        .and_then(|u| u.path())
                        .and_then(|p| icon(&p)),
                });
            }
        }
        items
            .into_values()
            .filter(|a| Some(&a.id) != own.as_ref())
            .map(|a| {
                let vendor =
                    a.id.rsplit_once('.')
                        .map(|(v, _)| v.to_owned())
                        .unwrap_or_default();
                (a, vendor)
            })
            .collect()
    })
}
