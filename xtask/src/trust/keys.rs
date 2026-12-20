//! RIG-B1: ephemeral lab signing identities.
//!
//! Keys stay in process memory. The per-run workspace is always empty.
//! Export only public material and fingerprints with explicit lab labels.
use crate::hashing::{hex, sha256_hex};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde_json::json;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

/// Prefix mixed into every lab signature.
pub const DOMAIN: &[u8] = b"ORION-LAB-ONLY-v1\0";

struct Workspace(PathBuf);
impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir(&self.0);
    }
}
fn certified(signing_pub: &[u8; 32]) -> Vec<u8> {
    let mut m = DOMAIN.to_vec();
    m.extend_from_slice(b"cert\0");
    m.extend_from_slice(signing_pub);
    m
}

fn signed_message(data: &[u8]) -> Vec<u8> {
    let mut m = DOMAIN.to_vec();
    m.extend_from_slice(b"data\0");
    m.extend_from_slice(data);
    m
}

/// Lab root and signing identities with their private directory.
pub struct Keyring {
    label: String,
    private_dir: Workspace,
    root: SigningKey,
    signing: SigningKey,
    cert: [u8; 64],
}

/// Everything a verifier needs. Public data only.
#[derive(Clone, Debug)]
pub struct PublicBundle {
    /// Trusted root public key.
    pub root_pub: [u8; 32],
    /// Signing public key.
    pub signing_pub: [u8; 32],
    /// Root's signature over the signing key.
    pub cert: [u8; 64],
}

impl Keyring {
    /// Generate fresh identities. `label` must begin with `lab-`.
    pub fn generate(label: &str) -> Result<Keyring, String> {
        if label.len() <= 4
            || !label.starts_with("lab-")
            || !label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        {
            return Err(format!(
                "identity label `{label}` must be `lab-…` (letters, digits, dashes)"
            ));
        }
        let private_dir =
            std::env::temp_dir().join(format!("orion-lab-keys-{}", crate::util::random_hex(8)));
        fs::create_dir(&private_dir).map_err(|e| e.to_string())?;
        Self::initialize(label, Workspace(private_dir), |seed| {
            getrandom::fill(seed).map_err(|e| e.to_string())
        })
    }
    fn initialize(
        label: &str,
        private_dir: Workspace,
        mut fill: impl FnMut(&mut [u8; 32]) -> Result<(), String>,
    ) -> Result<Self, String> {
        let mut fresh = || {
            let mut bytes = Zeroizing::new([0; 32]);
            fill(&mut bytes)?;
            Ok::<_, String>(SigningKey::from_bytes(&bytes))
        };
        let root = fresh()?;
        let signing = fresh()?;
        let cert = root
            .sign(&certified(signing.verifying_key().as_bytes()))
            .to_bytes();
        Ok(Keyring {
            label: label.to_string(),
            private_dir,
            root,
            signing,
            cert,
        })
    }

    /// Sign `data` with the signing identity.
    pub fn sign(&self, data: &[u8]) -> [u8; 64] {
        self.signing.sign(&signed_message(data)).to_bytes()
    }

    /// Public material only.
    pub fn public(&self) -> PublicBundle {
        PublicBundle {
            root_pub: *self.root.verifying_key().as_bytes(),
            signing_pub: *self.signing.verifying_key().as_bytes(),
            cert: self.cert,
        }
    }

    /// Unique lab workspace. No seed is ever written here.
    pub fn private_dir(&self) -> &Path {
        &self.private_dir.0
    }

