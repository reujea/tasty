//! Ask polkit about this process. No elevated command is launched.
use super::AuthResult;
use std::process::{Command, Stdio};

fn start_ticks(stat: &str) -> Option<u64> {
    // Field 2 (comm) may contain spaces and right parentheses. Field 22 is starttime.
    stat.rsplit_once(')')?
        .1
        .split_ascii_whitespace()
        .nth(19)?
        .parse()
        .ok()
}

fn subject() -> Option<String> {
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    // SAFETY: getuid reads the real UID of this process without pointers or preconditions.
    let uid = unsafe { libc::getuid() };
    Some(format!(
        "{},{},{}",
        std::process::id(),
        start_ticks(&stat)?,
        uid
    ))
}

fn outcome(code: Option<i32>) -> AuthResult {
    match code {
        Some(0) => AuthResult::Approved,
        Some(2) => AuthResult::Unavailable("polkit authentication agent unavailable".into()),
        Some(3) => AuthResult::Cancelled,
        Some(code) => AuthResult::Failed(format!("pkcheck exited with {code}")),
        None => AuthResult::Failed("pkcheck terminated".into()),
    }
}

fn reported_outcome(code: Option<i32>, stderr: &[u8]) -> AuthResult {
    // This pkcheck also uses 126 when it cannot obtain a system bus authority.
    // Keep unrelated invocation errors distinct and never expose raw diagnostics.
    if matches!(code, Some(126 | 127)) && stderr.starts_with(b"Error getting authority:") {
        return AuthResult::Unavailable("polkit service unavailable".into());
    }
    outcome(code)
}

pub(super) fn authorize() -> AuthResult {
    let Some(process) = subject() else {
        return AuthResult::Unavailable("cannot identify the process for polkit".into());
    };
    let result = Command::new("/usr/bin/pkcheck")
        .args([
            "--action-id",
            "org.freedesktop.policykit.exec",
            "--process",
            &process,
            "--allow-user-interaction",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .env("LC_ALL", "C")
        .stderr(Stdio::piped())
        .output();
    match result {
        Ok(output) => reported_outcome(output.status.code(), &output.stderr),
        Err(error) => AuthResult::Unavailable(format!("pkcheck: {error}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn uses_real_process_identity_even_with_punctuation_in_the_command_name() {
        let fields = (4..=23)
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join(" ");
        assert_eq!(
            start_ticks(&format!("123 (odd ) name) S {fields}")),
            Some(22)
        );
        assert_eq!(start_ticks("123 (bad) S 1 2"), None);
        let process = subject().unwrap();
        assert!(process.starts_with(&format!("{},", std::process::id())));
        assert_eq!(process.split(',').count(), 3);
    }
    #[test]
    fn polkit_distinguishes_denial_unavailability_and_dismissal() {
        assert!(matches!(
            reported_outcome(Some(126), b"Error getting authority: missing bus"),
            AuthResult::Unavailable(_)
        ));
        assert!(matches!(
            reported_outcome(Some(126), b"unknown flag"),
            AuthResult::Failed(_)
        ));
        assert_eq!(outcome(Some(0)), AuthResult::Approved);
        assert!(matches!(outcome(Some(2)), AuthResult::Unavailable(_)));
        assert_eq!(outcome(Some(3)), AuthResult::Cancelled);
        for code in [Some(1), Some(126), Some(127), None] {
            assert!(matches!(outcome(code), AuthResult::Failed(_)));
        }
    }
}
