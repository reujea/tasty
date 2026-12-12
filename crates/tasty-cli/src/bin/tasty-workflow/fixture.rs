use super::*;

pub(super) fn git(path: &Path, args: &[&str]) {
    let result = Command::new("git")
        .current_dir(path)
        .args(args)
        .output()
        .unwrap();
    assert!(result.status.success(), "{:?}", result);
}

pub(super) fn init(path: &Path) -> String {
    git(path, &["init", "-q", "-b", "main"]);
    git(path, &["config", "user.name", "Workflow"]);
    git(path, &["config", "user.email", "workflow@example.invalid"]);
    git(path, &["commit", "--allow-empty", "-qm", "base"]);
    Repo(path).head().unwrap()
}
