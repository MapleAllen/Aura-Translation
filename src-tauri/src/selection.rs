use super::*;
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Clone, Default, Serialize, PartialEq)]
pub struct Application {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Source {
    id: String,
    window: usize,
    pid: u32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum ReadError {
    Empty,
    Unsupported,
    #[cfg(windows)]
    Elevated,
    #[cfg(windows)]
    AccessDenied,
    Blocked,
}

type Selection = Result<String, ReadError>;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Channel {
    Selection,
    Icon,
    Copy,
}

#[derive(Clone)]
struct Active {
    token: u64,
    source: Source,
    revision: u64,
    channel: Channel,
    fingerprint: u64,
    anchor: Option<CursorAnchor>,
}

pub const ICON_WINDOW: &str = "selection-icon";

// An icon is an offer to translate. It never replaces a pinned result until
// the user accepts it, including while the prior request is still streaming.
#[derive(Default)]
struct Tasks {
    result: Option<Active>,
    icon: Option<Active>,
    pinned: bool,
}
impl Tasks {
    fn lookup(&self, token: u64) -> Option<&Active> {
        self.icon
            .iter()
            .chain(&self.result)
            .find(|a| a.token == token)
    }

    fn pinned_result(&self, token: u64) -> bool {
        self.pinned && self.result.as_ref().is_some_and(|a| a.token == token)
    }
}

#[derive(Default)]
pub struct SelectionState {
    pub last: RwLock<Application>,
    pub generation: AtomicU64,
    tasks: RwLock<Tasks>,
    pub(crate) settings_epoch: AtomicU64,
    status: RwLock<SelectionStatus>,
    watcher: std::sync::OnceLock<std::thread::Thread>,
}

const UNAVAILABLE: &str =
    "当前应用未提供可读取的文字选区。PDF、画布等界面可手动复制后粘贴到翻译窗口。";
#[cfg(windows)]
const ELEVATED: &str = "当前窗口以管理员权限运行，Aura 无法直接读取选区。";
fn read_notice(error: ReadError) -> &'static str {
    match error {
        #[cfg(windows)]
        ReadError::Elevated => ELEVATED,
        #[cfg(windows)]
        ReadError::AccessDenied => {
            "Windows 拒绝访问当前窗口。该窗口可能以管理员权限运行或受系统保护，请手动输入文字。"
        }
        ReadError::Unsupported => UNAVAILABLE,
        _ => "无法安全读取选区。请重新选择较短的文字，或在独立翻译窗口中粘贴。",
    }
}
const ACCESSIBILITY: &str = "请在系统设置中允许 Aura 使用辅助功能。";

#[derive(Default, Clone, Copy, Serialize)]
struct SelectionStatus {
    revision: u64,
    message: Option<&'static str>,
}

impl SelectionStatus {
    fn update(&mut self, message: Option<&'static str>) -> Option<Self> {
        if self.message == message {
            return None;
        }
        self.revision += 1;
        self.message = message;
        Some(*self)
    }
}

fn send_status(app: &AppHandle, status: SelectionStatus) {
    let _ = app.emit_to(
        tauri::EventTarget::webview_window(SETTINGS_WINDOW_LABEL),
        "selection-status",
        status,
    );
}

pub fn replay_status(app: &AppHandle) {
    let status = *app.state::<SelectionState>().status.read().unwrap();
    send_status(app, status);
}

fn update_status(app: &AppHandle, message: Option<&'static str>) {
    let state = app.state::<SelectionState>();
    let change = state.status.write().unwrap().update(message);
    let Some(status) = change else { return };
    send_status(app, status);
    let Some(reason) = message else {
        let _ = app.emit("selection-readable", ());
        return;
    };
    let config = current_config(app);
    if !config.notifications_enabled {
        return;
    }
    let notice = if interaction::is_ready(&config) {
        format!("{reason}可打开翻译窗口手动输入。")
    } else {
        format!("{reason}请先配置翻译服务。")
    };
    emit_daemon_error(app, "selection-unavailable", &notice, true);
    notify_shell_background(
        app,
        "划词翻译",
        notice,
        &[TRANSLATION_WINDOW_LABEL, SETTINGS_WINDOW_LABEL],
    );
}

#[cfg(any(windows, target_os = "macos"))]
fn visit_files(root: &Path, extension: &str, depth: usize, visit: &mut impl FnMut(&Path)) {
    let Ok(items) = root.read_dir() else { return };
    for item in items.flatten() {
        let path = item.path();
        if path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case(extension))
        {
            visit(&path);
        } else if depth > 0 && item.file_type().is_ok_and(|t| t.is_dir()) {
            visit_files(&path, extension, depth - 1, visit);
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use windows::{
        core::{Interface, BOOL, HSTRING, PWSTR},
        Win32::{
            Foundation::{CloseHandle, HANDLE, HWND, LPARAM, POINT, WPARAM},
            Graphics::Gdi::*,
            Storage::FileSystem::*,
            System::{Com::*, DataExchange::GetClipboardOwner, Threading::*},
            UI::{
                Accessibility::*,
                Controls::{
                    EM_GETLINE, EM_GETPASSWORDCHAR, EM_GETSEL, EM_LINEFROMCHAR, EM_LINEINDEX,
                },
                Input::{Ime::*, KeyboardAndMouse::*},
                Shell::*,
                WindowsAndMessaging::*,
            },
        },
    };
    fn packaged_core(frame: HWND, host: u32) -> Option<u32> {
        use windows::Win32::Storage::Packaging::Appx::GetPackageFamilyName;
        unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> BOOL {
            let pids = &mut *(data.0 as *mut Vec<u32>);
            let mut class = [0u16; 64];
            let n = GetClassNameW(hwnd, &mut class) as usize;
            if IsWindowVisible(hwnd).as_bool()
                && class[..n]
                    .iter()
                    .copied()
                    .eq("Windows.UI.Core.CoreWindow".encode_utf16())
            {
                let mut pid = 0;
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                if !pids.contains(&pid) {
                    pids.push(pid);
                }
            }
            BOOL(1)
        }
        let mut owners = Vec::<u32>::new();
        unsafe {
            let _ = EnumChildWindows(
                Some(frame),
                Some(visit),
                LPARAM(&mut owners as *mut _ as isize),
            );
            let [pid] = owners.as_slice() else {
                return None;
            };
            if *pid == 0 || *pid == host || *pid == std::process::id() {
                return None;
            }
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, *pid).ok()?;
            let mut package = [0u16; 256];
            let mut len = package.len() as u32;
            let result = GetPackageFamilyName(handle, &mut len, Some(PWSTR(package.as_mut_ptr())));
            let _ = CloseHandle(handle);
            (result.is_ok() && len > 1).then_some(*pid)
        }
    }

    fn elevated(process: HANDLE) -> Result<bool, ReadError> {
        use windows::Win32::Security::{
            GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
        };
        unsafe {
            let mut token = HANDLE::default();
            OpenProcessToken(process, TOKEN_QUERY, &mut token)?;
            let mut info = TOKEN_ELEVATION::default();
            let mut len = 0;
            let result = GetTokenInformation(
                token,
                TokenElevation,
                Some(std::ptr::from_mut(&mut info).cast()),
                std::mem::size_of_val(&info) as u32,
                &mut len,
            );
            let _ = CloseHandle(token);
            result?;
            Ok(info.TokenIsElevated != 0)
        }
    }

    fn elevation_boundary(pid: u32) -> Result<(), ReadError> {
        static OWN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        unsafe {
            let own = match OWN.get() {
                Some(&value) => value,
                None => {
                    let value = elevated(GetCurrentProcess())?;
                    let _ = OWN.set(value);
                    value
                }
            };
            if own {
                return Ok(());
            }
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)?;
            let high = elevated(process);
            let _ = CloseHandle(process);
            if high? {
                return Err(ReadError::Elevated);
            }
            Ok(())
        }
    }

