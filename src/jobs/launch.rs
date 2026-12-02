//! Start a hidden worker without retaining the submit client's transport handles.
use crate::config::Config;
use std::ffi::OsString;

pub(super) fn worker(cfg: &Config, job_id: &str) -> std::io::Result<()> {
    let executable = std::env::current_exe()?;
    let args = [
        OsString::from("job-worker"),
        OsString::from("--job-id"),
        OsString::from(job_id),
        OsString::from("--home"),
        cfg.home.as_os_str().to_owned(),
        OsString::from("--runs-dir"),
        cfg.runs_dir.as_os_str().to_owned(),
    ];
    spawn(&executable, &args)
}

#[cfg(not(windows))]
fn spawn(executable: &std::path::Path, args: &[OsString]) -> std::io::Result<()> {
    use std::process::{Command, Stdio};
    let mut command = Command::new(executable);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command.spawn().map(|_| ())
}

#[cfg(windows)]
fn spawn(executable: &std::path::Path, args: &[OsString]) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use windows::Win32::System::Threading::{
        CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DETACHED_PROCESS,
        PROCESS_INFORMATION, STARTUPINFOW,
    };
    use windows::core::{PCWSTR, PWSTR};
    let mut application: Vec<u16> = executable.as_os_str().encode_wide().collect();
    if application.contains(&0) {
        return Err(std::io::Error::other("worker executable contains NUL"));
    }
    application.push(0);
    let mut command_line = Vec::new();
    for arg in std::iter::once(executable.as_os_str()).chain(args.iter().map(OsString::as_os_str)) {
        if !command_line.is_empty() {
            command_line.push(b' ' as u16);
        }
        append_argument(&mut command_line, &arg.encode_wide().collect::<Vec<_>>())?;
    }
    command_line.push(0);
    if command_line.len() > 32_767 {
        return Err(std::io::Error::other(
            "worker command line exceeds Windows limit",
        ));
    }
    let startup = STARTUPINFOW {
        cb: std::mem::size_of::<STARTUPINFOW>() as u32,
        ..Default::default()
    };
    let mut process = PROCESS_INFORMATION::default();
    // SAFETY: application and mutable command line are terminated UTF-16 buffers
    // alive for this call. Null environment/cwd retain the caller's configuration.
    // Crucially bInheritHandles=false: null stdio alone does not stop unrelated
    // inheritable RPC/capture pipes from leaking into a detached worker. The
    // worker is noninteractive and writes its durable files, not parent stdio.
    unsafe {
        CreateProcessW(
            PCWSTR(application.as_ptr()),
            Some(PWSTR(command_line.as_mut_ptr())),
            None,
            None,
            false,
            CREATE_NO_WINDOW | DETACHED_PROCESS | CREATE_UNICODE_ENVIRONMENT,
            None,
            PCWSTR::null(),
            &startup,
            &mut process,
        )
        .map_err(std::io::Error::other)?;
        // SAFETY: successful CreateProcessW transfers two distinct valid handles.
        // Close our references without waiting for or terminating the worker.
        let _thread = OwnedHandle::from_raw_handle(process.hThread.0);
        let _process = OwnedHandle::from_raw_handle(process.hProcess.0);
    }
    Ok(())
}

/// Encode one literal UTF-16 argument using the Windows CRT backslash/quote rules.
/// This is executable argv encoding, never shell/display quoting.
#[cfg(any(windows, test))]
fn append_argument(output: &mut Vec<u16>, argument: &[u16]) -> std::io::Result<()> {
    if argument.contains(&0) {
        return Err(std::io::Error::other("worker argument contains NUL"));
    }
    output.push(b'"' as u16);
    let mut slashes = 0;
    for &unit in argument {
        if unit == b'\\' as u16 {
            slashes += 1;
            continue;
        }
        let count = if unit == b'"' as u16 {
            slashes * 2 + 1
        } else {
            slashes
        };
        output.extend(std::iter::repeat_n(b'\\' as u16, count));
        output.push(unit);
        slashes = 0;
    }
    output.extend(std::iter::repeat_n(b'\\' as u16, slashes * 2));
    output.push(b'"' as u16);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn encodes_empty_quotes_spaces_and_trailing_backslashes_without_shell_syntax() {
        for (input, expected) in [
            ("", "\"\""),
            ("a b", "\"a b\""),
            ("a\"b", "\"a\\\"b\""),
            ("a\\", "\"a\\\\\""),
        ] {
            let mut output = Vec::new();
            append_argument(&mut output, &input.encode_utf16().collect::<Vec<_>>()).unwrap();
            assert_eq!(String::from_utf16(&output).unwrap(), expected);
        }
        assert!(append_argument(&mut Vec::new(), &[0]).is_err());
    }
}
