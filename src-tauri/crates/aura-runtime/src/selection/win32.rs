//! Win32 UI Automation and guarded native edit reads. No shell or configuration.
#![deny(unsafe_op_in_unsafe_fn)]

use super::{CursorAnchor, ReadError, Selection, Source};
use std::time::{Duration, Instant};
use windows::{
    core::{BOOL, PWSTR},
    Win32::{
        Foundation::{CloseHandle, HANDLE, HWND, LPARAM, POINT, WPARAM},
        System::{Com::*, Threading::*},
        UI::{
            Accessibility::*,
            Controls::{EM_GETLINE, EM_GETPASSWORDCHAR, EM_GETSEL, EM_LINEFROMCHAR, EM_LINEINDEX},
            Input::{Ime::*, KeyboardAndMouse::*},
            WindowsAndMessaging::*,
        },
    },
};

pub(crate) fn packaged_core(frame: HWND, host: u32) -> Option<u32> {
    use windows::Win32::Storage::Packaging::Appx::GetPackageFamilyName;
    unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> BOOL {
        // SAFETY: EnumChildWindows calls this synchronously with the live
        // vector supplied below. No reference escapes this callback.
        unsafe {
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

pub(crate) fn elevated(process: HANDLE) -> Result<bool, ReadError> {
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

pub(crate) fn elevation_boundary(pid: u32) -> Result<(), ReadError> {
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

pub(crate) fn identify(w: HWND) -> Option<Source> {
    identify_checked(w).ok()
}
pub fn explicit_source() -> Result<Source, ReadError> {
    identify_checked(unsafe { GetForegroundWindow() })
}
pub(crate) fn identify_checked(w: HWND) -> Result<Source, ReadError> {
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
            let len =
                windows::Win32::System::SystemInformation::GetSystemDirectoryW(Some(&mut system))
                    as usize;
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
pub(crate) fn query_process_path(pid: u32) -> Result<String, ReadError> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)?;
        let mut buf = [0u16; 2048];
        let mut len = buf.len() as u32;
        let ok =
            QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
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

pub(crate) struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}
pub(crate) fn apartment(mode: COINIT) -> Option<Apartment> {
    unsafe {
        CoInitializeEx(None, mode).ok().ok()?;
    }
    Some(Apartment)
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
pub(crate) fn automation() -> windows::core::Result<IUIAutomation2> {
    unsafe {
        let client: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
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
pub(crate) fn pattern_error(error: windows::core::Error) -> ReadError {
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

fn text_pattern(el: &IUIAutomationElement) -> Result<Option<IUIAutomationTextPattern>, ReadError> {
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

pub(crate) fn in_window(s: &Source, hwnd: HWND) -> bool {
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
pub(crate) unsafe fn message(hwnd: HWND, msg: u32, w: usize, l: isize) -> Result<usize, ReadError> {
    let mut result = 0;
    // SAFETY: callers supply the matching system edit message and valid
    // buffers for the duration of this bounded, synchronous send.
    if unsafe {
        SendMessageTimeoutW(
            hwnd,
            msg,
            WPARAM(w),
            LPARAM(l),
            SMTO_BLOCK | SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT,
            100,
            Some(&mut result),
        )
        .0
    } == 0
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
        if style == 0 || style & ES_PASSWORD != 0 || message(hwnd, EM_GETPASSWORDCHAR, 0, 0)? != 0 {
            return Err(ReadError::Blocked);
        }
        Ok(IsWindowUnicode(hwnd).as_bool())
    }
}

pub(crate) fn edit_span(hwnd: HWND) -> Result<(usize, usize), ReadError> {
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

pub(crate) fn decode(raw: &[u16], limit: usize) -> Selection {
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
pub(crate) fn edit_selection(hwnd: HWND, limit: usize) -> Selection {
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
pub(crate) struct Focus<'a> {
    pub(crate) source: &'a Source,
    pub(crate) hwnd: HWND,
    pub(crate) pid: u32,
    pub(crate) edit: bool,
    pub(crate) element: IUIAutomationElement,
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

    pub(crate) fn check(&self, el: &IUIAutomationElement) -> Result<(), ReadError> {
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

    pub(crate) fn pattern(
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

    pub(crate) fn read(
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

    pub(crate) fn range_text(&self, pattern: &IUIAutomationTextPattern, limit: usize) -> Selection {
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
    let text = focus.read(&client, limit, anchor);
    let after = Focus::capture(&client, s)?;
    if after.hwnd != focus.hwnd
        || !unsafe { client.CompareElements(&focus.element, &after.element)? }.as_bool()
    {
        return Err(ReadError::Blocked);
    }
    text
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
        windows::Win32::System::DataExchange::GetClipboardOwner()
            .ok()
            .and_then(identify)
            .is_some_and(|owner| owner.id == s.id)
    }
}

pub fn sta() -> Option<impl Drop> {
    apartment(COINIT_APARTMENTTHREADED)
}
pub fn visible_apps() -> Vec<String> {
    use std::collections::BTreeSet;
    unsafe extern "system" fn visit(hwnd: HWND, ptr: LPARAM) -> BOOL {
        // SAFETY: EnumWindows calls synchronously with our live set.
        unsafe {
            if IsWindowVisible(hwnd).as_bool() && GetWindowTextLengthW(hwnd) > 0 {
                if let Some(s) = identify(hwnd) {
                    (*(ptr.0 as *mut BTreeSet<String>)).insert(s.id);
                }
            }
            BOOL(1)
        }
    }
    let mut ids = BTreeSet::<String>::new();
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM(&mut ids as *mut _ as isize));
    }
    ids.into_iter().collect()
}
#[cfg(feature = "test-support")]
pub(crate) fn fixture_selection(sample: &str) -> String {
    use windows::{
        core::{w, HSTRING},
        Win32::UI::Controls::EM_SETSEL,
    };
    // SAFETY: never shown, focused or attached to a user window; this thread
    // exclusively owns the control and disposes it before returning.
    unsafe {
        let content = HSTRING::from(format!("skip{sample}tail"));
        let h = CreateWindowExW(
            WS_EX_NOACTIVATE,
            w!("Edit"),
            &content,
            WS_POPUP,
            0,
            0,
            500,
            40,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        SendMessageW(
            h,
            EM_SETSEL,
            Some(WPARAM(4)),
            Some(LPARAM((4 + sample.encode_utf16().count()) as isize)),
        );
        let text = edit_selection(h, 2000);
        DestroyWindow(h).unwrap();
        text.unwrap()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        config,
        selection::{hotkey_input, read_notice, ELEVATED},
    };
    use std::io::{BufRead, BufReader, Write};
    use std::path::Path;
    use std::process::{Command, Stdio};
    use windows::{
        core::{w, PWSTR},
        Win32::{
            Foundation::{CloseHandle, WPARAM},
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
            // SAFETY: the fixture owns the tuple throughout EnumWindows.
            unsafe {
                let (child, handles) = &mut *(ptr.0 as *mut (u32, Vec<HWND>));
                let mut pid = 0;
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                if pid == *child && !IsWindowVisible(hwnd).as_bool() {
                    handles.push(hwnd);
                }
                BOOL(1)
            }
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
                "selection::win32::tests::cross_process_edit_rich_edit_and_passwords",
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
