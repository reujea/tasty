//! Compare the official tarball with the approved extracted inventory. The fetch tool
//! has already checked the locked archive digest and rejected links before unpacking.
use super::{Certification, Issuer, PackageFiles, ROOTS, Root, verify_with};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    io::Read,
    path::Path,
    process::{Command, Stdio},
};

fn target(platform: &str) -> Result<&'static str> {
    Ok(match platform {
        "linux-arm64" => "aarch64-unknown-linux-gnu",
        "linux-x64" => "x86_64-unknown-linux-gnu",
        "macos-arm64" => "aarch64-apple-darwin",
        "windows-x64" => "x86_64-pc-windows-msvc",
        "windows-arm64" => "aarch64-pc-windows-msvc",
        _ => anyhow::bail!("unsupported plugin platform: {platform}"),
    })
}

pub fn verify(archive: &Path, dir: &Path, platform: &str) -> Result<()> {
    verify_archive(archive, dir, target(platform)?, ROOTS)
}

fn tar(archive: &Path, flags: &str) -> Result<Command> {
    let mut cmd = Command::new("tar");
    cmd.current_dir(archive.parent().context("missing archive parent")?)
        .env_remove("TAR_OPTIONS")
        .arg(flags)
        .arg(archive.file_name().context("missing archive name")?);
    Ok(cmd)
}

fn verify_archive(archive: &Path, dir: &Path, target: &str, roots: &[Root]) -> Result<()> {
    let archive = archive.canonicalize()?;
    let files = PackageFiles::capture(dir)?;
    ensure!(
        verify_with(dir, target, roots)? == Certification::Certified(Issuer::OfficialRelease),
        "official release proof required"
    );
    let manifest = tasty_plugin_manifest::Manifest::load(dir)?;
    let listing = tar(&archive, "-tzf")?.output()?;
    ensure!(
        listing.status.success(),
        "could not list official plugin archive"
    );
    let mut entries = BTreeSet::new();
    for name in std::str::from_utf8(&listing.stdout)?.lines() {
        if !name.ends_with('/') {
            ensure!(entries.insert(name), "duplicate archive file: {name}");
        }
    }
    for entry in &files.0 {
        let name = format!("{}/{}", manifest.id, entry.name);
        ensure!(
            entries.remove(name.as_str()),
            "missing archive member: {name}"
        );
        ensure!(
            !name.contains(['*', '?', '[']),
            "ambiguous archive member: {name}"
        );
        let mut child = tar(&archive, "-xOzf")?
            .arg(&name)
            .stdout(Stdio::piped())
            .spawn()?;
        let output = child.stdout.take().context("archive stream unavailable")?;
        let mut hash = Sha256::new();
        let result = std::io::copy(&mut output.take(entry.bytes.saturating_add(1)), &mut hash);
        let status = child.wait()?;
        ensure!(
            status.success()
                && result? == entry.bytes
                && <[u8; 32]>::from(hash.finalize()) == entry.digest,
            "archive content mismatch: {name}"
        );
    }
    if let Some(extra) = entries.first() {
        anyhow::bail!("unexpected archive file: {extra}");
    }
    ensure!(
        PackageFiles::capture(dir)? == files,
        "extracted files changed during verification"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::{
        TARGET,
        tests::{fixture, issue},
    };
    use super::*;
    #[test]
    fn official_proof_binds_tar_members_and_the_unpacked_folder() {
        let (dir, key, root, payload) = fixture();
        issue(dir.path(), &key, payload);
        let parent = tempfile::tempdir().unwrap();
        let id = "org.example.viewer";
        let source = parent.path().join(id);
        crate::package_files::copy_dir_recursive(dir.path(), &source).unwrap();
        let archive = parent.path().join("viewer.tar.gz");
        let pack = || {
            assert!(
                Command::new("tar")
                    .current_dir(parent.path())
                    .args(["-czf", "viewer.tar.gz", id])
                    .status()
                    .unwrap()
                    .success()
            )
        };
        let verify = || verify_archive(&archive, dir.path(), TARGET, std::slice::from_ref(&root));
        pack();
        verify().unwrap();
        fs_write(&source.join("viewer"), "edited");
        pack();
        assert!(verify().unwrap_err().to_string().contains("viewer"));
        fs_write(&source.join("viewer"), "binary");
        fs_write(&source.join("extra"), "");
        pack();
        assert!(verify().unwrap_err().to_string().contains("extra"));
        std::fs::remove_file(source.join("extra")).unwrap();
        std::fs::remove_file(source.join("lang/ko.toml")).unwrap();
        pack();
        assert!(verify().unwrap_err().to_string().contains("ko.toml"));
    }
    fn fs_write(path: &Path, content: &str) {
        std::fs::write(path, content).unwrap();
    }
}
