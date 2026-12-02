//! Keep ownership of descendants through root exit and output draining.
use std::io;
use std::process::ExitStatus;
use tokio::process::Child;

pub(super) struct OwnedProcess {
    #[cfg(unix)]
    group: Option<i32>,
    #[cfg(windows)]
    job: std::os::windows::io::OwnedHandle,
}

impl OwnedProcess {
    #[cfg(unix)]
    pub(super) fn attach(
        child: &Child,
        _deadline: Option<tokio::time::Instant>,
    ) -> io::Result<Self> {
        let pid = child
            .id()
            .and_then(|p| i32::try_from(p).ok())
            .ok_or_else(|| io::Error::other("missing owned child PID"))?;
        Ok(Self { group: Some(pid) })
    }

    #[cfg(windows)]
    pub(super) fn attach(
        child: &Child,
        deadline: Option<tokio::time::Instant>,
    ) -> io::Result<Self> {
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        };
        use windows::Win32::System::Threading::{
            OpenProcess, PROCESS_SET_QUOTA, PROCESS_TERMINATE,
        };
        let pid = child
            .id()
            .ok_or_else(|| io::Error::other("missing owned child PID"))?;
        // SAFETY: handles are returned by the OS and transferred once to OwnedHandle.
        // The child starts suspended, so no code/descendant can escape enrollment.
        unsafe {
            let handle = CreateJobObjectW(None, None).map_err(io::Error::other)?;
            let job = OwnedHandle::from_raw_handle(handle.0);
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                HANDLE(job.as_raw_handle()),
                JobObjectExtendedLimitInformation,
                &limits as *const _ as *const std::ffi::c_void,
                std::mem::size_of_val(&limits) as u32,
            )
            .map_err(io::Error::other)?;
            let process = OwnedHandle::from_raw_handle(
                OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, false, pid)
                    .map_err(io::Error::other)?
                    .0,
            );
            AssignProcessToJobObject(HANDLE(job.as_raw_handle()), HANDLE(process.as_raw_handle()))
                .map_err(io::Error::other)?;
            let owned = Self { job };
            if deadline.is_some_and(|limit| tokio::time::Instant::now() >= limit) {
                // Closing the owned Job Object terminates the suspended root;
                // user code has not been resumed.
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "execution deadline elapsed before process resume",
                ));
            }
            resume_primary(pid)?;
            Ok(owned)
        }
    }

    #[cfg(windows)]
    pub(super) async fn wait_root(&mut self, child: &mut Child) -> io::Result<Option<ExitStatus>> {
        child.wait().await.map(Some)
    }

    #[cfg(unix)]
    pub(super) async fn wait_root(&mut self, _child: &mut Child) -> io::Result<Option<ExitStatus>> {
        let pid = self
            .group
            .ok_or_else(|| io::Error::other("process group no longer owned"))?;
        loop {
            // SAFETY: siginfo_t is a C POD output buffer. WNOWAIT observes root
            // exit without reaping, reserving its PID/group until capture ends.
            let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
            let result = unsafe {
                libc::waitid(
                    libc::P_PID,
                    pid as libc::id_t,
                    &mut info,
                    libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
                )
            };
            if result < 0 {
                let error = io::Error::last_os_error();
                if error.raw_os_error() == Some(libc::ECHILD) {
                    self.group = None;
                }
                if error.kind() != io::ErrorKind::Interrupted {
                    return Err(error);
                }
            } else if info.si_signo != 0 {
                return Ok(None);
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
    }

    pub(super) fn stop(&mut self) -> io::Result<()> {
        #[cfg(unix)]
        {
            if let Some(pid) = self.group.take() {
                // SAFETY: root has not been reaped; its owned group cannot have
                // been recycled. Disarm before the final wait can release PID.
                if unsafe { libc::kill(-pid, libc::SIGKILL) } < 0 {
                    let e = io::Error::last_os_error();
                    if e.raw_os_error() != Some(libc::ESRCH) {
                        return Err(e);
                    }
                }
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            // SAFETY: this owned job contains only the suspended-then-admitted
            // command tree. It remains valid after the root process exits.
            unsafe {
                windows::Win32::System::JobObjects::TerminateJobObject(
                    windows::Win32::Foundation::HANDLE(self.job.as_raw_handle()),
                    1,
                )
            }
            .map_err(io::Error::other)?;
        }
        Ok(())
    }
}

#[cfg(unix)]
impl Drop for OwnedProcess {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

#[cfg(windows)]
fn resume_primary(pid: u32) -> io::Result<()> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows::Win32::System::Threading::{OpenThread, ResumeThread, THREAD_SUSPEND_RESUME};
    // SAFETY: the snapshot/threads are owned handles; only the new child's
    // primary thread exists before its first instruction is resumed.
    unsafe {
        let snapshot = OwnedHandle::from_raw_handle(
            CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0)
                .map_err(io::Error::other)?
                .0,
        );
        let mut entry = THREADENTRY32 {
            dwSize: std::mem::size_of::<THREADENTRY32>() as u32,
            ..Default::default()
        };
        Thread32First(HANDLE(snapshot.as_raw_handle()), &mut entry).map_err(io::Error::other)?;
        loop {
            if entry.th32OwnerProcessID == pid {
                let thread = OwnedHandle::from_raw_handle(
                    OpenThread(THREAD_SUSPEND_RESUME, false, entry.th32ThreadID)
                        .map_err(io::Error::other)?
                        .0,
                );
                if ResumeThread(HANDLE(thread.as_raw_handle())) == u32::MAX {
                    return Err(io::Error::last_os_error());
                }
                return Ok(());
            }
            if Thread32Next(HANDLE(snapshot.as_raw_handle()), &mut entry).is_err() {
                return Err(io::Error::other("suspended child primary thread not found"));
            }
        }
    }
}

#[cfg(all(test, windows))]
mod deadline_tests {
    use super::*;
    use std::process::Stdio;
    use windows::Win32::System::Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED};

    #[tokio::test]
    async fn expired_enrollment_does_not_resume_a_suspended_process() {
        let root = tempfile::tempdir().unwrap();
        let marker = root.path().join("must-not-resume");
        let python = crate::clirun::resolve("python").unwrap();
        let mut command = tokio::process::Command::new(python);
        command
            .args([
                "-c",
                &format!(
                    "from pathlib import Path;Path({:?}).write_text('ran')",
                    marker.display().to_string()
                ),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .creation_flags(CREATE_NO_WINDOW.0 | CREATE_SUSPENDED.0);
        let mut child = command.spawn().unwrap();
        let error = match OwnedProcess::attach(&child, Some(tokio::time::Instant::now())) {
            Err(error) => Some(error),
            Ok(mut owned) => {
                owned.stop().unwrap();
                None
            }
        };
        let reaped = tokio::time::timeout(std::time::Duration::from_secs(2), child.wait()).await;
        if reaped.is_err() {
            child.kill().await.unwrap();
        }
        assert!(reaped.is_ok(), "expired suspended root must be reaped");
        assert_eq!(error.map(|e| e.kind()), Some(io::ErrorKind::TimedOut));
        assert!(
            !marker.exists(),
            "expired enrollment must not execute user code"
        );
    }
}
