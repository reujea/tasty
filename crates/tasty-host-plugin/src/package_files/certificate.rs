//! Verify the signed file list of an extracted plugin before considering legacy trust.
pub mod archive;
use super::{PackageFiles, ordinary};
use anyhow::{Context, Result, ensure};
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use std::{fs, io::Read, path::Path};

const PROOF: &str = "tasty-artifact.json";
const TARGET: &str = env!("TASTY_ARTIFACT_TARGET");
const MAX_PROOF_BYTES: u64 = 4 * 1024 * 1024;
const DOMAIN: &[u8] = b"tasty-plugin-artifact-v1\0";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Issuer {
    OfficialRelease,
    MarketplaceBuild,
}

struct Root {
    id: &'static str,
    issuer: Issuer,
    key: [u8; 32],
}

// Only reviewed artifact issuer keys belong here. Developer and runner keys sign manifests.
const ROOTS: &[Root] = &[];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Certification {
    Uncertified,
    Certified(Issuer),
}

impl Certification {
    pub fn description(&self) -> &'static str {
        match self {
            Self::Uncertified => tasty_i18n::t("plugins.artifact_uncertified"),
            Self::Certified(_) => tasty_i18n::t("cli.plugin.review_certified"),
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Certificate {
    payload: Payload,
    signature: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Payload {
    format: u32,
    key_id: String,
    issuer: Issuer,
    plugin_id: String,
    version: String,
    target: String,
    files: Vec<FileDigest>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FileDigest {
    path: String,
    size: u64,
    sha256: String,
}

impl Payload {
    fn signed_bytes(&self) -> Result<Vec<u8>> {
        let mut bytes = DOMAIN.to_vec();
        serde_json::to_writer(&mut bytes, self)?;
        Ok(bytes)
    }

    fn compare(&self, inventory: &PackageFiles) -> Result<()> {
        let mut listed = self.files.iter();
        for file in inventory.0.iter().filter(|entry| entry.name != PROOF) {
            let Some(expected) = listed.next() else {
                anyhow::bail!("unexpected file: {}", file.name);
            };
            match expected.path.cmp(&file.name) {
                std::cmp::Ordering::Less => {
                    anyhow::bail!("missing or out-of-order file: {}", expected.path)
                }
                std::cmp::Ordering::Greater => {
                    anyhow::bail!("unexpected or out-of-order file: {}", file.name)
                }
                std::cmp::Ordering::Equal => {}
            }
            ensure!(
                expected.size == file.bytes,
                "file size mismatch: {}",
                file.name
            );
            ensure!(
                expected.sha256 == hex::encode(file.digest),
                "file digest mismatch: {}",
                file.name
            );
        }
        if let Some(missing) = listed.next() {
            anyhow::bail!("missing or repeated file: {}", missing.path);
        }
        Ok(())
    }
}

/// A malformed, untrusted or mismatched proof is a hard error. Only absence means uncertified.
pub fn verify(dir: &Path) -> Result<Certification> {
    verify_with(dir, TARGET, ROOTS)
}

fn verify_with(dir: &Path, target: &str, roots: &[Root]) -> Result<Certification> {
    let path = dir.join(PROOF);
    match ordinary(&path) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Certification::Uncertified);
        }
        Err(err) => return Err(err.into()),
        Ok(meta) => ensure!(
            meta.is_file() && meta.len() <= MAX_PROOF_BYTES,
            "invalid {PROOF} size or file type"
        ),
    }
    let mut bytes = Vec::new();
    fs::File::open(&path)?
        .take(MAX_PROOF_BYTES + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= MAX_PROOF_BYTES, "oversized {PROOF}");
    let cert: Certificate =
        serde_json::from_slice(&bytes).context("invalid tasty-artifact.json")?;
    let payload = cert.payload;
    ensure!(payload.format == 1, "unsupported artifact format");
    let root = roots
        .iter()
        .find(|r| r.id == payload.key_id && r.issuer == payload.issuer)
        .context("unrecognized artifact issuer")?;
    let signature = Signature::from_slice(&hex::decode(cert.signature)?)?;
    VerifyingKey::from_bytes(&root.key)?
        .verify_strict(&payload.signed_bytes()?, &signature)
        .context("artifact signature mismatch")?;
    ensure!(payload.target == target, "artifact target mismatch");
    let manifest =
        tasty_plugin_manifest::Manifest::load(dir).context("invalid tasty-plugin.toml")?;
    ensure!(
        payload.plugin_id == manifest.id,
        "artifact plugin ID mismatch"
    );
    ensure!(
        payload.version == manifest.version,
        "artifact version mismatch"
    );
    payload.compare(&PackageFiles::capture(dir)?)?;
    Ok(Certification::Certified(root.issuer))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    pub(super) fn fixture() -> (tempfile::TempDir, SigningKey, Root, Payload) {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("tasty-plugin.toml"),
            format!(
                r#"manifest_version = 1
id = "org.example.viewer"
version = "1.0.0"
name = "Viewer"
api_version = "{}"
[entry]
type = "process"
command = "viewer"
"#,
                tasty_plugin_manifest::HOST_API_VERSION
            ),
        )
        .unwrap();
        fs::write(dir.path().join("viewer"), "binary").unwrap();
        fs::create_dir(dir.path().join("lang")).unwrap();
        fs::write(dir.path().join("lang/ko.toml"), "translation").unwrap();
        let files = PackageFiles::capture(dir.path())
            .unwrap()
            .0
            .into_iter()
            .map(|file| FileDigest {
                path: file.name,
                size: file.bytes,
                sha256: hex::encode(file.digest),
            })
            .collect();
        let key = SigningKey::from_bytes(&[48; 32]);
        let root = Root {
            id: "fixture",
            issuer: Issuer::OfficialRelease,
            key: key.verifying_key().to_bytes(),
        };
        let payload = Payload {
            format: 1,
            key_id: root.id.into(),
            issuer: root.issuer,
            plugin_id: "org.example.viewer".into(),
            version: "1.0.0".into(),
            target: TARGET.into(),
            files,
        };
        (dir, key, root, payload)
    }