    fn identify(w: HWND) -> Option<Source> {
        identify_checked(w).ok()
    }
    pub fn explicit_source() -> Result<Source, ReadError> {
        identify_checked(unsafe { GetForegroundWindow() })
    }
    fn identify_checked(w: HWND) -> Result<Source, ReadError> {
        unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(w, Some(&mut pid));
            if pid == 0 || pid == std::process::id() {
                return Err(ReadError::Blocked);
            }
            let mut id = query_process_path(pid)?;
            // Keep the root HWND for all focus checks. Rules and UIA use the
            // unambiguous packaged child, never the shared frame process.
            if id.ends_with("\\applicationframehost.exe") {
                let mut system = [0u16; 512];
                let len = windows::Win32::System::SystemInformation::GetSystemDirectoryW(Some(
                    &mut system,
                )) as usize;
                let expected = format!(
                    "{}\\applicationframehost.exe",
                    String::from_utf16(system.get(..len).ok_or(ReadError::Blocked)?)
                        .map_err(|_| ReadError::Blocked)?
                        .to_lowercase()
                );
                if id != expected {
                    return Err(ReadError::Blocked);
                }
                pid = packaged_core(w, pid).ok_or(ReadError::Blocked)?;
                id = query_process_path(pid)?;
            }
            Ok(Source {
                id,
                pid,
                window: w.0 as usize,
            })
        }
    }
    fn process_path(pid: u32) -> Option<String> {
        query_process_path(pid).ok()
    }
    fn query_process_path(pid: u32) -> Result<String, ReadError> {
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)?;
            let mut buf = [0u16; 2048];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(
                h,
                PROCESS_NAME_WIN32,
                PWSTR(buf.as_mut_ptr()),
                &mut len,
            );
            let _ = CloseHandle(h);
            ok?;
            let id = String::from_utf16(&buf[..len as usize])
                .map_err(|_| ReadError::Blocked)?
                .to_lowercase();
            Ok(id)
        }
    }
    pub fn source() -> Option<Source> {
        unsafe { identify(GetForegroundWindow()) }
    }
    pub fn press_source(point: Option<CursorAnchor>) -> Option<Source> {
        let point = point?;
        unsafe {
            let target = WindowFromPoint(POINT {
                x: point.x as i32,
                y: point.y as i32,
            });
            identify(GetAncestor(target, GA_ROOT))
        }
    }
    pub fn tray_source() -> Option<Source> {
        unsafe {
            let w = GetForegroundWindow();
            let mut name = [0u16; 128];
            let n = GetClassNameW(w, &mut name);
            match String::from_utf16_lossy(&name[..n as usize]).as_str() {
                "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "NotifyIconOverflowWindow"
                | "Progman"
                | "WorkerW"
                | "#32768" => None,
                _ => identify(w),
            }
        }
    }
    pub fn tray_active() -> bool {
        unsafe {
            let window = GetForegroundWindow();
            let mut name = [0u16; 128];
            let n = GetClassNameW(window, &mut name);
            match String::from_utf16_lossy(&name[..n as usize]).as_str() {
                "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "NotifyIconOverflowWindow"
                | "TopLevelWindowForOverflowXamlIsland"
                | "#32768" => true,
                "tray_icon_app" => {
                    let mut pid = 0;
                    GetWindowThreadProcessId(window, Some(&mut pid));
                    pid == std::process::id()
                }
                _ => false,
            }
        }
    }
    pub fn owns_copy(s: &Source) -> bool {
        unsafe {
            GetClipboardOwner()
                .ok()
                .and_then(identify)
                .is_some_and(|owner| owner.id == s.id)
        }
    }

    // Read the localized version resource without loading or executing the application.
    fn metadata(path: &str) -> Option<(String, String)> {
        unsafe {
            let file = HSTRING::from(path);
            let len = GetFileVersionInfoSizeW(&file, None);
            if len == 0 || len > 4 * 1024 * 1024 {
                return None;
            }
            let mut data = vec![0u8; len as usize];
            GetFileVersionInfoW(&file, None, len, data.as_mut_ptr().cast()).ok()?;
            let query = |key: &str| {
                let mut value = std::ptr::null_mut();
                let mut size = 0;
                if !VerQueryValueW(
                    data.as_ptr().cast(),
                    &HSTRING::from(key),
                    &mut value,
                    &mut size,
                )
                .as_bool()
                    || value.is_null()
                {
                    return None;
                }
                Some((value.cast::<u16>(), size))
            };
            let (p, n) = query("\\VarFileInfo\\Translation")?;
            if n < 4 {
                return None;
            }
            let lang = format!(
                "{:04x}{:04x}",
                p.read_unaligned(),
                p.add(1).read_unaligned()
            );
            let string = |key: &str| {
                let (ptr, n) = query(&format!("\\StringFileInfo\\{lang}\\{key}"))?;
                let value = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, n as usize))
                    .trim_end_matches('\0')
                    .trim()
                    .to_owned();
                (!value.is_empty()).then_some(value)
            };
            Some((
                string("FileDescription").or_else(|| string("ProductName"))?,
                string("CompanyName").unwrap_or_default(),
            ))
        }
    }
    pub fn display(id: &str) -> (Application, String) {
        describe(id, None)
    }
    fn describe(id: &str, shortcut: Option<&str>) -> (Application, String) {
        let (name, publisher) = metadata(id).unwrap_or_else(|| {
            (
                Path::new(id)
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                String::new(),
            )
        });
        (
            Application {
                id: id.into(),
                name: desktop::windows_apps::label(id, name, shortcut),
                icon: None,
            },
            publisher,
        )
    }
    fn icon(id: &str) -> Option<String> {
        use base64::Engine;
        let mut pixels = [0u8; 32 * 32 * 4];
        unsafe {
            let mut info = SHFILEINFOW::default();
            if SHGetFileInfoW(
                &HSTRING::from(id),
                FILE_FLAGS_AND_ATTRIBUTES(0),
                Some(&mut info),
                std::mem::size_of_val(&info) as u32,
                SHGFI_ICON | SHGFI_LARGEICON,
            ) == 0
            {
                return None;
            }
            let dc = CreateCompatibleDC(None);
            let mut bitmap = BITMAPINFO::default();
            bitmap.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bitmap.bmiHeader.biWidth = 32;
            bitmap.bmiHeader.biHeight = -32;
            bitmap.bmiHeader.biPlanes = 1;
            bitmap.bmiHeader.biBitCount = 32;
            let mut bits = std::ptr::null_mut();
            if let Ok(bmp) = CreateDIBSection(Some(dc), &bitmap, DIB_RGB_COLORS, &mut bits, None, 0)
            {
                let previous = SelectObject(dc, bmp.into());
                if DrawIconEx(dc, 0, 0, info.hIcon, 32, 32, 0, None, DI_NORMAL).is_ok() {
                    std::ptr::copy_nonoverlapping(
                        bits.cast::<u8>(),
                        pixels.as_mut_ptr(),
                        pixels.len(),
                    );
                }
                let _ = SelectObject(dc, previous);
                let _ = DeleteObject(bmp.into());
            }
            let _ = DeleteDC(dc);
            let _ = DestroyIcon(info.hIcon);
        }
        let (bgra, _) = pixels.as_chunks_mut::<4>();
        if bgra.iter().all(|p| p[3] == 0) {
            return None;
        }
        for p in bgra {
            p.swap(0, 2);
        }
        let mut png = Vec::new();
        let mut encoder = png::Encoder::new(&mut png, 32, 32);
        encoder.set_color(png::ColorType::Rgba);
        encoder
            .write_header()
            .ok()?
            .write_image_data(&pixels)
            .ok()?;
        Some(format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(png)
        ))
    }
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { CoUninitialize() }
        }
    }
    fn apartment(mode: COINIT) -> Option<Apartment> {
        unsafe {
            CoInitializeEx(None, mode).ok().ok()?;
        }
        Some(Apartment)
    }
    fn shortcut(path: &Path) -> Option<String> {
        unsafe {
            let link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
            let file: IPersistFile = link.cast().ok()?;
            file.Load(&HSTRING::from(path), STGM_READ).ok()?;
            let mut target = [0u16; 2048];
            link.GetPath(&mut target, std::ptr::null_mut(), 0).ok()?;
            let id = String::from_utf16(&target[..target.iter().position(|c| *c == 0)?])
                .ok()?
                .to_lowercase();
            (id.ends_with(".exe")
                && id.as_bytes().get(1) == Some(&b':')
                && Path::new(&id).is_file())
            .then_some(id)
        }
    }
    pub fn applications() -> Vec<(Application, String)> {
        use std::collections::BTreeSet;
        unsafe extern "system" fn visit(hwnd: HWND, ptr: LPARAM) -> BOOL {
            if IsWindowVisible(hwnd).as_bool() && GetWindowTextLengthW(hwnd) > 0 {
                if let Some(s) = identify(hwnd) {
                    (*(ptr.0 as *mut BTreeSet<String>)).insert(s.id);
                }
            }
            BOOL(1)
        }
        let mut ids = BTreeSet::<String>::new();
        unsafe {
            let _ = EnumWindows(Some(visit), LPARAM(&mut ids as *mut _ as isize));
        }
        let mut titles = BTreeMap::<String, String>::new();
        let com = apartment(COINIT_APARTMENTTHREADED);
        if com.is_some() {
            for root in ["ProgramData", "APPDATA"]
                .into_iter()
                .filter_map(std::env::var_os)
            {
                visit_files(
                    &Path::new(&root).join("Microsoft/Windows/Start Menu/Programs"),
                    "lnk",
                    5,
                    &mut |path| {
                        if let Some(id) = shortcut(path) {
                            if let Some(title) = path.file_stem().and_then(|s| s.to_str()) {
                                // A shared host can have many shortcuts with different arguments.
                                titles
                                    .entry(id.clone())
                                    .and_modify(|old| {
                                        if old != title {
                                            old.clear()
                                        }
                                    })
                                    .or_insert_with(|| title.to_owned());
                            }
                            ids.insert(id);
                        }
                    },
                );
            }
        }
        if let Ok(path) = std::env::current_exe() {
            ids.remove(&path.to_string_lossy().to_lowercase());
        }
        ids.into_iter()
            .filter(|id| {
                !desktop::windows_apps::maintenance(id)
                    && !id.ends_with("\\applicationframehost.exe")
            })
            .map(|id| {
                let (mut a, p) = describe(&id, titles.get(&id).map(String::as_str));
                a.icon = icon(&id);
                (a, p)
            })
            .collect()
    }

    fn pressed(key: VIRTUAL_KEY) -> bool {
        unsafe { GetAsyncKeyState(key.0 as i32) < 0 }
    }
    pub fn left() -> bool {
        pressed(if unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0 {
            VK_RBUTTON
        } else {
            VK_LBUTTON
        })
    }
    pub fn other_button() -> bool {
        pressed(if unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0 {
            VK_LBUTTON
        } else {
            VK_RBUTTON
        }) || pressed(VK_MBUTTON)
    }
    pub fn esc() -> bool {
        if !pressed(VK_ESCAPE) {
            return false;
        }
        unsafe {
            let mut info = GUITHREADINFO {
                cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
                ..Default::default()
            };
            if GetGUIThreadInfo(0, &mut info).is_err() {
                return false;
            }
            let context = ImmGetContext(info.hwndFocus);
            if context.0.is_null() {
                return true;
            }
            let composing = ImmGetCompositionStringW(context, GCS_COMPSTR, None, 0) > 0;
            let _ = ImmReleaseContext(info.hwndFocus, context);
            !composing
        }
    }
    pub fn modifier(key: &str) -> bool {
        pressed(match key {
            "Ctrl" => VK_CONTROL,
            "Shift" => VK_SHIFT,
            "Alt" => VK_MENU,
            _ => return false,
        })
    }
    // UIA and edit-control messages run off the input watcher and the GUI thread.
    // Never activate an element to query it. A slow provider must not hold up the next gesture.
    fn automation() -> windows::core::Result<IUIAutomation2> {
        unsafe {
            let client: IUIAutomation2 =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            client.SetAutoSetFocus(false)?;
            client.SetConnectionTimeout(500)?;
            client.SetTransactionTimeout(350)?;
            Ok(client)
        }
    }

    impl From<windows::core::Error> for ReadError {
        fn from(error: windows::core::Error) -> Self {
            // Access denial is evidence of a boundary, not proof of elevation.
            if error.code() == windows::Win32::Foundation::E_ACCESSDENIED {
                return Self::AccessDenied;
            }
            // An unknown owner, focus or password flag is never permission to read.
            Self::Blocked
        }
    }

    // S_OK with a null interface is reported as Error::empty by windows-rs.
    // Access denied and stale elements must never fall through to another reader.
    fn pattern_error(error: windows::core::Error) -> ReadError {
        use windows::Win32::Foundation::{E_NOINTERFACE, E_NOTIMPL};
        let code = error.code();
        if code == windows::core::Error::empty().code()
            || matches!(code, E_NOINTERFACE | E_NOTIMPL)
            || code.0 as u32 == UIA_E_NOTSUPPORTED
        {
            ReadError::Unsupported
        } else {
            ReadError::Blocked
        }
    }

    // The path from inline text through the document to the focused Edge
    // frame already takes 15 nodes on a plain page. Bound both walks, while
    // still checking ownership, password state and edit boundaries at each hop.
    const MAX_SELECTION_NODES: usize = 32;

    fn text_pattern(
        el: &IUIAutomationElement,
    ) -> Result<Option<IUIAutomationTextPattern>, ReadError> {
        unsafe {
            match el
                .GetCurrentPatternAs(UIA_TextPatternId)
                .map_err(pattern_error)
            {
                Ok(pattern) => return Ok(Some(pattern)),
                Err(ReadError::Unsupported) => (),
                Err(e) => return Err(e),
            }
            match el
                .GetCurrentPatternAs::<IUIAutomationTextPattern2>(UIA_TextPattern2Id)
                .map_err(pattern_error)
            {
                Ok(pattern) => Ok(Some(pattern.into())),
                Err(ReadError::Unsupported) => Ok(None),
                Err(e) => Err(e),
            }
        }
    }

    fn in_window(s: &Source, hwnd: HWND) -> bool {
        !hwnd.0.is_null() && unsafe { GetAncestor(hwnd, GA_ROOT).0 as usize == s.window }
    }

    fn native_focus(s: &Source) -> Result<HWND, ReadError> {
        unsafe {
            let mut info = GUITHREADINFO {
                cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
                ..Default::default()
            };
            GetGUIThreadInfo(0, &mut info)?;
            if !in_window(s, info.hwndFocus) || source().as_ref() != Some(s) {
                return Err(ReadError::Blocked);
            }
            Ok(info.hwndFocus)
        }
    }

    // Only system messages below WM_USER are marshalled between processes by Windows.
    // Do not send EM_GETSELTEXT or pass a pointer to a private editor message.
    unsafe fn message(hwnd: HWND, msg: u32, w: usize, l: isize) -> Result<usize, ReadError> {
        let mut result = 0;
        if SendMessageTimeoutW(
            hwnd,
            msg,
            WPARAM(w),
            LPARAM(l),
            SMTO_BLOCK | SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT,
            100,
            Some(&mut result),
        )
        .0 == 0
        {
            return Err(ReadError::Blocked);
        }
        Ok(result)
    }

    fn plain_edit(hwnd: HWND) -> Result<bool, ReadError> {
        unsafe {
            let mut class = [0u16; 128];
            // WinForms subclasses Edit. RealGetWindowClass recovers the underlying
            // system class, while RichEdit may retain the managed class prefix.
            let n = RealGetWindowClassW(hwnd, &mut class);
            if n == 0 {
                return Err(ReadError::Blocked);
            }
            let name = String::from_utf16_lossy(&class[..n as usize]).to_ascii_lowercase();
            let class = name
                .strip_prefix("windowsforms10.")
                .and_then(|v| v.split_once(".app."))
                .map_or(name.as_str(), |(base, _)| base);
            if !matches!(
                class,
                "edit" | "richedit20w" | "richedit50w" | "richeditd2dpt"
            ) {
                return Ok(false);
            }
            let style = GetWindowLongW(hwnd, GWL_STYLE);
            if style == 0
                || style & ES_PASSWORD != 0
                || message(hwnd, EM_GETPASSWORDCHAR, 0, 0)? != 0
            {
                return Err(ReadError::Blocked);
            }
            Ok(IsWindowUnicode(hwnd).as_bool())
        }
    }

    fn edit_span(hwnd: HWND) -> Result<(usize, usize), ReadError> {
        let (mut start, mut end) = (0u32, 0u32);
        unsafe {
            message(
                hwnd,
                EM_GETSEL,
                (&mut start as *mut u32) as usize,
                (&mut end as *mut u32) as isize,
            )?;
        }
        if start >= end {
            return Err(ReadError::Empty);
        }
        Ok((start as usize, end as usize))
    }

    fn decode(raw: &[u16], limit: usize) -> Selection {
        if raw.is_empty() {
            return Err(ReadError::Empty);
        }
        let text = String::from_utf16(raw).map_err(|_| ReadError::Blocked)?;
        if text.contains('\0') || text.chars().count() > limit {
            return Err(ReadError::Blocked);
        }
        Ok(text)
    }

    // Edit and RichEdit can omit TextPattern. Fetch only intersecting display
    // lines, capped at the selection's end. Do not fetch the full document.
    fn edit_selection(hwnd: HWND, limit: usize) -> Selection {
        if !plain_edit(hwnd)? {
            return Err(ReadError::Unsupported);
        }
        let (start, end) = edit_span(hwnd)?;
        let max = limit.min(32000) * 2;
        if end - start > max {
            return Err(ReadError::Blocked);
        }
        unsafe {
            let first = message(hwnd, EM_LINEFROMCHAR, start, 0)?;
            let last = message(hwnd, EM_LINEFROMCHAR, end - 1, 0)?;
            let base = message(hwnd, EM_LINEINDEX, first, 0)?;
            if last < first || last - first >= 64 || base > start || end - base > max.max(4096) {
                return Err(ReadError::Unsupported);
            }
            let mut buf = vec![0u16; end - base + 1];
            let mut at = base;
            let deadline = Instant::now() + Duration::from_millis(200);
            for line in first..=last {
                let next = if line == last {
                    end
                } else {
                    message(hwnd, EM_LINEINDEX, line + 1, 0)?
                };
                if next <= at || next > end || Instant::now() >= deadline || !plain_edit(hwnd)? {
                    return Err(ReadError::Blocked);
                }
                let len = next - at;
                let dest = &mut buf[at - base..];
                dest[0] = len as u16;
                let n = message(hwnd, EM_GETLINE, line, dest.as_mut_ptr() as isize)?;
                // Soft wrapping consumes no separator. Only restore a confirmed
                // two-unit CRLF gap. Reject truncated or ambiguous line endings.
                if line != last && n.checked_add(2) == Some(len) {
                    dest[n..len].copy_from_slice(&[13, 10]);
                } else if n != len {
                    return Err(ReadError::Unsupported);
                }
                at = next;
            }
            if edit_span(hwnd)? != (start, end) || !plain_edit(hwnd)? {
                return Err(ReadError::Blocked);
            }
            decode(&buf[start - base..end - base], limit)
        }
    }

    // A WebView2 child may run in a different executable from its host. Trust the
    // process of the actual focused child HWND only inside this foreground root.
    struct Focus<'a> {
        source: &'a Source,
        hwnd: HWND,
        pid: u32,
        edit: bool,
        element: IUIAutomationElement,
    }

    impl<'a> Focus<'a> {
        fn capture(client: &IUIAutomation, s: &'a Source) -> Result<Self, ReadError> {
            elevation_boundary(s.pid)?;
            let hwnd = native_focus(s)?;
            let edit = plain_edit(hwnd)?;
            let mut pid = 0;
            unsafe {
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                if pid == 0
                    || pid == std::process::id()
                    || (pid != s.pid
                        && !process_path(pid)
                            .is_some_and(|id| id == s.id || id.ends_with("\\msedgewebview2.exe")))
                {
                    return Err(ReadError::Blocked);
                }
                if pid != s.pid {
                    elevation_boundary(pid)?;
                }
                let element = match client.GetFocusedElement() {
                    Ok(el) => el,
                    Err(e) if edit && e.code() == windows::core::Error::empty().code() => {
                        client.ElementFromHandle(hwnd)?
                    }
                    Err(e) => return Err(e.into()),
                };
                let mut focus = Self {
                    source: s,
                    hwnd,
                    pid,
                    edit,
                    element,
                };
                focus.check(&focus.element)?;
                if edit && focus.element.CurrentNativeWindowHandle()? != hwnd {
                    focus.element = client.ElementFromHandle(hwnd)?;
                    focus.check(&focus.element)?;
                }
                if native_focus(s)? != hwnd {
                    return Err(ReadError::Blocked);
                }
                Ok(focus)
            }
        }

        fn check(&self, el: &IUIAutomationElement) -> Result<(), ReadError> {
            unsafe {
                let pid = el.CurrentProcessId()? as u32;
                let native = el.CurrentNativeWindowHandle()?;
                if (pid != self.source.pid
                    && pid != self.pid
                    && process_path(pid).as_deref() != Some(&self.source.id))
                    || (!native.0.is_null() && !in_window(self.source, native))
                    || el.CurrentIsPassword()?.as_bool()
                {
                    return Err(ReadError::Blocked);
                }
                Ok(())
            }
        }

        fn pattern(
            &self,
            client: &IUIAutomation,
            anchor: Option<CursorAnchor>,
        ) -> Result<IUIAutomationTextPattern, ReadError> {
            unsafe {
                let walker = client.RawViewWalker()?;
                let mut el = self.element.clone();
                // Static text, links and formatting runs often delegate selection to
                // their enclosing document. Never cross an edit or window boundary.
                for _ in 0..MAX_SELECTION_NODES {
                    self.check(&el)?;
                    if let Some(pattern) = text_pattern(&el)? {
                        return Ok(pattern);
                    }
                    let kind = el.CurrentControlType()?;
                    if self.edit || kind == UIA_EditControlTypeId {
                        return Err(ReadError::Unsupported);
                    }
                    if kind == UIA_WindowControlTypeId
                        || el.CurrentNativeWindowHandle()?.0 as usize == self.source.window
                    {
                        break;
                    }
                    el = walker.GetParentElement(&el).map_err(pattern_error)?;
                }

                // Some browser hosts leave focus on a pane. Use only a provider on
                // the path from the release point back to that exact focused pane.
                let point = anchor.ok_or(ReadError::Unsupported)?;
                let point = POINT {
                    x: point.x as i32,
                    y: point.y as i32,
                };
                if !in_window(self.source, WindowFromPoint(point)) {
                    return Err(ReadError::Unsupported);
                }
                let mut hit = client.ElementFromPoint(point)?;
                let mut candidate = None;
                for _ in 0..MAX_SELECTION_NODES {
                    self.check(&hit)?;
                    if client.CompareElements(&hit, &self.element)?.as_bool() {
                        return candidate.ok_or(ReadError::Unsupported);
                    }
                    if hit.CurrentControlType()? == UIA_EditControlTypeId {
                        return Err(ReadError::Blocked);
                    }
                    if candidate.is_none() {
                        candidate = text_pattern(&hit)?;
                    }
                    if hit.CurrentNativeWindowHandle()?.0 as usize == self.source.window {
                        break;
                    }
                    hit = walker.GetParentElement(&hit).map_err(pattern_error)?;
                }
                Err(ReadError::Unsupported)
            }
        }

        fn read(
            &self,
            client: &IUIAutomation,
            limit: usize,
            anchor: Option<CursorAnchor>,
        ) -> Selection {
            let pattern = self.pattern(client, anchor);
            let text = match pattern {
                Ok(pattern) => self.range_text(&pattern, limit),
                Err(e) => Err(e),
            };
            if self.edit
                && matches!(text, Err(ReadError::Unsupported | ReadError::Empty))
                && unsafe { self.element.CurrentNativeWindowHandle()? } == self.hwnd
            {
                return edit_selection(self.hwnd, limit);
            }
            text
        }

        fn range_text(&self, pattern: &IUIAutomationTextPattern, limit: usize) -> Selection {
            unsafe {
                let ranges = pattern.GetSelection().map_err(pattern_error)?;
                match ranges.Length()? {
                    0 => return Err(ReadError::Empty),
                    1 => (),
                    _ => return Err(ReadError::Blocked),
                }
                let range = ranges.GetElement(0)?;
                match range
                    .CompareEndpoints(
                        TextPatternRangeEndpoint_Start,
                        &range,
                        TextPatternRangeEndpoint_End,
                    )
                    .map_err(pattern_error)
                {
                    Ok(0) => return Err(ReadError::Empty),
                    Ok(_) | Err(ReadError::Unsupported) => (),
                    Err(e) => return Err(e),
                }
                self.check(&range.GetEnclosingElement()?)?;
                let max = limit.min(32000) * 2 + 2;
                let raw = range.GetText(max as i32).map_err(pattern_error)?;
                if raw.len() >= max {
                    return Err(ReadError::Blocked);
                }
                decode(&raw, limit)
            }
        }
    }

    pub fn readable(s: &Source) -> bool {
        let Some(_com) = apartment(COINIT_MULTITHREADED) else {
            return false;
        };
        automation().is_ok_and(|client| Focus::capture(&client, s).is_ok())
    }

    pub fn selected(s: &Source, limit: usize, anchor: Option<CursorAnchor>) -> Selection {
        let _com = apartment(COINIT_MULTITHREADED).ok_or(ReadError::Blocked)?;
        let client = automation()?;
        let focus = Focus::capture(&client, s)?;
        let text = focus.read(&client, limit, anchor)?;
        let after = Focus::capture(&client, s)?;
        if after.hwnd != focus.hwnd
            || !unsafe { client.CompareElements(&focus.element, &after.element)? }.as_bool()
        {
            return Err(ReadError::Blocked);
        }
        Ok(text)
    }
    #[cfg(test)]
    mod tests {
        use super::*;
        use std::io::{BufRead, BufReader, Write};
        use std::process::{Command, Stdio};
        use windows::{
            core::w,
            Win32::{
                System::LibraryLoader::{LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32},
                UI::Controls::{EM_SETPASSWORDCHAR, EM_SETSEL},
            },
        };

        #[test]
        fn hotkey_input_rejects_oversized_native_selection_before_clipboard_access() {
            let text = vec![65u16; 32001];
            assert_eq!(
                hotkey_input(Some(decode(&text, 32000)), || panic!("clipboard")),
                Err(ReadError::Blocked)
            );
        }

        #[test]
        #[ignore = "requires AURA_TEST_FRAME_HWND and AURA_TEST_PACKAGED_PID of a packaged test app"]
        fn packaged_window_uses_the_true_application_pid_and_retains_the_root_hwnd() {
            use windows::Win32::Storage::Packaging::Appx::GetPackageFamilyName;
            let root = std::env::var("AURA_TEST_FRAME_HWND")
                .unwrap()
                .parse::<usize>()
                .unwrap();
            let pid = std::env::var("AURA_TEST_PACKAGED_PID")
                .unwrap()
                .parse::<u32>()
                .unwrap();
            let frame = HWND(root as *mut _);
            let mut host = 0;
            unsafe {
                GetWindowThreadProcessId(frame, Some(&mut host));
                let app = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).unwrap();
                let mut package = [0u16; 256];
                let mut len = package.len() as u32;
                let result = GetPackageFamilyName(app, &mut len, Some(PWSTR(package.as_mut_ptr())));
                CloseHandle(app).unwrap();
                assert!(result.is_ok() && len > 1);
            }
            let identified = identify_checked(frame).unwrap();
            assert_eq!(identified.window, root);
            assert_eq!(identified.pid, pid);
            assert_eq!(identified.id, query_process_path(pid).unwrap());
            if host != pid {
                assert!(query_process_path(host)
                    .unwrap()
                    .ends_with("\\applicationframehost.exe"));
                assert_eq!(packaged_core(frame, host), Some(pid));
            }
            eprintln!(
                "Packaged identity verified. Shared ApplicationFrameHost: {}",
                host != pid
            );
        }

        #[test]
        #[ignore = "requires AURA_TEST_ELEVATED_PID for a known elevated test window"]
        fn elevated_window_reports_a_specific_permission_boundary() {
            let target = std::env::var("AURA_TEST_ELEVATED_PID")
                .unwrap()
                .parse::<u32>()
                .unwrap();
            assert!(!unsafe { elevated(GetCurrentProcess()) }.unwrap());
            let result = elevation_boundary(target);
            eprintln!("elevated test window permission result: {result:?}");
            assert!(matches!(
                result,
                Err(ReadError::Elevated | ReadError::AccessDenied)
            ));
        }

        #[test]
        fn token_query_on_a_handle_without_query_rights_is_access_denied() {
            unsafe {
                let process = OpenProcess(PROCESS_SYNCHRONIZE, false, std::process::id()).unwrap();
                let result = elevated(process);
                CloseHandle(process).unwrap();
                assert_eq!(result, Err(ReadError::AccessDenied));
                assert!(elevated(GetCurrentProcess()).is_ok());
            }
        }

        #[test]
        fn access_denied_explains_the_boundary_without_claiming_elevation_or_copying() {
            use windows::Win32::Foundation::{E_ACCESSDENIED, E_INVALIDARG};
            let denied = ReadError::from(windows::core::Error::from(E_ACCESSDENIED));
            let result = hotkey_input(Some(Err(denied)), || panic!("clipboard was read"));
            let message = result.map_err(read_notice).unwrap_err();
            assert!(
                message.contains("拒绝访问"),
                "unexpected access-denied notice: {message}"
            );
            assert_ne!(message, ELEVATED);
            assert_eq!(
                ReadError::from(windows::core::Error::from(E_INVALIDARG)),
                ReadError::Blocked
            );
        }

        #[test]
        fn denied_and_stale_providers_do_not_enable_fallback() {
            use windows::Win32::Foundation::{E_ACCESSDENIED, E_NOINTERFACE};
            for code in [
                E_ACCESSDENIED,
                windows::core::HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32),
            ] {
                assert_eq!(pattern_error(code.into()), ReadError::Blocked);
            }
            assert_eq!(pattern_error(E_NOINTERFACE.into()), ReadError::Unsupported);
        }

        // The test binary acts as a second process. Keep every control hidden and
        // address it by handle. Never query, focus or send input to the user's apps.
        fn serve_controls() {
            unsafe {
                let _rich =
                    LoadLibraryExW(w!("msftedit.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).unwrap();
                let parent = CreateWindowExW(
                    WS_EX_NOACTIVATE,
                    w!("Static"),
                    None,
                    WS_POPUP,
                    0,
                    0,
                    500,
                    300,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap();
                let mut handles = Vec::new();
                for (class, flags) in [
                    (w!("Edit"), 0),
                    (w!("RichEdit50W"), ES_MULTILINE),
                    (w!("Edit"), ES_PASSWORD),
                    (w!("Edit"), 0),
                    (w!("Edit"), ES_MULTILINE),
                ] {
                    let hwnd = CreateWindowExW(
                        WS_EX_NOACTIVATE,
                        class,
                        if handles.len() == 4 {
                            w!("pre字\r\n🙂end")
                        } else {
                            w!("pre字🙂end")
                        },
                        WS_CHILD | WINDOW_STYLE(flags as u32),
                        0,
                        0,
                        400,
                        100,
                        Some(parent),
                        None,
                        None,
                        None,
                    )
                    .unwrap();
                    if handles.len() == 3 {
                        SendMessageW(hwnd, EM_SETPASSWORDCHAR, Some(WPARAM(42)), None);
                    }
                    let end = if handles.len() == 4 { 8 } else { 6 };
                    SendMessageW(hwnd, EM_SETSEL, Some(WPARAM(3)), Some(LPARAM(end)));
                    handles.push(hwnd.0 as usize);
                }
                println!("controls={}", serde_json::to_string(&handles).unwrap());
                std::io::stdout().flush().unwrap();
                let mut msg = MSG::default();
                let timer = SetTimer(None, 0, 15000, None);
                assert_ne!(timer, 0);
                while GetMessageW(&mut msg, None, 0, 0).0 > 0
                    && !(msg.message == WM_TIMER && msg.wParam.0 == timer)
                    && msg.message != WM_APP
                {
                    DispatchMessageW(&msg);
                }
                DestroyWindow(parent).unwrap();
            }
        }

        // Optional because the Windows build agents need not have Chrome. This
        // exercises a real renderer, without foreground interaction or a pre-enabled
        // accessibility tree. The page makes its own selection with the DOM API.
        #[test]
        #[ignore = "requires locally installed Chrome"]
        fn headless_chromium_document_selection_from_static_run() {
            use std::os::windows::process::CommandExt;
            unsafe extern "system" fn find(hwnd: HWND, ptr: LPARAM) -> BOOL {
                let (child, handles) = &mut *(ptr.0 as *mut (u32, Vec<HWND>));
                let mut pid = 0;
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                if pid == *child && !IsWindowVisible(hwnd).as_bool() {
                    handles.push(hwnd);
                }
                BOOL(1)
            }

            let dir = config::TestDirectory::new();
            let path = dir.0.join("doc.html");
            std::fs::write(
                &path,
                r#"<!doctype html><p>before <strong id="word">sample</strong> after</p>
                <script>
                // Keep enough exposed groups between the static text and its
                // document to exercise the deeper Edge/Chromium ancestor walk.
                const p=document.querySelector('p');
                for (let i=0;i<15;i++){
                  const group=document.createElement('section');
                  group.setAttribute('role','group');
                  group.setAttribute('aria-label','Group '+i);
                  p.replaceWith(group);
                  group.append(p);
                }
                let r=document.createRange();r.selectNodeContents(document.querySelector('#word'));
                getSelection().removeAllRanges();getSelection().addRange(r);</script>"#,
            )
            .unwrap();
            let chrome = Path::new(&std::env::var_os("ProgramFiles").unwrap())
                .join("Google/Chrome/Application/chrome.exe");
            let mut browser = Command::new(chrome)
                .creation_flags(CREATE_NO_WINDOW.0)
                .args([
                    "--headless=new",
                    "--no-first-run",
                    "--no-default-browser-check",
                    "--disable-sync",
                    "--disable-background-networking",
                    "--disable-component-update",
                    "--disable-extensions",
                    "--disable-gpu",
                ])
                .arg(format!(
                    "--user-data-dir={}",
                    dir.0.join("profile").display()
                ))
                .arg(url::Url::from_file_path(path).unwrap().as_str())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            let _com = apartment(COINIT_MULTITHREADED).unwrap();
            let client = automation().unwrap();
            let condition = unsafe {
                client
                    .CreatePropertyCondition(UIA_NamePropertyId, &"sample".into())
                    .unwrap()
            };
            let mut result = Err(ReadError::Unsupported);
            for _ in 0..30 {
                std::thread::sleep(Duration::from_millis(200));
                let mut windows = (browser.id(), Vec::<HWND>::new());
                unsafe {
                    let _ = EnumWindows(Some(find), LPARAM(&mut windows as *mut _ as isize));
                    for hwnd in windows.1 {
                        let Ok(run) = client
                            .ElementFromHandle(hwnd)
                            .and_then(|el| el.FindFirst(TreeScope_Descendants, &condition))
                        else {
                            continue;
                        };
                        let source = identify(hwnd).unwrap();
                        let focus = Focus {
                            source: &source,
                            hwnd,
                            pid: browser.id(),
                            edit: false,
                            element: run,
                        };
                        result = focus.read(&client, 20, None);
                        break;
                    }
                }
                if result.is_ok() {
                    break;
                }
            }
            let _ = browser.kill();
            let _ = browser.wait();
            assert_eq!(result.unwrap(), "sample");
        }

        #[test]
        fn cross_process_edit_rich_edit_and_passwords() {
            const FIXTURE: &str = "AURA_TEST_HIDDEN_CONTROLS";
            if std::env::var_os(FIXTURE).is_some() {
                serve_controls();
                return;
            }
            let mut child = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "selection::platform::tests::cross_process_edit_rich_edit_and_passwords",
                    "--nocapture",
                ])
                .env(FIXTURE, "1")
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let mut output = BufReader::new(child.stdout.take().unwrap());
            let raw = (&mut output)
                .lines()
                .map_while(Result::ok)
                .find_map(|line| line.split_once("controls=").map(|(_, s)| s.to_owned()))
                .unwrap();
            let handles = serde_json::from_str::<[usize; 5]>(&raw)
                .unwrap()
                .map(|id| HWND(id as _));
            let _com = apartment(COINIT_MULTITHREADED).unwrap();
            let client = automation().unwrap();
            unsafe {
                assert!(!client.AutoSetFocus().unwrap().as_bool());
                for hwnd in handles {
                    let mut pid = 0;
                    GetWindowThreadProcessId(hwnd, Some(&mut pid));
                    assert_eq!(pid, child.id());
                    assert!(!IsWindowVisible(hwnd).as_bool());
                }
                assert_eq!(edit_selection(handles[4], 4).unwrap(), "字\r\n🙂");
                assert_eq!(edit_selection(handles[4], 3), Err(ReadError::Blocked));
                for hwnd in &handles[2..4] {
                    assert_eq!(edit_selection(*hwnd, 20), Err(ReadError::Blocked));
                }
                let source = identify(GetAncestor(handles[0], GA_ROOT)).unwrap();
                assert!(handles.iter().all(|h| in_window(&source, *h)));
                for &hwnd in &handles[..2] {
                    let focus = Focus {
                        source: &source,
                        hwnd,
                        pid: child.id(),
                        edit: true,
                        element: client.ElementFromHandle(hwnd).unwrap(),
                    };
                    assert_eq!(
                        focus.check(&client.ElementFromHandle(handles[2]).unwrap()),
                        Err(ReadError::Blocked)
                    );
                    assert_eq!(edit_selection(hwnd, 2).unwrap(), "字🙂");
                    assert_eq!(edit_selection(hwnd, 1), Err(ReadError::Blocked));
                    if hwnd == handles[1] {
                        let pattern = focus.pattern(&client, None).unwrap();
                        assert_eq!(focus.range_text(&pattern, 2).unwrap(), "字🙂");
                    }
                    assert_eq!(focus.read(&client, 2, None).unwrap(), "字🙂");
                    assert_eq!(edit_span(hwnd), Ok((3, 6)));
                    message(hwnd, EM_SETSEL, 6, 6).unwrap();
                    assert_eq!(focus.read(&client, 2, None), Err(ReadError::Empty));
                }
                PostMessageW(Some(handles[0]), WM_APP, WPARAM(0), LPARAM(0)).unwrap();
            }
            assert!(child.wait().unwrap().success());
        }
    }
}
#[cfg(target_os = "macos")]
#[path = "selection_macos.rs"]
mod platform;
#[cfg(not(any(windows, target_os = "macos")))]
mod platform {
    use super::*;
    pub fn source() -> Option<Source> {
        Some(Source {
            id: "desktop".into(),
            pid: 0,
            window: 0,
        })
    }
    pub fn tray_source() -> Option<Source> {
        None
    }
    pub fn tray_active() -> bool {
        false
    }
    pub fn display(_: &str) -> (Application, String) {
        (Application::default(), String::new())
    }
    pub fn applications() -> Vec<(Application, String)> {
        vec![]
    }
    pub fn selected(_: &Source, _: usize, _: Option<CursorAnchor>) -> Selection {
        Err(ReadError::Unsupported)
    }
    pub fn readable(_: &Source) -> bool {
        true
    }
    pub fn left() -> bool {
        false
    }
    pub fn other_button() -> bool {
        false
    }
    pub fn esc() -> bool {
        false
    }
    pub fn modifier(_: &str) -> bool {
        false
    }
}

