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
        let _rich = LoadLibraryExW(w!("msftedit.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).unwrap();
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
