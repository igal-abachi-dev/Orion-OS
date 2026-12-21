# Orion cryptography and key custody

Proposed scope for M7–M10. This is a design and evaluation plan. No provider is selected or certified. Use the separation between [CNG primitives](https://learn.microsoft.com/en-us/windows/win32/seccng/cryptographic-primitives) and [key storage](https://learn.microsoft.com/en-us/windows/win32/seccng/cng-key-storage-functions) as a reference. Orion has no system-wide provider registry or app-controlled code loading.

| Boundary | Responsibility |
| --- | --- |
| Quartz | Isolate address spaces, revoke capabilities, account memory and CPU, clear pages before reuse and mediate device access. No password database, key lookup by global name, general crypto syscall or plugin interface. |
| `lib/crypto` | Small typed user-space Rust facade. Local hashing, public signature verification and authenticated encryption of caller-owned data with caller-owned ephemeral keys. Use the random service. Offer fixed, versioned profiles with bounded inputs. Select accelerated implementations only after CPU and saved-state qualification. |
| Auth and vault | Auth alone accepts credentials from the trusted greeter. The networkless vault holds persistent secrets and enforces operation, application, session, purpose, key generation and consent. Separate home, recovery, app, release and service keys. Platform and release signing keys are never app grants. |
| `lib/protocol` and app SDK | Generate versioned vault bindings. A private endpoint can create an app-scoped key if granted. Return an opaque revocable key capability with a subset of seal, open, sign and public-key export. Verification runs locally against an independently trusted public key. A key locator in a record conveys no authority. |

## Login and at-rest data

Follow [NIST SP 800-63B-4](https://pages.nist.gov/800-63-4/sp800-63b.html) as guidance for password policy. For password-only login require at least 15 characters, allow at least 64, check a local common/compromised-password blocklist on enrollment, allow paste, avoid composition rules and forced periodic changes, and throttle attempts. Use the [OWASP password storage guidance](https://cheatsheetseries.owasp.org/cheatsheets/Password_Storage_Cheat_Sheet.html) for Argon2id, starting with at least 19 MiB, two iterations and one lane, then calibrate on each profile. Bound memory, parallel attempts and encoded parameters before allocation. Use independent random salts and versioned records. Keep verification material distinct from the home-key wrapping key. Rotate the password by rewrapping the data key. A password verifier or its database must never be sufficient to decrypt home data.

## Application contract

- `seal(key, context, plaintext)` produces a versioned authenticated envelope. The provider owns nonce uniqueness across concurrency, crash and restore. Bind version, suite, key generation, purpose, caller scope and context as authenticated metadata. Follow [OWASP storage guidance](https://cheatsheetseries.owasp.org/cheatsheets/Cryptographic_Storage_Cheat_Sheet.html). If rollback makes uniqueness uncertain, stop writing until a fresh key generation is safe.
- `open(key, context, envelope)` verifies before publishing plaintext. Bound parsing and resource use before allocation. No partial output on failure. Use a uniform authentication error. Prevent replay where required by the consuming protocol.
- `sign(key, purpose, message)` signs an approved, unambiguous, domain-separated record. Obtain trusted confirmation where policy requires it. No arbitrary signing with login, update or recovery keys. `verify(public_key, purpose, message, signature)` checks the same format.
- Revalidate grants and generations at commit. Copy or freeze bounded input before approval. Apply request IDs and outcome-unknown handling to non-repeatable operations. Lock suspends sensitive uses, logout revokes session handles, and restart requires fresh authentication. Redact at collection. Never record messages, passwords, plaintext, keys or raw capability values.

## Import and output boundaries

Require canonical public-key encodings and compare the actual decoded parameters with the selected profile using the provider's typed APIs. Reject disagreements with reported metadata, trailing bytes and alternate encodings. Fingerprint only validated canonical keys. Confirm key ownership independently before trusting a fingerprint. Use a common negative corpus across providers and architectures.

For file operations, use granted object handles with bounded reads and a private staging object. Publish to the selected destination only after authentication and a final authority check. Test aliasing, cancellation, revoked destinations, resource exhaustion and interrupted publication. Keep the previous destination intact on failure. Demonstrate these properties separately on each target.

## Post-quantum transition and provider gates

Use [FIPS 203 ML-KEM](https://csrc.nist.gov/pubs/fips/203/final) for key establishment within reviewed protocol integrations and [FIPS 204 ML-DSA](https://csrc.nist.gov/pubs/fips/204/final) for signatures. Keep password verification and bulk authenticated encryption separate. Start with synthetic fixtures. Test required versus optional profiles and prohibit silent downgrades. Do not invent a hybrid combiner, change the boot trust chain or enable a production suite solely because a crate builds.

Evaluate [RustCrypto Argon2](https://docs.rs/argon2/latest/argon2/), [aes-gcm](https://docs.rs/aes-gcm/latest/aes_gcm/) and [zeroize](https://docs.rs/zeroize/latest/zeroize/). For M9 examine [rustls provider support for X25519MLKEM768](https://docs.rs/rustls/latest/rustls/manual/_05_defaults/index.html). Target compatibility with the Orion runtime needs proof. For M10 compare maintained ML-DSA and ML-KEM implementations against independent vectors. The [ml-dsa](https://docs.rs/ml-dsa/latest/ml_dsa/) and [ml-kem](https://docs.rs/ml-kem/latest/ml_kem/) documentation reviewed for this plan warns of missing independent audits. Keep these candidates lab-only pending qualification.

Record pinned inputs and provenance before importing code. Check target builds, entropy hooks, feature detection, constant-time implementation claims, audit scope, advisories, transitive unsafe code, stack and heap ceilings, zeroization limitations and compatibility on both architectures. Require independent review and positive and negative interoperability evidence. Track certification separately if a deployment needs it.