fn catalog(prefs: &desktop::Preferences, items: Vec<(Application, String)>) -> Vec<Application> {
    let mut by_id = BTreeMap::new();
    for (id, r) in &prefs.rules {
        if id != "self" && !r.name.is_empty() {
            by_id.insert(
                id.clone(),
                (
                    Application {
                        id: id.clone(),
                        name: r.name.clone(),
                        icon: None,
                    },
                    String::new(),
                ),
            );
        }
    }
    // Main shortcuts win over versioned processes, independent of scan order.
    #[cfg(windows)]
    let mut items = items;
    #[cfg(windows)]
    items.sort_by_key(|(a, _)| prefs.rule_id(&a.id) == a.id);
    for (mut a, publisher) in items {
        a.id = prefs.rule_id(&a.id).into_owned();
        by_id.insert(a.id.clone(), (a, publisher));
    }
    let (mut apps, publishers): (Vec<_>, Vec<_>) = by_id.into_values().unzip();
    let mut groups = HashMap::<String, Vec<usize>>::new();
    for (index, app) in apps.iter().enumerate() {
        groups
            .entry(app.name.to_lowercase())
            .or_default()
            .push(index);
    }
    for group in groups.values().filter(|group| group.len() > 1) {
        let labels: Vec<_> = group.iter().map(|&i| publishers[i].clone()).collect();
        #[cfg(windows)]
        let labels = desktop::windows_apps::differentiators(
            &group
                .iter()
                .map(|&i| apps[i].id.as_str())
                .collect::<Vec<_>>(),
            labels,
        );
        for (&i, label) in group.iter().zip(labels) {
            if !label.is_empty() {
                apps[i].name.push_str(&format!(" · {label}"));
            }
        }
    }
    apps.sort_by_cached_key(|a| a.name.to_lowercase());
    apps
}
#[tauri::command]
pub async fn applications(app: AppHandle) -> Vec<Application> {
    let prefs = current_config(&app).desktop;
    tauri::async_runtime::spawn_blocking(move || catalog(&prefs, platform::applications()))
        .await
        .unwrap_or_default()
}

