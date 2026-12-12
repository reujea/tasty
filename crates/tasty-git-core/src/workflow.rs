//! Local-only workflow handoff. Git transports no refs to a configured remote.
//! Importing objects and accepting a branch are separate operations.
use anyhow::{Context, Result, ensure};
use std::{
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

pub struct Repo<'a>(pub &'a Path);

pub fn oid(s: &str) -> Result<&str> {
    ensure!(
        s.len() == 40
            && s.bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
        "expected full SHA-1"
    );
    Ok(s)
}

impl Repo<'_> {
    fn run(&self, args: &[&str], input: &[u8]) -> Result<Vec<u8>> {
        let mut child = Command::new("git")
            .current_dir(self.0)
            .env("GIT_NO_REPLACE_OBJECTS", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let mut stdin = child.stdin.take().context("git stdin")?;
        let (written, out) = std::thread::scope(|scope| {
            let writer = scope.spawn(move || stdin.write_all(input));
            let result = child.wait_with_output();
            (writer.join(), result)
        });
        let out = out?;
        ensure!(
            out.status.success(),
            "git {}: {}",
            args[0],
            String::from_utf8_lossy(&out.stderr)
        );
        written.map_err(|_| anyhow::anyhow!("git writer stopped"))??;
        Ok(out.stdout)
    }
    fn text(&self, args: &[&str]) -> Result<String> {
        Ok(String::from_utf8(self.run(args, b"")?)?.trim().to_owned())
    }
    pub fn head(&self) -> Result<String> {
        self.text(&["rev-parse", "--verify", "HEAD^{commit}"])
    }
    pub fn clean_head(&self) -> Result<String> {
        ensure!(
            self.text(&["status", "--porcelain", "--untracked-files=all"])?
                .is_empty(),
            "uncommitted changes"
        );
        self.head()
    }
    pub fn checkout(&self, path: &Path, sha: &str) -> Result<()> {
        oid(sha)?;
        if !path.exists() {
            self.text(&[
                "worktree",
                "add",
                "--detach",
                "--",
                path.to_str().context("worktree path")?,
                sha,
            ])?;
        }
        self.check_tree(path, sha)?;
        Ok(())
    }
    fn check_tree(&self, path: &Path, sha: &str) -> Result<()> {
        ensure!(
            !path.is_symlink() && path.join(".git").is_file(),
            "expected linked worktree"
        );
        let tree = Repo(path);
        let common = |repo: &Repo<'_>| -> Result<std::path::PathBuf> {
            Ok(Path::new(&repo.text(&[
                "rev-parse",
                "--path-format=absolute",
                "--git-common-dir",
            ])?)
            .canonicalize()?)
        };
        ensure!(
            common(self)? == common(&tree)?,
            "worktree belongs to another repository"
        );
        ensure!(
            tree.text(&["rev-parse", "--abbrev-ref", "HEAD"])? == "HEAD",
            "worktree has a branch"
        );
        ensure!(tree.clean_head()? == sha, "worktree changed");
        Ok(())
    }
    /// Remove a detached scratch checkout only when it still points at the
    /// original input and has no tracked, untracked or ignored changes.
    pub fn release(&self, path: &Path, sha: &str) -> Result<()> {
        self.check_tree(path, sha)?;
        ensure!(
            Repo(path)
                .text(&[
                    "status",
                    "--porcelain",
                    "--ignored",
                    "--untracked-files=all"
                ])?
                .is_empty(),
            "worktree has local files"
        );
        self.text(&[
            "worktree",
            "remove",
            "--",
            path.to_str().context("invalid worktree path")?,
        ])?;
        Ok(())
    }
    fn descendant(&self, base: &str, tip: &str) -> Result<()> {
        self.text(&["merge-base", "--is-ancestor", oid(base)?, oid(tip)?])?;
        Ok(())
    }
    pub fn export(&self, base: &str, tip: &str) -> Result<Vec<u8>> {
        self.descendant(base, tip)?;
        self.run(
            &["pack-objects", "--stdout", "--revs"],
            format!("{tip}\n^{base}\n").as_bytes(),
        )
    }
    pub fn import(&self, base: &str, tip: &str, pack: &[u8]) -> Result<()> {
        oid(tip)?;
        oid(base)?;
        let indexed = String::from_utf8(self.run(&["index-pack", "--stdin", "--strict"], pack)?)?;
        if base != tip {
            // An unrelated pack must not satisfy this receipt merely because the
            // expected object is already reachable in the receiving repository.
            let hash = oid(indexed
                .split_whitespace()
                .last()
                .context("missing pack id")?)?;
            let index = self.text(&[
                "rev-parse",
                "--git-path",
                &format!("objects/pack/pack-{hash}.idx"),
            ])?;
            let inventory = self.text(&["verify-pack", "-v", &index])?;
            ensure!(
                inventory
                    .lines()
                    .any(|line| line.split_whitespace().take(2).eq([tip, "commit"])),
                "expected commit absent from received pack"
            );
        }
        ensure!(
            self.text(&["cat-file", "-t", tip])? == "commit",
            "not a commit"
        );
        self.descendant(base, tip)
    }
    fn branch(&self, name: &str) -> Result<String> {
        let reference = format!("refs/heads/{name}");
        self.text(&["check-ref-format", &reference])?;
        Ok(reference)
    }
    pub fn read(&self, name: &str) -> Result<Option<String>> {
        let reference = self.branch(name)?;
        let found = self.text(&[
            "for-each-ref",
            "--format=%(refname) %(objectname)",
            &reference,
        ])?;
        Ok(found.lines().find_map(|line| {
            line.strip_prefix(&format!("{reference} "))
                .map(String::from)
        }))
    }
    /// Atomically verify every reviewed source and compare-and-swap the destination.
    pub fn accept(
        &self,
        name: &str,
        old: Option<&str>,
        tip: &str,
        reviews: &[(&str, &str)],
    ) -> Result<()> {
        let reference = self.branch(name)?;
        let trees = self.run(&["worktree", "list", "--porcelain", "-z"], b"")?;
        ensure!(
            !trees
                .split(|b| *b == 0)
                .any(|s| s == format!("branch {reference}").as_bytes()),
            "checked out: {name}"
        );
        ensure!(
            self.text(&["cat-file", "-t", oid(tip)?])? == "commit",
            "expected commit"
        );
        if let Some(base) = old {
            self.descendant(base, tip)?;
        }
        let mut txn = String::new();
        for &(source, sha) in reviews {
            txn.push_str(&format!("verify {} {}\n", self.branch(source)?, oid(sha)?));
        }
        let prev = old.unwrap_or("0000000000000000000000000000000000000000");
        txn.push_str(&format!("update {reference} {tip} {prev}\n"));
        self.run(&["update-ref", "--no-deref", "--stdin"], txn.as_bytes())?;
        ensure!(self.read(name)?.as_deref() == Some(tip), "branch moved");
        Ok(())
    }
    pub fn merge(&self, left: &str, right: &str) -> Result<String> {
        let tree = self.text(&["merge-tree", "--write-tree", oid(left)?, oid(right)?])?;
        self.text(&[
            "commit-tree",
            oid(&tree)?,
            "-p",
            left,
            "-p",
            right,
            "-m",
            "Merge reviewed workflow change",
        ])
    }
}

