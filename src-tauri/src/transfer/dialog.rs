//! Keep file selection in a native modal dialog. IPC callers cannot supply a
//! path. A dedicated STA also avoids changing an async worker's COM apartment.
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use windows::{
    core::{w, Result as WinResult},
    Win32::{
        Foundation::{ERROR_CANCELLED, HWND},
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
            COINIT_APARTMENTTHREADED,
        },
        UI::Shell::{
            Common::COMDLG_FILTERSPEC, FileOpenDialog, FileSaveDialog, IFileDialog,
            FOS_DONTADDTORECENT, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR,
            FOS_OVERWRITEPROMPT, SIGDN_FILESYSPATH,
        },
    },
};

const FAILURE: &str = "无法打开文件选择器。";

pub(super) async fn choose(
    window: &tauri::WebviewWindow,
    save: bool,
) -> Result<Option<PathBuf>, String> {
    let owner = window.hwnd().map_err(|_| FAILURE)?.0 as usize;
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("aura-transfer".into())
        .spawn(move || {
            let _ = tx.send(select(owner, save).map_err(|_| FAILURE.to_string()));
        })
        .map_err(|_| FAILURE)?;
    rx.await.map_err(|_| FAILURE)?
}

fn select(owner: usize, save: bool) -> WinResult<Option<PathBuf>> {
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { CoUninitialize() }
        }
    }
    // SAFETY: only the numeric owner handle crosses threads. The dialog and
    // its shell items are created, used and released before leaving this STA.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let _apartment = Apartment;
        let class = if save {
            &FileSaveDialog
        } else {
            &FileOpenDialog
        };
        let dialog: IFileDialog = CoCreateInstance(class, None, CLSCTX_INPROC_SERVER)?;
        let mode = if save {
            FOS_OVERWRITEPROMPT
        } else {
            FOS_FILEMUSTEXIST
        };
        dialog.SetOptions(
            dialog.GetOptions()?
                | FOS_DONTADDTORECENT
                | FOS_FORCEFILESYSTEM
                | FOS_NOCHANGEDIR
                | mode,
        )?;
        dialog.SetFileTypes(&[COMDLG_FILTERSPEC {
            pszName: w!("Aura Translation (*.json)"),
            pszSpec: w!("*.json"),
        }])?;
        dialog.SetDefaultExtension(w!("json"))?;
        if save {
            dialog.SetFileName(w!("Aura-profiles.json"))?;
        }
        if let Err(e) = dialog.Show(Some(HWND(owner as _))) {
            if e.code() == ERROR_CANCELLED.to_hresult() {
                return Ok(None);
            }
            return Err(e);
        }
        let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = PathBuf::from(std::ffi::OsString::from_wide(name.as_wide()));
        CoTaskMemFree(Some(name.0.cast()));
        Ok(Some(path))
    }
}