fn fingerprint(text: &str) -> u64 {
    use std::hash::{BuildHasher, RandomState};
    static KEY: std::sync::OnceLock<RandomState> = std::sync::OnceLock::new();
    KEY.get_or_init(RandomState::new).hash_one(text)
}
impl SelectionState {
    fn snapshot(&self, token: u64) -> Option<Active> {
        self.tasks.read().unwrap().lookup(token).cloned()
    }
    fn pinned_result(&self, token: u64) -> bool {
        self.tasks.read().unwrap().pinned_result(token)
    }
    fn set_pin(&self, token: u64, pinned: bool) -> bool {
        let mut tasks = self.tasks.write().unwrap();
        if tasks.result.as_ref().is_none_or(|r| r.token != token) {
            return false;
        }
        tasks.pinned = pinned;
        true
    }
    // Both monitors reserve against the generation observed BEFORE any slow native calls.
    fn reserve(
        &self,
        expected: u64,
        source: Source,
        revision: u64,
        channel: Channel,
        text: &str,
        anchor: Option<CursorAnchor>,
    ) -> Option<u64> {
        let mut tasks = self.tasks.write().unwrap();
        let fingerprint = fingerprint(text);
        if channel != Channel::Icon
            && tasks.icon.is_none()
            && tasks.result.as_ref().is_some_and(|a| {
                a.source == source && a.revision == revision && a.fingerprint == fingerprint
            })
        {
            return None;
        }
        self.generation
            .compare_exchange(expected, expected + 1, Ordering::SeqCst, Ordering::SeqCst)
            .ok()?;
        let next = Some(Active {
            token: expected + 1,
            source,
            revision,
            channel,
            fingerprint,
            anchor,
        });
        if channel == Channel::Icon {
            tasks.icon = next;
        } else {
            tasks.icon = None;
            tasks.result = next;
        }
        if let Some(watcher) = self.watcher.get() {
            watcher.unpark();
        }
        Some(expected + 1)
    }
    // A copy already observed while the icon was being prepared may consume that
    // exact icon. No other intervening gesture, request or cancellation may be skipped.
    fn copy_generation(&self, observed: u64, source: &Source, revision: u64, text: &str) -> u64 {
        let next = observed.wrapping_add(1);
        if self.snapshot(next).is_some_and(|a| {
            a.channel == Channel::Icon
                && &a.source == source
                && a.revision == revision
                && a.fingerprint == fingerprint(text)
        }) {
            next
        } else {
            observed
        }
    }
    // Mouse-down advances the generation even if the previous result is pinned,
    // so an earlier, slower selection read cannot win the next gesture.
    fn expire(&self, expected: u64, dismiss_pinned: bool) -> Option<Tasks> {
        let mut tasks = self.tasks.write().unwrap();
        // A result can outlive several cancelled icons. Unpinning it restores
        // the normal loss-of-selection behaviour without expiring a newer icon.
        if !dismiss_pinned
            && !tasks.pinned
            && self.generation.load(Ordering::SeqCst) != expected
            && tasks.result.as_ref().is_some_and(|a| a.token == expected)
        {
            return Some(Tasks {
                result: tasks.result.take(),
                ..Default::default()
            });
        }
        self.generation
            .compare_exchange(expected, expected + 1, Ordering::SeqCst, Ordering::SeqCst)
            .ok()?;
        if tasks.pinned && !dismiss_pinned {
            return Some(Tasks {
                icon: tasks.icon.take(),
                ..Default::default()
            });
        }
        Some(std::mem::take(&mut *tasks))
    }
}
fn notify_expired(app: &AppHandle, label: &'static str, token: u64) {
    if let Some(w) = app.get_webview_window(label) {
        let _ = w.emit_to(
            tauri::EventTarget::webview_window(label),
            "automatic-invalidated",
            token,
        );
    }
}
fn announce_invalidated(app: &AppHandle, expired: Tasks) {
    if let Some(icon) = expired.icon {
        notify_expired(app, ICON_WINDOW, icon.token);
    }
    if let Some(result) = expired.result {
        for label in ["aura", TRANSLATION_WINDOW_LABEL] {
            notify_expired(app, label, result.token);
        }
    }
}
fn expire(app: &AppHandle, expected: u64) {
    if let Some(expired) = app.state::<SelectionState>().expire(expected, false) {
        announce_invalidated(app, expired);
    }
}
pub fn invalidate(app: &AppHandle) {
    let state = app.state::<SelectionState>();
    state.settings_epoch.fetch_add(1, Ordering::SeqCst);
    let message = state.status.read().unwrap().message;
    let clear = {
        let config = app.state::<ConfigState>();
        let c = config.read().unwrap();
        c.desktop.paused()
            || c.desktop.selection == "off"
                && (message != Some(ACCESSIBILITY) || !c.aura_mode_enabled)
    };
    if clear {
        update_status(app, None);
    }
    let expired = {
        let mut tasks = state.tasks.write().unwrap();
        state.generation.fetch_add(1, Ordering::SeqCst);
        std::mem::take(&mut *tasks)
    };
    if let Some(watcher) = state.watcher.get() {
        watcher.unpark();
    }
    announce_invalidated(app, expired)
}

