//! Shared file operations. Callers choose a schema and transaction boundary;
//! all writes use a fresh sibling, flush it, and check before replacement.
use serde::{de::DeserializeOwned, Serialize};
use std::{
    fs,
    io::{self, BufWriter, ErrorKind, Write},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

pub(crate) fn read_json<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    crate::scope::check(path)?;
    match fs::read(path) {
        Ok(data) => serde_json::from_slice(&data).map(Some).map_err(|err| {
            // Serde errors may contain literal values from the input.
            format!(
                "{} 解析失败（第 {} 行，第 {} 列）",
                path.display(),
                err.line(),
                err.column()
            )
        }),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(format!("{} 读取失败：{}", path.display(), err)),
    }
}

fn replace_file(
    from: &Path,
    to: &Path,
    mut validate: impl FnMut() -> io::Result<()>,
) -> io::Result<()> {
    // A scanner can briefly hold the destination without FILE_SHARE_DELETE.
    // Recheck preconditions after each delay; the file may have changed.
    validate()?;
    #[cfg(windows)]
    for delay in [10, 20, 40, 80] {
        match fs::rename(from, to) {
            Err(error) if matches!(error.raw_os_error(), Some(5 | 32 | 33)) => {
                std::thread::sleep(std::time::Duration::from_millis(delay));
                validate()?;
            }
            result => return result,
        }
    }
    fs::rename(from, to)
}

pub(crate) fn write_json(path: &Path, value: &impl Serialize) -> Result<(), String> {
    write_json_checked(path, value, || Ok(()))
}

pub(crate) fn write_json_checked(
    path: &Path,
    value: &impl Serialize,
    validate: impl FnMut() -> io::Result<()>,
) -> Result<(), String> {
    write_atomic(
        path,
        |file| Ok(serde_json::to_writer_pretty(file, value)?),
        validate,
    )
}

#[cfg(feature = "legacy")]
pub fn write_backup(path: &Path, bytes: &[u8]) -> Result<(), String> {
    write_atomic(path, |file| file.write_all(bytes), || Ok(()))
}

fn write_atomic(
    path: &Path,
    encode: impl FnOnce(&mut BufWriter<fs::File>) -> io::Result<()>,
    mut validate: impl FnMut() -> io::Result<()>,
) -> Result<(), String> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    crate::scope::check(path)?;
    let tmp = path.with_extension(format!(
        "json.{}.{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let failure = |e: io::Error| format!("{} 保存失败：{}", path.display(), e);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(failure)?;
    }
    // A competing writer must never truncate or remove another pending save.
    crate::scope::check(path)?;
    let file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(failure)?;
    let write = || -> io::Result<()> {
        let mut file = BufWriter::new(file);
        encode(&mut file)?;
        file.flush()?;
        file.get_ref().sync_all()?;
        drop(file);
        #[cfg(test)]
        crate::settings_commit_tests::before_replace(path)?;
        replace_file(&tmp, path, || {
            crate::scope::check(path).map_err(io::Error::other)?;
            validate()
        })
    };
    write().map_err(|e| {
        let _ = fs::remove_file(&tmp);
        failure(e)
    })
}