    /// Write `root.pub`, `signing.pub`, `signing.cert` and `fingerprints.json` into `dir`.
    pub fn export_public(&self, dir: &Path) -> Result<(), String> {
        let dir = std::path::absolute(dir).map_err(|e| e.to_string())?;
        for part in dir.ancestors().collect::<Vec<_>>().into_iter().rev() {
            if !matches!(
                part.components().next_back(),
                Some(std::path::Component::Normal(_))
            ) {
                continue;
            }
            if let Err(e) = fs::create_dir(part)
                && e.kind() != std::io::ErrorKind::AlreadyExists
            {
                return Err(e.to_string());
            }
            let meta = fs::symlink_metadata(part).map_err(|e| e.to_string())?;
            if !meta.is_dir() || crate::runroot::is_reparse(&meta) {
                return Err("invalid export directory".into());
            }
        }
        let write = |name: &str, data: String| {
            fs::File::create_new(dir.join(name))
                .and_then(|mut f| f.write_all(data.as_bytes()))
                .map_err(|e| e.to_string())
        };
        let p = self.public();
        write("root.pub", hex(&p.root_pub))?;
        write("signing.pub", hex(&p.signing_pub))?;
        write("signing.cert", hex(&p.cert))?;
        let fp = json!({
            "label": self.label,
            "purpose": "ORION LAB TEST KEYS. Never trusted outside a disposable lab run.",
            "root_sha256": sha256_hex(&p.root_pub),
            "signing_sha256": sha256_hex(&p.signing_pub),
        });
        write("fingerprints.json", format!("{fp:#}\n"))?;
        self.assert_no_private_material(&dir)
    }
    fn needles(&self) -> Zeroizing<Vec<Vec<u8>>> {
        let mut result = Zeroizing::new(Vec::new());
        for k in [&self.root, &self.signing] {
            let raw = Zeroizing::new(k.to_bytes());
            result.extend([
                raw.to_vec(),
                hex(&raw[..]).into_bytes(),
                {
                    let mut upper = hex(&raw[..]);
                    upper.make_ascii_uppercase();
                    upper.into_bytes()
                },
                b64(&raw[..]).into_bytes(),
            ]);
        }
        result
    }
    /// Reject unreadable paths, links, special files, PEM and seed material.
    pub fn assert_no_private_material(&self, dir: &Path) -> Result<(), String> {
        let needles = self.needles();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(p) = stack.pop() {
            let meta = fs::symlink_metadata(&p).map_err(|e| e.to_string())?;
            if crate::runroot::is_reparse(&meta) {
                return Err("redirected export".into());
            }
            if meta.is_dir() {
                for e in fs::read_dir(&p).map_err(|e| e.to_string())? {
                    stack.push(e.map_err(|e| e.to_string())?.path());
                }
            } else if meta.is_file() {
                let bytes = Zeroizing::new(fs::read(&p).map_err(|e| e.to_string())?);
                check_bytes(&bytes, &needles)?;
            } else {
                return Err("special file in export".into());
            }
        }
        Ok(())
    }
}
fn check_bytes(bytes: &[u8], needles: &[Vec<u8>]) -> Result<(), String> {
    if bytes.windows(11).any(|w| w == b"PRIVATE KEY")
        || needles
            .iter()
            .any(|n| bytes.windows(n.len()).any(|w| w == n.as_slice()))
    {
        return Err("export contains private key material".into());
    }
    Ok(())
}
fn b64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 {
            T[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if c.len() > 2 {
            T[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// Verify `sig` over `data` against a trusted root and a presented bundle.
pub fn verify(
    trusted_root: &[u8; 32],
    bundle: &PublicBundle,
    data: &[u8],
    sig: &[u8; 64],
) -> Result<(), String> {
    let root = VerifyingKey::from_bytes(trusted_root).map_err(|e| e.to_string())?;
    if &bundle.root_pub != trusted_root {
        return Err("bundle is rooted in a different, untrusted root key".into());
    }
    root.verify(
        &certified(&bundle.signing_pub),
        &Signature::from_bytes(&bundle.cert),
    )
    .map_err(|_| "signing certificate was not issued by the trusted root".to_string())?;
    let signing = VerifyingKey::from_bytes(&bundle.signing_pub).map_err(|e| e.to_string())?;
    signing
        .verify(&signed_message(data), &Signature::from_bytes(sig))
        .map_err(|_| "signature does not match the data".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rig_b1_two_runs_use_independent_keys() {
        let (a, b) = (
            Keyring::generate("lab-one").unwrap(),
            Keyring::generate("lab-two").unwrap(),
        );
        assert_ne!(a.public().root_pub, b.public().root_pub);
        assert_ne!(a.public().signing_pub, b.public().signing_pub);
        assert_ne!(a.private_dir(), b.private_dir());
    }

    #[test]
    fn rig_b1_signatures_verify_and_a_replaced_trusted_key_fails() {
        let a = Keyring::generate("lab-sign").unwrap();
        let other = Keyring::generate("lab-other").unwrap();
        let sig = a.sign(b"kernel image");
        verify(&a.public().root_pub, &a.public(), b"kernel image", &sig).unwrap();
        assert!(
            verify(&a.public().root_pub, &a.public(), b"tampered", &sig)
                .unwrap_err()
                .contains("does not match")
        );
        // Replacing the trusted public key fails verification.
        assert!(
            verify(&other.public().root_pub, &a.public(), b"kernel image", &sig)
                .unwrap_err()
                .contains("different, untrusted root")
        );
        // A forged bundle that claims the trusted root but carries another root's certificate.
        let mut forged = other.public();
        forged.root_pub = a.public().root_pub;
        assert!(
            verify(
                &a.public().root_pub,
                &forged,
                b"kernel image",
                &other.sign(b"kernel image")
            )
            .unwrap_err()
            .contains("not issued")
        );
    }

    #[test]
    fn rig_b1_labels_must_say_lab() {
        assert!(Keyring::generate("release").is_err());
        assert!(Keyring::generate("lab-../x").is_err());
    }

    #[test]
    fn rig_b1_export_contains_only_public_material_and_cleanup_removes_private_dir() {
        let out = crate::tmp::TempDir::new("trust-export");
        let private;
        {
            let k = Keyring::generate("lab-export").unwrap();
            private = k.private_dir().to_path_buf();
            assert!(private.is_dir());
            assert_eq!(fs::read_dir(&private).unwrap().count(), 0);
            k.export_public(out.path()).unwrap();
            let names: Vec<String> = fs::read_dir(out.path())
                .unwrap()
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect();
            assert!(
                names.contains(&"fingerprints.json".to_string())
                    && !names.iter().any(|n| n.ends_with(".key")),
                "{names:?}"
            );
            // Never put an actual key in a test artifact.
            let needles = k.needles();
            for key in [&k.root, &k.signing] {
                let raw = Zeroizing::new(key.to_bytes());
                assert!(check_bytes(&raw[..], &needles).is_err());
                for text in [Zeroizing::new(hex(&raw[..])), Zeroizing::new(b64(&raw[..]))] {
                    assert!(check_bytes(text.as_bytes(), &needles).is_err());
                }
            }
            fs::write(out.path().join("leak.txt"), "synthetic PRIVATE KEY marker").unwrap();
            assert!(
                k.assert_no_private_material(out.path())
                    .unwrap_err()
                    .contains("private key material")
            );
        }
        assert!(
            !private.exists(),
            "private directory must be removed on drop"
        );
    }

    #[test]
    fn rig_b1_failed_second_seed_also_cleans_up() {
        let tmp = crate::tmp::TempDir::new("trust-failure");
        let p = tmp.path().join("empty");
        fs::create_dir(&p).unwrap();
        let mut calls = 0;
        let result = Keyring::initialize("lab-interrupted", Workspace(p.clone()), |_| {
            calls += 1;
            if calls == 2 {
                Err("synthetic".into())
            } else {
                Ok(())
            }
        });
        assert!(result.is_err() && !p.exists());
    }
    #[test]
    fn rig_b1_no_key_files_even_while_live() {
        let k = Keyring::generate("lab-memory").unwrap();
        assert_eq!(fs::read_dir(k.private_dir()).unwrap().count(), 0);
        assert!(Keyring::generate("lab-").is_err());
    }

    #[test]
    fn rig_b1_existing_export_targets_are_never_overwritten() {
        let dir = crate::tmp::TempDir::new("trust-existing");
        let path = dir.path().join("root.pub");
        fs::write(&path, b"other").unwrap();
        let keys = Keyring::generate("lab-new").unwrap();
        assert!(keys.export_public(dir.path()).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"other");
    }

    #[test]
    fn rig_b1_base64_helper_matches_known_vector() {
        assert_eq!(b64(b"foobar"), "Zm9vYmFy");
        assert_eq!(b64(b"fo"), "Zm8=");
    }
}