fn allowed(c: &AppConfig, id: &str, channel: Channel) -> bool {
    c.desktop.allows(id)
        && match channel {
            Channel::Copy => c.aura_mode_enabled,
            Channel::Icon => c.desktop.trigger(id) == "icon",
            Channel::Selection => matches!(c.desktop.trigger(id), "instant" | "modifier" | "icon"),
        }
}
fn effective(
    app: &AppHandle,
    source: &Source,
    channel: Channel,
    revision: u64,
) -> Option<AppConfig> {
    #[cfg(windows)]
    if windows_events::quiet() {
        return None;
    }
    let mut c = current_config(app);
    if !allowed(&c, &source.id, channel) || automatic_clipboard_guard(app) != (false, revision) {
        return None;
    }
    if let Some(profile) = c
        .desktop
        .rule(&source.id)
        .map(|r| &r.profile)
        .filter(|p| !p.is_empty() && **p != c.active_profile_id)
    {
        let p = app.state::<ProfilesState>().read().unwrap().find(profile)?;
        p.apply_to_config(&mut c);
        secrets::hydrate_api_key(&mut c).ok()?;
    }
    desktop::validate(&c.desktop, &c.provider, &c.api_base_url).ok()?;
    interaction::is_ready(&c).then_some(c)
}

fn task_source_allowed(pinned: bool, trusted: bool, still_focused: impl FnOnce() -> bool) -> bool {
    trusted && (pinned || still_focused())
}

pub fn valid_token(app: &AppHandle, token: u64) -> bool {
    let state = app.state::<SelectionState>();
    let Some(a) = state.snapshot(token) else {
        return false;
    };
    #[cfg(windows)]
    if !state.pinned_result(token) && windows_events::quiet() {
        return false;
    }
    let permitted = allowed(
        &app.state::<ConfigState>().read().unwrap(),
        &a.source.id,
        a.channel,
    );
    #[cfg(target_os = "macos")]
    let trusted = platform::trusted();
    #[cfg(not(target_os = "macos"))]
    let trusted = true;
    permitted
        && automatic_clipboard_guard(app) == (false, a.revision)
        && task_source_allowed(state.pinned_result(token), trusted, || {
            platform::source().as_ref() == Some(&a.source)
        })
        && state.snapshot(token).is_some()
}
pub(crate) fn copy_source(app: &AppHandle, revision: u64) -> Option<Source> {
    let s = platform::source()?;
    #[cfg(target_os = "macos")]
    if !allowed(
        &app.state::<ConfigState>().read().unwrap(),
        &s.id,
        Channel::Selection,
    ) {
        return None;
    }
    effective(app, &s, Channel::Copy, revision)?;
    Some(s)
}
pub(crate) fn copy_readable(s: &Source) -> bool {
    #[cfg(windows)]
    if !platform::owns_copy(s) {
        return false;
    }
    platform::readable(s) && platform::source().as_ref() == Some(s)
}

#[cfg(any(target_os = "macos", test))]
fn macos_copy(
    source: &Source,
    foreground: Option<Source>,
    read_copy: impl FnOnce() -> Option<String>,
    selection: impl FnOnce() -> Selection,
) -> Option<String> {
    if foreground.as_ref() != Some(source) {
        return None;
    }
    let selected = selection().ok()?;
    (read_copy()? == selected).then_some(selected)
}

#[cfg(target_os = "macos")]
pub(crate) fn verified_macos_copy(
    app: &AppHandle,
    source: &Source,
    revision: u64,
    read_copy: impl FnOnce() -> Option<String>,
) -> Option<String> {
    macos_copy(source, platform::source(), read_copy, || {
        if automatic_clipboard_guard(app) != (false, revision) {
            return Err(ReadError::Blocked);
        }
        let limit = {
            let config = app.state::<ConfigState>();
            let c = config.read().unwrap();
            if !allowed(&c, &source.id, Channel::Selection)
                || !allowed(&c, &source.id, Channel::Copy)
            {
                return Err(ReadError::Blocked);
            }
            c.desktop.limit
        };
        selected(source, limit, None)
    })
}

#[tauri::command]
pub fn bubble_pin(window: WebviewWindow, token: u64, pinned: bool) -> Result<(), String> {
    if window.label() != "aura" || !window.state::<SelectionState>().set_pin(token, pinned) {
        return Err("译文已更新".into());
    }
    Ok(())
}

#[tauri::command]
pub fn dismiss_bubble(window: WebviewWindow, token: u64) {
    if window.label() != "aura" {
        return;
    }
    let state = window.state::<SelectionState>();
    let mut tasks = state.tasks.write().unwrap();
    if tasks.result.as_ref().is_some_and(|r| r.token == token) {
        tasks.result = None;
        tasks.pinned = false;
    }
}

fn place(anchor: f64, start: f64, extent: f64, size: f64, gap: f64, vertical: bool) -> f64 {
    let end = start + extent - size;
    let desired = if !vertical {
        anchor - size / 2.
    } else if anchor + gap <= end {
        anchor + gap
    } else {
        anchor - gap - size
    };
    desired.clamp(start, end.max(start))
}

fn pinned_axis(pos: i32, start: i32, extent: u32, requested: f64, min: f64) -> (i32, f64) {
    let end = start.saturating_add_unsigned(extent);
    let pos = pos.clamp(start, (end - min.ceil() as i32).max(start));
    (pos, requested.min((end - pos) as f64))
}
#[tauri::command]
pub async fn bubble_bounds(
    window: WebviewWindow,
    width: f64,
    height: f64,
    token: u64,
) -> Result<Option<[f64; 2]>, String> {
    if !matches!(window.label(), "aura" | ICON_WINDOW) || !width.is_finite() || !height.is_finite()
    {
        return Err("浮窗参数无效".into());
    }
    let w = window.clone();
    let (tx, rx) = oneshot::channel();
    window
        .run_on_main_thread(move || {
            let result = (|| -> Result<Option<[f64; 2]>, String> {
                let state = w.state::<SelectionState>();
                if !valid_token(w.app_handle(), token) {
                    return Ok(None);
                }
                let Some(task) = state.snapshot(token) else {
                    return Ok(None);
                };
                if (w.label() == ICON_WINDOW) != (task.channel == Channel::Icon) {
                    return Ok(None);
                }
                let pinned = state.pinned_result(token);
                let monitor = if pinned {
                    w.current_monitor()
                } else {
                    let anchor = task.anchor.ok_or("选区已失效")?;
                    w.monitor_from_point(anchor.x, anchor.y)
                }
                .map_err(|e| e.to_string())?
                .or_else(|| w.primary_monitor().ok().flatten())
                .ok_or("显示器不可用")?;
                let area = monitor.work_area();
                let scale = monitor.scale_factor();
                let width = (width.clamp(38., 520.) * scale)
                    .ceil()
                    .min(area.size.width as f64);
                let height = (height.clamp(38., 480.) * scale)
                    .ceil()
                    .min(area.size.height as f64);
                let (width, height, limits) = if pinned {
                    let pos = w.outer_position().map_err(|e| e.to_string())?;
                    let (x, width) =
                        pinned_axis(pos.x, area.position.x, area.size.width, width, 96. * scale);
                    let (y, height) = pinned_axis(
                        pos.y,
                        area.position.y,
                        area.size.height,
                        height,
                        90. * scale,
                    );
                    if (x, y) != (pos.x, pos.y) {
                        w.set_position(PhysicalPosition::new(x, y))
                            .map_err(|e| e.to_string())?;
                    }
                    let available = [
                        (area.size.width as f64 - (x - area.position.x) as f64) / scale,
                        (area.size.height as f64 - (y - area.position.y) as f64) / scale,
                    ];
                    (width, height, Some(available))
                } else {
                    let anchor = task.anchor.ok_or("选区已失效")?;
                    let x = place(
                        anchor.x,
                        area.position.x as f64,
                        area.size.width as f64,
                        width,
                        0.,
                        false,
                    );
                    let y = place(
                        anchor.y,
                        area.position.y as f64,
                        area.size.height as f64,
                        height,
                        14. * scale,
                        true,
                    );
                    w.set_position(PhysicalPosition::new(x, y))
                        .map_err(|e| e.to_string())?;
                    (width, height, None)
                };
                w.set_size(tauri::PhysicalSize::new(width as u32, height as u32))
                    .map_err(|e| e.to_string())?;
                if valid_token(w.app_handle(), token) {
                    w.show().map_err(|e| e.to_string())?
                }
                Ok(limits)
            })();
            let _ = tx.send(result);
        })
        .map_err(|e| e.to_string())?;
    rx.await.map_err(|e| e.to_string())?
}
#[derive(Serialize, Clone)]
struct Automatic {
    text: String,
    config: secrets::EditorConfig,
    icon: bool,
    automatic: bool,
    token: u64,
}
fn safe_text(config: &AppConfig, text: &str) -> bool {
    !text.trim().is_empty()
        && text.chars().count() <= config.desktop.limit
        && (!config.aura_guard_enabled || aura_guard::detect_sensitive_clipboard(text).is_none())
}

fn submit(
    app: &AppHandle,
    text: String,
    source: Source,
    channel: Channel,
    revision: u64,
    expected: u64,
    anchor: Option<CursorAnchor>,
) -> Option<u64> {
    let config = effective(app, &source, channel, revision)?;
    if !safe_text(&config, &text) || platform::source().as_ref() != Some(&source) {
        return None;
    }
    let state = app.state::<SelectionState>();
    let previous = state.snapshot(expected);
    let token = state.reserve(expected, source, revision, channel, &text, anchor)?;
    let icon = channel == Channel::Icon;
    let compact = config.desktop.mode == "aura" || icon;
    if let Some(previous) = previous.filter(|a| a.channel == Channel::Icon) {
        notify_expired(app, ICON_WINDOW, previous.token);
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let payload = Automatic {
            text,
            config: config.into(),
            icon,
            automatic: true,
            token,
        };
        if deliver(&app, payload, compact).await.is_err() && valid_token(&app, token) {
            expire(&app, token);
            emit_daemon_error(&app, "selection", "无法显示翻译窗口", false);
        }
    });
    Some(token)
}
async fn deliver(app: &AppHandle, payload: Automatic, compact: bool) -> Result<(), String> {
    let label = if payload.icon {
        ICON_WINDOW
    } else if compact {
        "aura"
    } else {
        TRANSLATION_WINDOW_LABEL
    };
    if !valid_token(app, payload.token) {
        return Ok(());
    }
    let handoff = ensure_window(app, label).await?;
    if !handoff.wait_until_ready().await? {
        expire(app, payload.token);
        return Ok(());
    }
    // First WebView creation can outlast the debounce. Recheck the selection
    // off the GUI thread after startup, before exposing the window or the text.
    if handoff.created {
        let Some(a) = app.state::<SelectionState>().snapshot(payload.token) else {
            return Ok(());
        };
        if a.channel != Channel::Copy {
            let check = app.clone();
            if !tauri::async_runtime::spawn_blocking(move || selection_matches(&check, &a))
                .await
                .unwrap_or(false)
            {
                expire(app, payload.token);
                return Ok(());
            }
        }
    }
    let w = handoff.window.clone();
    let (tx, rx) = oneshot::channel();
    handoff
        .window
        .run_on_main_thread(move || {
            let result = (|| -> Result<(), String> {
                if !handoff.lifetime.accepts_handoff()
                    || !valid_token(w.app_handle(), payload.token)
                {
                    return Ok(());
                }
                if !compact {
                    // A delayed blur from the last manual session must not hide this handoff.
                    invalidate_translation_blur(&w);
                    show_automatic(&w)?;
                }
                if payload.icon {
                    let _ = w.emit_to(
                        tauri::EventTarget::webview_window(ICON_WINDOW),
                        "ui-language",
                        &payload.config.config.desktop.language,
                    );
                    return w
                        .emit_to(
                            tauri::EventTarget::webview_window(ICON_WINDOW),
                            "selection-icon",
                            payload.token,
                        )
                        .map_err(|e| e.to_string());
                }
                if valid_token(w.app_handle(), payload.token) {
                    w.emit_to(
                        tauri::EventTarget::webview_window(label),
                        "automatic-translation",
                        payload,
                    )
                    .map_err(|e| e.to_string())?;
                }
                Ok(())
            })();
            let _ = tx.send(result);
        })
        .map_err(|e| e.to_string())?;
    rx.await.map_err(|e| e.to_string())?
}

