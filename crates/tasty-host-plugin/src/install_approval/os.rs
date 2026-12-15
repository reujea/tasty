//! Synchronous OS prompts. The caller presents the review and runs this off the UI thread.
//! No password, reusable token, or authorization handle leaves this module.
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
pub mod windows;
use super::{ApprovalReply, AuthResult, Request};

pub fn authorize(request: Request) -> ApprovalReply {
    let result = if request.packages().is_empty() {
        AuthResult::Failed("empty plugin approval request".into())
    } else {
        platform(&request)
    };
    request.finish(result)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn platform(request: &Request) -> AuthResult {
    if request.origin() == super::Origin::CliTerminal {
        return terminal();
    }
    #[cfg(target_os = "linux")]
    return linux::authorize();
    #[cfg(target_os = "macos")]
    return macos::authorize(request);
}

#[cfg(windows)]
fn platform(_: &Request) -> AuthResult {
    windows::authorize()
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn platform(_: &Request) -> AuthResult {
    AuthResult::Unavailable("no plugin authorization provider for this platform".into())
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn terminal() -> AuthResult {
    use std::io::IsTerminal;
    use std::os::unix::process::ExitStatusExt;
    if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
        return AuthResult::Unavailable("plugin approval needs an interactive terminal".into());
    }
    // With a command, -k ignores the existing timestamp without updating it.
    match std::process::Command::new("/usr/bin/sudo")
        .args(["-k", "--", "/usr/bin/true"])
        .status()
    {
        Ok(status) if status.success() => AuthResult::Approved,
        Ok(status) if status.signal() == Some(libc::SIGINT) => AuthResult::Cancelled,
        Ok(status) => AuthResult::Failed(format!("sudo: {status}")),
        Err(error) => AuthResult::Unavailable(format!("sudo: {error}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_empty_batch_never_launches_an_os_prompt() {
        use crate::install_approval::{Operation, Origin};
        let request = Request::new(Operation::Install, Origin::Host, Default::default());
        assert!(matches!(
            request.accept(authorize(request.clone())),
            Some(AuthResult::Failed(_))
        ));
    }
}