    pub(super) fn issue(dir: &Path, key: &SigningKey, payload: Payload) {
        let signature = hex::encode(key.sign(&payload.signed_bytes().unwrap()).to_bytes());
        fs::write(
            dir.join(PROOF),
            serde_json::to_vec(&Certificate { payload, signature }).unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn a_proof_is_bound_to_the_issuer_platform_and_every_file() {
        let (dir, key, root, payload) = fixture();
        let path = dir.path();
        assert_eq!(verify(path).unwrap(), Certification::Uncertified);
        issue(path, &key, payload);
        let check = || verify_with(path, TARGET, std::slice::from_ref(&root));
        assert_eq!(
            check().unwrap(),
            Certification::Certified(Issuer::OfficialRelease)
        );
        assert!(verify(path).is_err());
        assert!(verify_with(path, "wrong-platform", std::slice::from_ref(&root)).is_err());
        for name in ["viewer", "lang/ko.toml", "tasty-plugin.toml"] {
            let file = path.join(name);
            let original = fs::read(&file).unwrap();
            let mut changed = original.clone();
            if name == "tasty-plugin.toml" {
                changed.push(b'\n');
            } else {
                changed[0] ^= 1;
            }
            fs::write(&file, changed).unwrap();
            assert!(check().unwrap_err().to_string().contains(name));
            fs::write(file, original).unwrap();
        }
        fs::write(path.join("extra"), "new").unwrap();
        assert!(check().unwrap_err().to_string().contains("extra"));
        fs::remove_file(path.join("extra")).unwrap();
        fs::remove_file(path.join("viewer")).unwrap();
        assert!(check().unwrap_err().to_string().contains("viewer"));
    }

    #[test]
    fn an_invalid_proof_cannot_be_treated_as_unsigned() {
        let (dir, key, root, mut payload) = fixture();
        let p = dir.path();
        payload.version = "1.0.1".into();
        issue(p, &key, payload);
        let check = || verify_with(p, TARGET, std::slice::from_ref(&root));
        assert!(check().unwrap_err().to_string().contains("version"));
        let mut cert: Certificate =
            serde_json::from_slice(&fs::read(p.join(PROOF)).unwrap()).unwrap();
        cert.payload.version = "1.0.0".into();
        fs::write(p.join(PROOF), serde_json::to_vec(&cert).unwrap()).unwrap();
        assert!(check().unwrap_err().to_string().contains("signature"));
        cert.payload.plugin_id = "org.example.other".into();
        issue(p, &key, cert.payload);
        assert!(check().unwrap_err().to_string().contains("ID"));
        fs::write(p.join(PROOF), b"{}").unwrap();
        assert!(verify(p).is_err());
    }
}