fn restore_automatic_editor(w: &WebviewWindow, config: &AppConfig) -> Result<(), String> {
    apply_translation_window_preferences(w, config)?;
    if let Some(placement) = &config.pinned_translation_placement {
        restore_window_from_saved_placement(
            w,
            placement,
            DEFAULT_TRANSLATION_WIDTH,
            DEFAULT_TRANSLATION_HEIGHT,
            0.,
        );
    }
    Ok(())
}

#[cfg(windows)]
fn automatic_show_options(
    pinned: bool,
) -> (
    windows::Win32::Foundation::HWND,
    windows::Win32::UI::WindowsAndMessaging::SET_WINDOW_POS_FLAGS,
) {
    use windows::Win32::UI::WindowsAndMessaging::{
        HWND_TOP, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
    };
    (
        if pinned { HWND_TOPMOST } else { HWND_TOP },
        SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
    )
}

#[cfg(all(test, windows))]
#[test]
fn automatic_editor_shows_at_the_saved_level_without_activating() {
    use windows::Win32::UI::WindowsAndMessaging::{
        HWND_TOP, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
    };
    for (pinned, expected) in [(false, HWND_TOP), (true, HWND_TOPMOST)] {
        let (level, flags) = automatic_show_options(pinned);
        assert_eq!(level, expected);
        assert!(flags.contains(SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOMOVE | SWP_NOSIZE));
    }
}

// The Windows translation window builder must use focused(false) so Tao's
// visibility update also uses SW_SHOWNOACTIVATE. Toggling focusability on a visible window
// reapplies the window styles and invokes ShowWindow again.
#[cfg(windows)]
fn show_automatic(w: &WebviewWindow) -> Result<(), String> {
    use windows::Win32::UI::WindowsAndMessaging::SetWindowPos;
    let hidden = !w.is_visible().map_err(|e| e.to_string())?;
    let config = current_config(w.app_handle());
    if hidden {
        restore_automatic_editor(w, &config)?;
    }
    let (level, flags) = automatic_show_options(config.window_pinned);
    // A previous result may still be visible behind the newly active source.
    let hwnd = w.hwnd().map_err(|e| e.to_string())?;
    unsafe {
        SetWindowPos(hwnd, Some(level), 0, 0, 0, 0, flags).map_err(|e| e.to_string())?;
    }
    // Synchronize Tao's visibility flags so a later hide or manual focus works.
    if hidden {
        w.show().map_err(|e| e.to_string())?;
    }
    Ok(())
}
#[cfg(not(windows))]
fn show_automatic(w: &WebviewWindow) -> Result<(), String> {
    if w.is_visible().map_err(|e| e.to_string())? {
        return Ok(());
    }
    restore_automatic_editor(w, &current_config(w.app_handle()))?;
    w.set_focusable(false).map_err(|e| e.to_string())?;
    let shown = w.show();
    w.set_focusable(true).map_err(|e| e.to_string())?;
    shown.map_err(|e| e.to_string())
}
fn anchor(app: &AppHandle) -> Option<CursorAnchor> {
    app.cursor_position()
        .ok()
        .map(|p| CursorAnchor { x: p.x, y: p.y })
}
pub(crate) fn dispatch_copy(
    app: &AppHandle,
    text: String,
    source: Source,
    revision: u64,
    expected: u64,
) {
    let expected = app
        .state::<SelectionState>()
        .copy_generation(expected, &source, revision, &text);
    submit(
        app,
        text,
        source,
        Channel::Copy,
        revision,
        expected,
        anchor(app),
    );
}
fn selected(source: &Source, limit: usize, anchor: Option<CursorAnchor>) -> Selection {
    let text = platform::selected(source, limit, anchor)?;
    let text = text.trim();
    if text.is_empty() {
        return Err(ReadError::Empty);
    }
    Ok(text.to_owned())
}

#[cfg(any(windows, target_os = "macos"))]
pub fn tray_action(app: &AppHandle, action: &str) {
    let confirm = action == "confirm";
    let token = {
        let state = app.state::<SelectionState>();
        let tasks = state.tasks.read().unwrap();
        let task = if confirm { &tasks.icon } else { &tasks.result };
        let Some(task) = task else { return };
        task.token
    };
    let label = if confirm { ICON_WINDOW } else { "aura" };
    let Some(window) = app
        .get_webview_window(label)
        .filter(|w| w.is_visible().unwrap_or(false))
    else {
        return;
    };
    let target = tauri::EventTarget::webview_window(label);
    if confirm {
        let _ = window.emit_to(target, "confirm-selection", token);
    } else {
        let _ = window.emit_to(
            target,
            "bubble-action",
            serde_json::json!({ "token": token, "action": action }),
        );
    }
}

#[tauri::command]
pub async fn accept_selection(
    app: AppHandle,
    window: WebviewWindow,
    token: u64,
) -> Result<(), String> {
    let stale = || "选区已失效".to_owned();
    if window.label() != ICON_WINDOW {
        return Err(stale());
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    while platform::tray_active() {
        if app.state::<SelectionState>().snapshot(token).is_none() {
            return Err(stale());
        }
        if Instant::now() >= deadline {
            expire(&app, token);
            return Err(stale());
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
    let a = app
        .state::<SelectionState>()
        .snapshot(token)
        .filter(|a| a.channel == Channel::Icon)
        .ok_or_else(stale)?;
    let c = effective(&app, &a.source, Channel::Icon, a.revision).ok_or_else(stale)?;
    let source = a.source.clone();
    let value = tauri::async_runtime::spawn_blocking(move || {
        selected(&source, c.desktop.limit, a.anchor).ok()
    })
    .await
    .map_err(|_| stale())?;
    let Some(text) = value.filter(|t| fingerprint(t) == a.fingerprint && valid_token(&app, token))
    else {
        expire(&app, token);
        return Err(stale());
    };
    submit(
        &app,
        text,
        a.source,
        Channel::Selection,
        a.revision,
        token,
        a.anchor,
    )
    .ok_or_else(stale)?;
    Ok(())
}
fn hotkey_input(selection: Option<Selection>, clipboard: impl FnOnce() -> String) -> Selection {
    match selection {
        None => Ok(String::new()),
        Some(Ok(text)) if text.is_empty() => Ok(clipboard()),
        Some(Err(ReadError::Empty)) => Ok(clipboard()),
        Some(other) => other,
    }
}

pub async fn explicit_selection(
    app: &AppHandle,
    clipboard: impl FnOnce() -> String,
) -> Result<String, &'static str> {
    if !cfg!(any(windows, target_os = "macos")) {
        return hotkey_input(None, clipboard).map_err(read_notice);
    }
    let point = anchor(app);
    let selection = tauri::async_runtime::spawn_blocking(move || {
        #[cfg(windows)]
        let source = platform::explicit_source()?;
        #[cfg(not(windows))]
        let source = platform::source().ok_or(ReadError::Blocked)?;
        let result = platform::selected(&source, 32000, point);
        if platform::source().as_ref() != Some(&source) {
            return Err(ReadError::Blocked);
        }
        result
    })
    .await
    .unwrap_or(Err(ReadError::Blocked));
    hotkey_input(Some(selection), clipboard).map_err(read_notice)
}

fn over_bubble(app: &AppHandle) -> bool {
    ["aura", ICON_WINDOW]
        .iter()
        .any(|label| over_window(app, label))
}
fn over_window(app: &AppHandle, label: &str) -> bool {
    let Some(w) = app.get_webview_window(label) else {
        return false;
    };
    if !w.is_visible().unwrap_or(false) {
        return false;
    }
    if let (Ok(p), Ok(o), Ok(d)) = (w.cursor_position(), w.outer_position(), w.outer_size()) {
        return p.x >= o.x as f64
            && p.y >= o.y as f64
            && p.x < (o.x as f64 + d.width as f64)
            && p.y < (o.y as f64 + d.height as f64);
    }
    false
}

#[derive(Clone, Copy, Default)]
struct Buttons {
    primary: bool,
    other: bool,
    escape: bool,
}

#[derive(PartialEq, Debug)]
enum Edge {
    Press,
    Release,
    Cancel,
    Escape,
    None,
}

impl Buttons {
    fn update(&mut self, next: Self) -> Edge {
        let previous = std::mem::replace(self, next);
        if next.escape && !previous.escape {
            Edge::Escape
        } else if next.other && !previous.other {
            Edge::Cancel
        } else if next.escape || next.other {
            Edge::None
        } else if next.primary && !previous.primary {
            Edge::Press
        } else if !next.primary && previous.primary {
            Edge::Release
        } else {
            Edge::None
        }
    }
}

struct Gesture {
    press: Option<CursorAnchor>,
    activating: Option<Instant>,
    source: Source,
    revision: u64,
    generation: u64,
}
impl Gesture {
    fn current(&self, app: &AppHandle) -> bool {
        self.authorized(app) && platform::source().as_ref() == Some(&self.source)
    }
    fn authorized(&self, app: &AppHandle) -> bool {
        self.generation
            == app
                .state::<SelectionState>()
                .generation
                .load(Ordering::SeqCst)
            && automatic_clipboard_guard(app) == (false, self.revision)
    }
    fn held(&mut self, app: &AppHandle) -> bool {
        if !self.authorized(app) {
            return false;
        }
        if platform::source().as_ref() == Some(&self.source) {
            self.activating = None;
            return true;
        }
        // An initial press may itself be what activates the target. Once active,
        // leaving the window even while still dragging cancels this gesture.
        self.activating
            .is_some_and(|at| at.elapsed() < Duration::from_millis(100))
    }
}
// The release can precede a browser's accessibility update. Retry only an
// initial missing selection. Once there is text, a change cancels this gesture.
fn stable_selection(
    delay: Duration,
    mut wait: impl FnMut(Duration) -> bool,
    mut read: impl FnMut() -> Selection,
) -> Selection {
    let started = Instant::now();
    let mut elapsed = Duration::ZERO;
    let mut initial = [16, 40, 80].into_iter();
    let first = loop {
        let remaining = delay.saturating_sub(elapsed);
        let step = initial
            .next()
            .map(Duration::from_millis)
            .unwrap_or(remaining.min(Duration::from_millis(120)));
        if !wait(step) {
            return Err(ReadError::Blocked);
        }
        let sample = read();
        elapsed = (elapsed + step).max(started.elapsed());
        match sample {
            Err(ReadError::Empty | ReadError::Unsupported)
                if initial.len() > 0 || elapsed < delay => {}
            result => break result?,
        }
    };
    if !wait(delay.saturating_sub(elapsed).max(Duration::from_millis(30))) || read()? != first {
        return Err(ReadError::Blocked);
    }
    Ok(first)
}

fn released(app: &AppHandle, gesture: Gesture, prefs: &desktop::Preferences) {
    let channel = match prefs.trigger(&gesture.source.id) {
        "instant" => Channel::Selection,
        "modifier" if platform::modifier(&prefs.modifier) => Channel::Selection,
        "icon" => Channel::Icon,
        _ => return,
    };
    let anchor = anchor(app);
    let dragged = gesture
        .press
        .zip(anchor)
        .is_some_and(|(start, end)| (start.x - end.x).abs() >= 4. || (start.y - end.y).abs() >= 4.);
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let Some(c) = effective(&app, &gesture.source, channel, gesture.revision) else {
            return;
        };
        let current = || !platform::left() && !platform::other_button() && gesture.current(&app);
        let value = stable_selection(
            Duration::from_millis(c.desktop.delay.min(2000)),
            |duration| {
                let deadline = Instant::now() + duration;
                while current() {
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    if remaining.is_zero() {
                        return true;
                    }
                    std::thread::sleep(remaining.min(Duration::from_millis(20)));
                }
                false
            },
            || {
                let text = selected(&gesture.source, c.desktop.limit, anchor)?;
                if !safe_text(&c, &text) {
                    return Err(ReadError::Blocked);
                }
                Ok(text)
            },
        );
        if !current() {
            return;
        }
        let text = match value {
            Ok(text) => text,
            Err(ReadError::Unsupported) if dragged => {
                update_status(&app, Some(UNAVAILABLE));
                return;
            }
            #[cfg(windows)]
            Err(error @ (ReadError::Elevated | ReadError::AccessDenied)) if dragged => {
                update_status(&app, Some(read_notice(error)));
                return;
            }
            Err(_) => return,
        };
        update_status(&app, None);
        submit(
            &app,
            text,
            gesture.source,
            channel,
            gesture.revision,
            gesture.generation,
            anchor,
        );
    });
}

