//! RIG-B1: ephemeral lab signing identities.
//!
//! A root identity certifies a signing identity. Private keys live only in a private
//! temporary directory that is removed on drop; only public keys and fingerprints are
//! ever exported. A domain-separation prefix means a lab signature can never verify
//! as anything else, and the label must say `lab-`.

use crate::hashing::{hex, sha256_hex};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};

/// Prefix mixed into every lab signature.
pub const DOMAIN: &[u8] = b"ORION-LAB-ONLY-v1\0";

fn seed() -> [u8; 32] {
    let mut s = [0u8; 32];
    s.copy_from_slice(&crate::util::random_bytes(32));
    s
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
    private_dir: PathBuf,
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
        if !label.starts_with("lab-")
            || !label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        {
            return Err(format!(
                "identity label `{label}` must be `lab-…` (letters, digits, dashes)"
            ));
        }
        let private_dir =
            std::env::temp_dir().join(format!("orion-lab-keys-{}", crate::util::random_hex(8)));
        fs::create_dir(&private_dir).map_err(|e| e.to_string())?;
        let (root_seed, sign_seed) = (seed(), seed());
        let root = SigningKey::from_bytes(&root_seed);
        let signing = SigningKey::from_bytes(&sign_seed);
        fs::write(private_dir.join("root.key"), hex(&root_seed)).map_err(|e| e.to_string())?;
        fs::write(private_dir.join("signing.key"), hex(&sign_seed)).map_err(|e| e.to_string())?;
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

    /// Where private keys live (outside the repository and every artifact tree).
    pub fn private_dir(&self) -> &Path {
        &self.private_dir
    }

    /// Write `root.pub`, `signing.pub`, `signing.cert` and `fingerprints.json` into `dir`.
    pub fn export_public(&self, dir: &Path) -> Result<(), String> {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let p = self.public();
        fs::write(dir.join("root.pub"), hex(&p.root_pub)).map_err(|e| e.to_string())?;
        fs::write(dir.join("signing.pub"), hex(&p.signing_pub)).map_err(|e| e.to_string())?;
        fs::write(dir.join("signing.cert"), hex(&p.cert)).map_err(|e| e.to_string())?;
        let fp = json!({
            "label": self.label,
            "purpose": "ORION LAB TEST KEYS. Never trusted outside a disposable lab run.",
            "root_sha256": sha256_hex(&p.root_pub),
            "signing_sha256": sha256_hex(&p.signing_pub),
        });
        crate::util::write_json(&dir.join("fingerprints.json"), &fp).map_err(|e| e.to_string())?;
        self.assert_no_private_material(dir)
    }

    /// Fail if anything under `dir` contains this keyring's private keys in any common encoding.
    pub fn assert_no_private_material(&self, dir: &Path) -> Result<(), String> {
        let needles: Vec<Vec<u8>> = [&self.root, &self.signing]
            .iter()
            .flat_map(|k| {
                let raw = k.to_bytes();
                vec![raw.to_vec(), hex(&raw).into_bytes(), b64(&raw).into_bytes()]
            })
            .collect();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(d) = stack.pop() {
            for e in fs::read_dir(&d).map_err(|e| e.to_string())?.flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                    continue;
                }
                let bytes = fs::read(&p).map_err(|e| e.to_string())?;
                let text = String::from_utf8_lossy(&bytes);
                if text.contains("PRIVATE KEY")
                    || needles
                        .iter()
                        .any(|n| bytes.windows(n.len()).any(|w| w == n.as_slice()))
                {
                    return Err(format!("{} contains private key material", p.display()));
                }
            }
        }
        Ok(())
    }
}

impl Drop for Keyring {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.private_dir);
    }
}

fn b64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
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
            assert!(private.join("root.key").is_file());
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
            // The guard catches a deliberately leaked key in every encoding.
            fs::write(
                out.path().join("leak.txt"),
                fs::read_to_string(private.join("signing.key")).unwrap(),
            )
            .unwrap();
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
    fn rig_b1_base64_helper_matches_known_vector() {
        assert_eq!(b64(b"foobar"), "Zm9vYmFy");
        assert_eq!(b64(b"fo"), "Zm8=");
    }
}
