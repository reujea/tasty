//! UAC runs a fixed no-op mode of this executable. Only the caller touches plugin files.
use super::AuthResult;
use std::os::windows::ffi::OsStrExt;
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_CANCELLED, GetLastError, WAIT_OBJECT_0},
    System::{
        Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
        Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject},
    },
    UI::Shell::{
        SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
        ShellExecuteExW,
    },
};
const ARG: &str = "--tasty-plugin-approval-probe";
const SUCCESS: u8 = 73;

/// Called before logging, settings, app initialization or command parsing.
pub fn probe_exit() -> Option<std::process::ExitCode> {
    let mut args = std::env::args_os().skip(1);
    (args.next().as_deref() == Some(std::ffi::OsStr::new(ARG)) && args.next().is_none())
        .then_some(std::process::ExitCode::from(SUCCESS))
}

pub(super) fn authorize() -> AuthResult {
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(error) => return AuthResult::Unavailable(error.to_string()),
    };
    let file: Vec<_> = exe.as_os_str().encode_wide().chain([0]).collect();
    let params: Vec<_> = ARG.encode_utf16().chain([0]).collect();
    // SAFETY: the reserved pointer is null. Only successful initializations are balanced.
    let hr = unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
    if hr < 0 {
        return AuthResult::Unavailable(format!("COM initialization failed: {hr}"));
    }
    // SAFETY: zero is valid for each optional field. The required pointers live through the call.
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOASYNC | SEE_MASK_NOCLOSEPROCESS | SEE_MASK_FLAG_NO_UI;
    info.lpVerb = windows_sys::core::w!("runas");
    info.lpFile = file.as_ptr();
    info.lpParameters = params.as_ptr();
    // SAFETY: the struct is initialized and the call completes before its strings are dropped.
    let result = if unsafe { ShellExecuteExW(&mut info) } == 0 {
        // SAFETY: read this thread's error immediately after the failed call.
        match unsafe { GetLastError() } {
            ERROR_CANCELLED => AuthResult::Cancelled,
            code => AuthResult::Unavailable(format!("runas: {code}")),
        }
    } else if info.hProcess.is_null() {
        AuthResult::Failed("missing UAC process handle".into())
    } else {
        let mut exit = 0;
        // SAFETY: the shell returned a non-null process handle owned by this call.
        let waited = unsafe { WaitForSingleObject(info.hProcess, INFINITE) };
        // SAFETY: the handle is still open and exit is writable.
        let finished =
            waited == WAIT_OBJECT_0 && unsafe { GetExitCodeProcess(info.hProcess, &mut exit) } != 0;
        // SAFETY: release the handle once after the last query.
        unsafe { CloseHandle(info.hProcess) };
        if finished && exit == u32::from(SUCCESS) {
            AuthResult::Approved
        } else {
            AuthResult::Failed("UAC probe did not complete successfully".into())
        }
    };
    // SAFETY: this thread completed CoInitializeEx successfully above.
    unsafe { CoUninitialize() };
    result
}