fn selection_matches(app: &AppHandle, a: &Active) -> bool {
    if !valid_token(app, a.token) {
        return false;
    }
    let limit = app.state::<ConfigState>().read().unwrap().desktop.limit;
    selected(&a.source, limit, a.anchor).is_ok_and(|text| fingerprint(&text) == a.fingerprint)
}

fn watch_active(app: &AppHandle, a: Active, last_check: &mut Instant, busy: &Arc<AtomicBool>) {
    if !valid_token(app, a.token) {
        if !platform::tray_active() {
            expire(app, a.token);
        }
        return;
    }
    if a.channel == Channel::Copy
        || app.state::<SelectionState>().pinned_result(a.token)
        || last_check.elapsed() < Duration::from_millis(240)
        || busy.swap(true, Ordering::SeqCst)
    {
        return;
    }
    *last_check = Instant::now();
    let app = app.clone();
    let busy = busy.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<SelectionState>();
        if !state.pinned_result(a.token)
            && !selection_matches(&app, &a)
            && !state.pinned_result(a.token)
            && !platform::tray_active()
        {
            expire(&app, a.token)
        }
        busy.store(false, Ordering::SeqCst);
    });
}
#[cfg(windows)]
#[derive(Default)]
struct IdleSampler {
    input: Option<(u32, Instant)>,
}

#[cfg(windows)]
impl IdleSampler {
    fn period(&mut self, watching: bool, active: bool, down: bool) -> Option<Duration> {
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
        if !watching && !active {
            return None;
        }
        if down {
            return Some(Duration::from_millis(8));
        }
        let mut last = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            ..Default::default()
        };
        if !unsafe { GetLastInputInfo(&mut last) }.as_bool() {
            return Some(Duration::from_millis(16));
        }
        Some(self.delay(last.dwTime, Instant::now(), active))
    }

    fn delay(&mut self, stamp: u32, now: Instant, active: bool) -> Duration {
        let (previous, changed) = self.input.get_or_insert((stamp, now));
        if *previous != stamp {
            *previous = stamp;
            *changed = now;
        }
        let idle = now.saturating_duration_since(*changed);
        Duration::from_millis(if idle < Duration::from_secs(2) {
            12
        } else if active || idle < Duration::from_secs(15) {
            32
        } else {
            64
        })
    }
}

#[cfg(windows)]
#[test]
fn idle_backoff_resets_when_input_returns() {
    let mut sampler = IdleSampler::default();
    let start = Instant::now();
    assert_eq!(sampler.delay(10, start, false).as_millis(), 12);
    assert_eq!(
        sampler
            .delay(10, start + Duration::from_secs(3), false)
            .as_millis(),
        32
    );
    assert_eq!(
        sampler
            .delay(10, start + Duration::from_secs(20), false)
            .as_millis(),
        64
    );
    assert_eq!(
        sampler
            .delay(12, start + Duration::from_secs(21), false)
            .as_millis(),
        12
    );
    assert_eq!(
        sampler.period(true, false, true),
        Some(Duration::from_millis(8))
    );
    assert_eq!(sampler.period(false, false, false), None);
}

