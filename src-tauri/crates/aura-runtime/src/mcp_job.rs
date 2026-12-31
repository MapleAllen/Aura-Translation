//! Own a Windows process tree for exactly one MCP stdio session.
//! Spawn suspended so even a fast wrapper cannot start an untracked worker.
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use tokio::process::{Child, Command};
use windows::Win32::{
    Foundation::HANDLE,
    System::{Diagnostics::ToolHelp::*, JobObjects::*, Threading::*},
};

pub(super) fn spawn(command: &mut Command) -> Result<(Child, OwnedHandle), String> {
    let guard = unsafe {
        let job = CreateJobObjectW(None, None).map_err(job_error)?;
        let guard = OwnedHandle::from_raw_handle(job.0);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            std::ptr::from_ref(&limits).cast(),
            std::mem::size_of_val(&limits) as u32,
        )
        .map_err(job_error)?;
        guard
    };
    let mut child = command
        .creation_flags((CREATE_NO_WINDOW | CREATE_SUSPENDED).0)
        .spawn()
        .map_err(|_| "无法启动已确认的 MCP 程序")?;
    if assign_and_resume(&child, &guard).is_err() {
        // An outer job can forbid nested jobs. Never run the tool outside the guard.
        let _ = child.start_kill();
        return Err(job_error(()));
    }
    Ok((child, guard))
}

fn job_error<T>(_: T) -> String {
    crate::diagnostics::record(crate::diagnostics::Code::McpJob);
    "无法为 MCP 程序建立进程组，已停止启动。请检查 Windows 运行策略。".into()
}

fn assign_and_resume(child: &Child, job: &OwnedHandle) -> Result<(), ()> {
    let process = HANDLE(child.raw_handle().ok_or(())?);
    let pid = child.id().ok_or(())?;
    unsafe {
        AssignProcessToJobObject(HANDLE(job.as_raw_handle()), process).map_err(|_| ())?;
        // Tokio retains the process handle but not the initial thread handle.
        // Resolve the suspended child's thread and check its owner again after opening.
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0).map_err(|_| ())?;
        let _snapshot = OwnedHandle::from_raw_handle(snapshot.0);
        let mut entry = THREADENTRY32 {
            dwSize: std::mem::size_of::<THREADENTRY32>() as u32,
            ..Default::default()
        };
        Thread32First(snapshot, &mut entry).map_err(|_| ())?;
        let mut initial = None;
        loop {
            if entry.th32OwnerProcessID == pid && initial.replace(entry.th32ThreadID).is_some() {
                return Err(());
            }
            if Thread32Next(snapshot, &mut entry).is_err() {
                break;
            }
        }
        let thread = OpenThread(
            THREAD_SUSPEND_RESUME | THREAD_QUERY_LIMITED_INFORMATION,
            false,
            initial.ok_or(())?,
        )
        .map_err(|_| ())?;
        let _thread = OwnedHandle::from_raw_handle(thread.0);
        if GetProcessIdOfThread(thread) != pid || ResumeThread(thread) != 1 {
            return Err(());
        }
        Ok(())
    }
}