impl Repo<'_> {
    /// Publish only to an explicitly configured remote, with the reviewed base
    /// as a lease. A lost acknowledgement is resolved by reading the remote ref.
    pub fn publish(&self, remote: &str, target: &str, base: &str, tip: &str) -> Result<()> {
        ensure!(
            !remote.starts_with('-') && self.text(&["remote"])?.lines().any(|n| n == remote),
            "unknown remote"
        );
        self.descendant(base, tip)?;
        let reference = self.branch(target)?;
        ensure!(
            self.read(target)?.as_deref() == Some(tip),
            "local target changed"
        );
        let observe = || -> Result<String> {
            let row = self.text(&["ls-remote", "--refs", remote, &reference])?;
            let (sha, found) = row.split_once('\t').context("missing remote target")?;
            ensure!(found == reference, "unexpected remote ref");
            Ok(oid(sha)?.to_owned())
        };
        let before = observe()?;
        if before == tip {
            return Ok(());
        }
        ensure!(before == base, "remote target changed");
        let sent = self.text(&[
            "push",
            "--porcelain",
            &format!("--force-with-lease={reference}:{base}"),
            remote,
            &format!("{tip}:{reference}"),
        ]);
        if observe()? != tip {
            sent?;
            anyhow::bail!("remote did not confirm reviewed tip");
        }
        Ok(())
    }
}