pub fn spawn(app: &AppHandle, #[cfg(windows)] foreground: std::sync::mpsc::Receiver<()>) {
    if !cfg!(any(windows, target_os = "macos")) {
        return;
    }
    // Version-resource reads and synchronous tray updates can outlast a short drag.
    // Keep them off the button sampler.
    let tray = app.clone();
    std::thread::spawn(move || {
        let state = tray.state::<SelectionState>();
        loop {
            if let Some(s) =
                platform::tray_source().filter(|s| s.id != state.last.read().unwrap().id)
            {
                *state.last.write().unwrap() = platform::display(&s.id).0;
                #[cfg(windows)]
                update_status(&tray, None);
                refresh_tray_menu(&tray);
            }
            #[cfg(windows)]
            if foreground.recv().is_ok() {
                if let Some(watcher) = state.watcher.get() {
                    watcher.unpark();
                }
                continue;
            }
            // macOS and Windows hook failure only.
            std::thread::sleep(Duration::from_millis(400));
        }
    });
    let app = app.clone();
    std::thread::spawn(move || {
        let mut buttons = Buttons {
            primary: platform::left(),
            ..Default::default()
        };
        let mut last_check = Instant::now();
        let busy = Arc::new(AtomicBool::new(false));
        let mut start: Option<Gesture> = None;
        let state = app.state::<SelectionState>();
        let _ = state.watcher.set(std::thread::current());
        let config = app.state::<ConfigState>();
        let mut baseline = None;
        #[cfg(windows)]
        let mut input = IdleSampler::default();
        loop {
            let latest = state.settings_epoch.load(Ordering::SeqCst);
            let (watching, copying) = {
                let c = config.read().unwrap();
                let enabled = !c.desktop.paused();
                (
                    enabled && c.desktop.selection != "off",
                    enabled && c.aura_mode_enabled,
                )
            };
            let active = {
                let tasks = state.tasks.read().unwrap();
                tasks.icon.clone().or_else(|| tasks.result.clone())
            };
            #[cfg(windows)]
            if !watching && active.is_none() {
                // SelectionState::reserve and invalidate unpark this thread.
                // A finite pause also needs a wake-up when the deadline expires.
                start = None;
                baseline = None;
                let deadline = {
                    let c = config.read().unwrap();
                    (c.desktop.selection != "off" && c.desktop.paused_until < PAUSE_INDEFINITELY)
                        .then_some(c.desktop.paused_until)
                };
                if let Some(deadline) = deadline {
                    let remaining = deadline.saturating_sub(desktop::now()).min(86_400);
                    std::thread::park_timeout(Duration::from_secs(remaining));
                } else {
                    std::thread::park();
                }
                continue;
            }
            #[cfg(target_os = "macos")]
            if (watching || copying) && !platform::trusted() {
                update_status(&app, Some(ACCESSIBILITY));
            } else if state.status.read().unwrap().message == Some(ACCESSIBILITY) {
                update_status(&app, None);
            }
            let next = Buttons {
                primary: platform::left(),
                other: platform::other_button(),
                escape: (active.is_some() || watching) && platform::esc(),
            };
            if baseline != Some((latest, watching)) {
                baseline = Some((latest, watching));
                start = None;
                buttons = next;
            }
            match buttons.update(next) {
                Edge::Escape => {
                    start = None;
                    if platform::tray_active() {
                        continue;
                    }
                    if let Some(expired) =
                        state.expire(state.generation.load(Ordering::SeqCst), true)
                    {
                        announce_invalidated(&app, expired);
                    }
                }
                Edge::Press | Edge::Cancel => {
                    start = None;
                    if (active.is_some() || watching) && (active.is_none() || !over_bubble(&app)) {
                        expire(&app, state.generation.load(Ordering::SeqCst));
                        let generation = state.generation.load(Ordering::SeqCst);
                        if next.primary && !next.other && watching {
                            if let (false, revision) = automatic_clipboard_guard(&app) {
                                let press = anchor(&app);
                                #[cfg(windows)]
                                let target = platform::press_source(press);
                                #[cfg(not(windows))]
                                let target = platform::source();
                                start = target
                                    .filter(|s| {
                                        allowed(&config.read().unwrap(), &s.id, Channel::Selection)
                                    })
                                    .map(|source| Gesture {
                                        press,
                                        activating: Some(Instant::now()),
                                        source,
                                        revision,
                                        generation,
                                    });
                            }
                        }
                    }
                }
                Edge::Release => {
                    if let Some(g) = start.take().filter(|_| watching) {
                        let prefs = config.read().unwrap().desktop.clone();
                        released(&app, g, &prefs);
                    }
                }
                Edge::None => (),
            }
            if start.as_mut().is_some_and(|g| !watching || !g.held(&app)) {
                start = None;
            }
            #[cfg(windows)]
            let has_task = active.is_some();
            if let Some(a) = active {
                watch_active(&app, a, &mut last_check, &busy)
            }
            #[cfg(windows)]
            {
                let _ = copying;
                if let Some(period) = input.period(watching, has_task, next.primary) {
                    std::thread::park_timeout(period);
                }
            }
            #[cfg(not(windows))]
            std::thread::park_timeout(Duration::from_millis(if watching {
                8
            } else if copying {
                16
            } else {
                240
            }));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[cfg(windows)]
    fn elevated_selection_never_substitutes_clipboard() {
        let result = hotkey_input(Some(Err(ReadError::Elevated)), || panic!("clipboard"));
        assert_eq!(result.map_err(read_notice), Err(ELEVATED));
        assert!(read_notice(ReadError::Unsupported).contains("PDF"));
        assert_ne!(read_notice(ReadError::Blocked), ELEVATED);
    }

    #[test]
    fn hotkey_input_does_not_substitute_clipboard_for_denied_or_unsupported_reads() {
        for error in [ReadError::Blocked, ReadError::Unsupported] {
            let mut reads = 0;
            let input = hotkey_input(Some(Err(error)), || {
                reads += 1;
                "fixture-B".into()
            });
            assert_eq!(input, Err(error));
            assert_eq!(reads, 0);
        }
    }

    #[test]
    fn hotkey_input_without_a_native_provider_recalls_the_editor_without_clipboard() {
        let input = hotkey_input(None, || panic!("clipboard"));
        assert_eq!(input, Ok(String::new()));
        let outcome = interaction::decide_hotkey(interaction::HotkeyContext {
            window_visible: false,
            clipboard_empty: input.unwrap().is_empty(),
            matches_last_request: false,
        });
        assert_eq!(outcome, interaction::HotkeyOutcome::Recall);
    }

    #[test]
    fn hotkey_input_reads_clipboard_once_for_a_successful_zero_length_native_read() {
        for clipboard in ["fixture-B", ""] {
            let mut reads = 0;
            let input = hotkey_input(Some(Ok(String::new())), || {
                reads += 1;
                clipboard.into()
            });
            assert_eq!(input, Ok(clipboard.into()));
            assert_eq!(reads, 1);
        }
    }

    #[test]
    fn hotkey_input_prefers_selection_and_only_falls_back_on_empty() {
        for selected in ["fixture-A", "   ", "\t\n", "\u{3000}"] {
            assert_eq!(
                hotkey_input(Some(Ok(selected.into())), || panic!("clipboard")),
                Ok(selected.into())
            );
        }
        for clipboard in ["fixture-B", ""] {
            assert_eq!(
                hotkey_input(Some(Err(ReadError::Empty)), || clipboard.into()),
                Ok(clipboard.into())
            );
        }
    }

    fn source(window: usize) -> Source {
        Source {
            id: "reader".into(),
            window,
            pid: 42,
        }
    }
    #[test]
    fn selection_status_only_changes_on_failure_or_recovery() {
        let mut status = SelectionStatus::default();
        assert!(status.update(None).is_none());
        for reason in [UNAVAILABLE, ACCESSIBILITY] {
            let notice = status.update(Some(reason)).unwrap();
            assert!(status.update(Some(reason)).is_none());
            assert_eq!(status.message, Some(reason));
            let recovered = status.update(None).unwrap();
            assert!(recovered.revision > notice.revision);
            assert!(recovered.message.is_none());
        }
    }

    #[test]
    fn macos_copy_requires_text_from_the_allowed_window() {
        let reader = source(1);
        let observe = |window, selection| {
            macos_copy(
                &reader,
                Some(source(window)),
                || Some("copy".into()),
                || selection,
            )
        };
        assert_eq!(observe(1, Ok("copy".into())).as_deref(), Some("copy"));
        assert_eq!(observe(2, Ok("copy".into())), None);
        for selection in [
            Ok("unrelated".into()),
            Err(ReadError::Blocked),
            Err(ReadError::Unsupported),
            Err(ReadError::Empty),
        ] {
            assert_eq!(observe(1, selection), None);
        }
    }

    #[test]
    fn macos_copy_skips_pasteboard_text_when_no_source_can_be_verified() {
        let reader = source(1);
        let mut reads = 0;
        for (foreground, selection) in [
            (None, Ok("A".into())),
            (Some(source(2)), Ok("A".into())),
            (Some(source(1)), Err(ReadError::Blocked)),
            (Some(source(1)), Err(ReadError::Unsupported)),
            (Some(source(1)), Err(ReadError::Empty)),
        ] {
            let result = macos_copy(
                &reader,
                foreground,
                || {
                    reads += 1;
                    Some("background".into())
                },
                || selection,
            );
            assert_eq!(result, None);
        }
        assert_eq!(reads, 0);
    }

    #[test]
    fn a_held_button_does_not_repeat_or_resume_a_cancelled_selection() {
        let up = Buttons::default();
        let held = Buttons {
            primary: true,
            ..up
        };
        let mut buttons = up;
        assert_eq!(buttons.update(held), Edge::Press);
        assert_eq!(buttons.update(held), Edge::None);
        assert_eq!(buttons.update(up), Edge::Release);
        assert_eq!(buttons.update(up), Edge::None);
        assert_eq!(buttons.update(held), Edge::Press);
        assert_eq!(
            buttons.update(Buttons {
                other: true,
                ..held
            }),
            Edge::Cancel
        );
        assert_eq!(buttons.update(held), Edge::None);
        assert_eq!(
            buttons.update(Buttons {
                escape: true,
                ..held
            }),
            Edge::Escape
        );
        assert_eq!(buttons.update(held), Edge::None);
    }

    #[test]
    fn release_waits_for_late_native_text_without_retrying_a_cancellation() {
        use std::cell::Cell;
        for delay in [1000, 2000] {
            let elapsed = Cell::new(Duration::ZERO);
            let mut samples = Vec::new();
            let result = stable_selection(
                Duration::from_millis(delay),
                |step| {
                    elapsed.set(elapsed.get() + step);
                    true
                },
                || {
                    samples.push(elapsed.get().as_millis());
                    if elapsed.get() < Duration::from_millis(200) {
                        Err(ReadError::Empty)
                    } else {
                        Ok("late".into())
                    }
                },
            );
            assert_eq!(result.as_deref(), Ok("late"), "samples {samples:?}");
            assert_eq!(elapsed.get(), Duration::from_millis(delay));
        }
        for unavailable in [ReadError::Empty, ReadError::Unsupported] {
            let mut waits = Duration::ZERO;
            let result = stable_selection(
                Duration::from_secs(1),
                |step| {
                    waits += step;
                    true
                },
                || Err(unavailable),
            );
            assert_eq!(result, Err(unavailable));
            assert_eq!(waits, Duration::from_secs(1));
        }
        let mut checks = [true, true, true, false].into_iter();
        assert_eq!(
            stable_selection(
                Duration::from_secs(1),
                |_| checks.next().unwrap(),
                || Err(ReadError::Empty)
            ),
            Err(ReadError::Blocked)
        );
    }

    #[test]
    fn release_retries_only_before_a_selection_and_observes_debounce() {
        use ReadError::*;
        let mut samples = [
            Err(Empty),
            Err(Unsupported),
            Ok("word".into()),
            Ok("word".into()),
        ]
        .into_iter();
        let mut waits = Vec::new();
        let result = stable_selection(
            Duration::from_millis(300),
            |duration| {
                waits.push(duration);
                true
            },
            || samples.next().unwrap(),
        );
        assert_eq!(result.unwrap(), "word");
        assert_eq!(
            waits.into_iter().sum::<Duration>(),
            Duration::from_millis(300)
        );
        for stale in [Err(Empty), Err(Blocked), Ok("changed".into())] {
            let mut samples = [Ok("word".into()), stale].into_iter();
            assert!(
                stable_selection(Duration::ZERO, |_| true, || samples.next().unwrap()).is_err()
            );
        }
        let mut reads = 0;
        assert_eq!(
            stable_selection(
                Duration::ZERO,
                |_| true,
                || {
                    reads += 1;
                    Err(Blocked)
                }
            ),
            Err(Blocked)
        );
        assert_eq!(reads, 1);
        let mut checks = [true, false].into_iter();
        assert_eq!(
            stable_selection(
                Duration::ZERO,
                |_| checks.next().unwrap(),
                || Ok("word".into())
            ),
            Err(Blocked)
        );
    }

    #[test]
    fn delayed_a_cannot_replace_b_or_expire_its_token() {
        let state = SelectionState::default();
        let a = state
            .reserve(0, source(1), 0, Channel::Selection, "a", None)
            .unwrap();
        assert!(state.expire(a, false).is_some());
        let b = state
            .reserve(a + 1, source(1), 0, Channel::Selection, "b", None)
            .unwrap();
        assert!(state
            .reserve(a, source(1), 0, Channel::Selection, "late", None)
            .is_none());
        assert!(state.expire(a, false).is_none());
        assert!(state.snapshot(a).is_none());
        assert_eq!(state.snapshot(b).unwrap().fingerprint, fingerprint("b"));
    }
    #[test]
    fn icon_can_be_accepted_once_and_does_not_block_independent_copy() {
        for channel in [Channel::Copy, Channel::Selection] {
            let state = SelectionState::default();
            let icon = state
                .reserve(0, source(1), 3, Channel::Icon, "same", None)
                .unwrap();
            let t = state
                .reserve(icon, source(1), 3, channel, "same", None)
                .unwrap();
            assert!(state.snapshot(icon).is_none());
            assert!(state
                .reserve(t, source(1), 3, Channel::Copy, "same", None)
                .is_none());
            assert!(state
                .reserve(t, source(2), 3, Channel::Copy, "same", None)
                .is_some());
        }
    }
    #[test]
    fn cancelling_a_pending_icon_only_expires_the_offer() {
        let state = SelectionState::default();
        let result = state
            .reserve(0, source(1), 0, Channel::Selection, "old", None)
            .unwrap();
        assert!(state.set_pin(result, true));
        let expired = state.expire(result, false).unwrap();
        assert!(expired.result.is_none());
        let icon = state
            .reserve(result + 1, source(2), 0, Channel::Icon, "new", None)
            .unwrap();
        assert!(state.pinned_result(result));
        assert!(!state.pinned_result(icon));
        assert!(!state.set_pin(icon, true));
        let expired = state.expire(icon, false).unwrap();
        assert_eq!(expired.icon.unwrap().token, icon);
        assert!(expired.result.is_none());
        assert!(state.snapshot(icon).is_none());
        assert!(state.snapshot(result).is_some());
        assert!(state.set_pin(result, false));
        assert!(state.expire(result, false).unwrap().result.is_some());
        assert!(state.snapshot(result).is_none());
    }

    #[test]
    fn pinned_retry_cannot_outlive_accessibility_permission() {
        assert!(task_source_allowed(true, true, || false));
        assert!(!task_source_allowed(false, true, || false));
        assert!(task_source_allowed(false, true, || true));
        for pinned in [true, false] {
            assert!(!task_source_allowed(pinned, false, || {
                panic!("must not query selection source after revocation")
            }));
        }
    }

    #[test]
    fn a_pinned_result_passes_its_position_lock_to_the_next_translation_only() {
        for channel in [Channel::Copy, Channel::Selection] {
            let state = SelectionState::default();
            let first = state
                .reserve(0, source(1), 0, Channel::Selection, "old", None)
                .unwrap();
            assert!(state.set_pin(first, true));
            let icon = state
                .reserve(first, source(2), 0, Channel::Icon, "next", None)
                .unwrap();
            let next = state
                .reserve(icon, source(2), 0, channel, "next", None)
                .unwrap();
            assert!(state.snapshot(first).is_none());
            assert!(state.snapshot(icon).is_none());
            assert!(!state.set_pin(first, false));
            assert!(state.expire(icon, false).is_none());
            assert!(state.pinned_result(next));
            let proposal = state
                .reserve(next, source(2), 0, Channel::Icon, "third", None)
                .unwrap();
            let escape = state.expire(proposal, true).unwrap();
            assert_eq!(escape.result.unwrap().token, next);
            assert_eq!(escape.icon.unwrap().token, proposal);
            let following = state
                .reserve(proposal + 1, source(1), 0, channel, "following", None)
                .unwrap();
            assert!(!state.pinned_result(following));
        }
    }

    #[test]
    fn a_pending_copy_can_only_consume_its_own_icon() {
        let state = SelectionState::default();
        let token = state
            .reserve(0, source(1), 1, Channel::Icon, "same", None)
            .unwrap();
        assert_eq!(state.copy_generation(0, &source(1), 1, "same"), token);
        assert_eq!(state.copy_generation(0, &source(2), 1, "same"), 0);
        assert_eq!(state.copy_generation(0, &source(1), 2, "same"), 0);
        assert_eq!(state.copy_generation(0, &source(1), 1, "different"), 0);
        state.expire(token, false);
        assert_eq!(state.copy_generation(0, &source(1), 1, "same"), 0);
    }
    #[test]
    fn settings_pause_and_self_override_all_channels() {
        let mut c = AppConfig::default();
        c.desktop.selection = "off".into();
        c.aura_mode_enabled = true;
        c.desktop.rules.insert(
            "reader".into(),
            desktop::Rule {
                trigger: "icon".into(),
                enabled: Some(true),
                ..Default::default()
            },
        );
        assert!(!allowed(&c, "reader", Channel::Icon));
        assert!(allowed(&c, "reader", Channel::Copy));
        c.aura_mode_enabled = false;
        c.desktop.selection = "instant".into();
        assert!(allowed(&c, "reader", Channel::Icon));
        assert!(!allowed(&c, "reader", Channel::Copy));
        c.aura_mode_enabled = true;
        c.desktop.default_on = false;
        for channel in [Channel::Selection, Channel::Icon, Channel::Copy] {
            assert!(!allowed(&c, "self", channel));
            assert!(!allowed(&c, "other", channel));
            assert!(allowed(&c, "reader", channel));
            c.desktop.paused_until = u64::MAX;
            assert!(!allowed(&c, "reader", channel));
            c.desktop.paused_until = 0;
        }
    }
    #[test]
    fn length_counts_unicode_and_sensitive_guard_precedes_delivery() {
        let mut c = AppConfig::default();
        c.desktop.limit = 2;
        assert!(safe_text(&c, "字🙂"));
        assert!(!safe_text(&c, "字🙂a"));
        assert!(!safe_text(&c, "  "));
        c.desktop.limit = 100;
        c.aura_guard_enabled = true;
        assert!(!safe_text(&c, "sk-synthetic"));
    }
    #[cfg(windows)]
    #[test]
    fn catalog_groups_versioned_entries_and_distinguishes_unrelated_installs() {
        let item = |path: &str, name: &str| {
            (
                Application {
                    id: path.into(),
                    name: name.into(),
                    icon: None,
                },
                "Publisher".into(),
            )
        };
        let primary = item(r"c:\reader\reader.exe", "Reader");
        let version = item(r"c:\reader\app-3.0.0\reader.exe", "Electron");
        for list in [
            vec![primary.clone(), version.clone()],
            vec![version, primary.clone()],
        ] {
            let apps = catalog(&desktop::Preferences::default(), list);
            assert_eq!(apps.len(), 1);
            assert_eq!(apps[0].name, "Reader");
            assert_eq!(apps[0].id, primary.0.id);
        }
        let apps = catalog(
            &desktop::Preferences::default(),
            vec![primary, item(r"d:\portable\reader.exe", "Reader")],
        );
        assert_eq!(apps.len(), 2);
        assert_ne!(apps[0].name, apps[1].name);
        assert!(apps.iter().all(|a| !a.name.contains('\\')));
    }

    #[test]
    fn catalog_merges_rules_and_disambiguates_publishers() {
        let item = |id: &str, p: &str| {
            (
                Application {
                    id: id.into(),
                    name: "Reader".into(),
                    icon: Some("data:image/png;base64,AA".into()),
                },
                p.into(),
            )
        };
        let rules = BTreeMap::from([(
            "one".into(),
            desktop::Rule {
                name: "Old".into(),
                ..Default::default()
            },
        )]);
        let apps = catalog(
            &desktop::Preferences {
                rules,
                ..Default::default()
            },
            vec![item("one", "A"), item("two", "B"), item("one", "A")],
        );
        assert_eq!(apps.len(), 2);
        assert_eq!(apps[0].name, "Reader · A");
        assert!(apps[0].icon.is_some());
        assert_eq!(apps[1].name, "Reader · B");
    }
    #[test]
    fn pinned_changes_fit_each_corner_and_keep_the_user_anchor() {
        for scale in [1., 1.25, 1.5, 2.] {
            for (start, extent, short, long) in [(-1920, 1920, 96., 390.), (40, 1080, 90., 420.)] {
                let min: f64 = short * scale;
                let end = start + extent as i32;
                for anchor in [start, end - min.ceil() as i32] {
                    for size in [short, long, short] {
                        let wanted = (size * scale).ceil();
                        let (pos, actual) = pinned_axis(anchor, start, extent, wanted, min);
                        assert_eq!(pos, anchor);
                        assert_eq!(actual, wanted.min((end - pos) as f64));
                        assert!(actual >= min);
                    }
                }
                let (pos, actual) = pinned_axis(end - 8, start, extent, long * scale, min);
                assert!(pos as f64 + actual <= end as f64 && actual >= min);
            }
        }
    }

    #[test]
    fn placement_flips_at_bottom_and_clamps_negative_monitor() {
        assert_eq!(place(30., 0., 500., 100., 10., true), 40.);
        assert_eq!(place(480., 0., 500., 100., 10., true), 370.);
        assert_eq!(place(-5., -800., 800., 300., 0., false), -300.);
        assert_eq!(place(-799., -800., 800., 300., 0., false), -800.);
    }
}
