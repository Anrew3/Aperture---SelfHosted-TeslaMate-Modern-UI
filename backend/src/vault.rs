//! Encryption at rest (docs/API.md "Secrets & encryption", docs/SECRETS.md).
//!
//! * [`MasterKey`]: an age X25519 identity read from a file **outside** the state volume
//!   (`APERTURE_MASTER_KEY_FILE`, default the Docker secret `/run/secrets/aperture_master_key`).
//!   It encrypts `secrets.age` (age format) and derives the DB field key.
//! * [`FieldCipher`]: XChaCha20-Poly1305 with a key from HKDF-SHA256(master identity), a random
//!   24-byte nonce per value and a versioned envelope `v1:` + base64(nonce || ciphertext). The
//!   associated data names the column, so a value cannot be moved to another column.
//!
//! Nothing here ever logs or formats key material; `Debug` is redacted.

use std::{
    fmt,
    io::Read,
    path::{Path, PathBuf},
    str::FromStr,
};

use base64::{Engine, engine::general_purpose::STANDARD_NO_PAD as B64};
use chacha20poly1305::{
    KeyInit, XChaCha20Poly1305, XNonce,
    aead::{Aead, Payload},
};
use ring::rand::{SecureRandom, SystemRandom};
use secrecy::{ExposeSecret, SecretBox, SecretString};
use serde_json::Value;
use zeroize::Zeroizing;

/// Env var naming the master key file (a path, never the key itself).
pub const MASTER_KEY_FILE_VAR: &str = "APERTURE_MASTER_KEY_FILE";
/// Default: the Docker secret `aperture_master_key`.
pub const DEFAULT_MASTER_KEY_FILE: &str = "/run/secrets/aperture_master_key";
/// Envelope version prefix of encrypted DB values.
pub const ENVELOPE_V1: &str = "v1:";
const HKDF_SALT: &[u8] = b"aperture/db/v1";
const HKDF_INFO: &[u8] = b"aperture db fields v1";
const NONCE_LEN: usize = 24;
/// Largest master key file read (an identity line plus comments is ~200 bytes).
const MAX_KEY_FILE: u64 = 16 * 1024;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum VaultError {
    #[error("the master key file could not be read ({0})")]
    Unreadable(String),
    #[error("the master key file does not contain an age identity (AGE-SECRET-KEY-1...)")]
    Invalid,
    #[error("the master key file must not be inside the state directory ({0})")]
    InsideStateDir(String),
    #[error("encryption failed")]
    Encrypt,
    /// Wrong key, corrupted data, or a value moved between columns.
    #[error("decryption failed (wrong master key or corrupted data)")]
    Decrypt,
    #[error("not an encrypted value")]
    NotEnvelope,
}

/// The age X25519 master identity plus the derived DB field cipher.
pub struct MasterKey {
    identity: age::x25519::Identity,
    recipient: age::x25519::Recipient,
    fields: FieldCipher,
}

impl fmt::Debug for MasterKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("MasterKey(<redacted>)")
    }
}

impl MasterKey {
    /// A new random identity (`aperture keygen`).
    pub fn generate() -> Self {
        Self::from_identity(age::x25519::Identity::generate())
    }

    fn from_identity(identity: age::x25519::Identity) -> Self {
        let recipient = identity.to_public();
        let fields = FieldCipher::derive(&identity);
        Self { identity, recipient, fields }
    }

    /// Parses an age identity file: `#` comments and blank lines, then one `AGE-SECRET-KEY-1...` line.
    pub fn parse(content: &str) -> Result<Self, VaultError> {
        let line = content
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with('#'))
            .ok_or(VaultError::Invalid)?;
        let identity = age::x25519::Identity::from_str(line).map_err(|_| VaultError::Invalid)?;
        Ok(Self::from_identity(identity))
    }

    /// Reads the key file. `Ok(None)` when it does not exist (encryption off).
    pub fn load(path: &Path) -> Result<Option<Self>, VaultError> {
        let f = match std::fs::File::open(path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(VaultError::Unreadable(format!("{:?}", e.kind()))),
        };
        let mut buf = Zeroizing::new(String::new());
        f.take(MAX_KEY_FILE)
            .read_to_string(&mut buf)
            .map_err(|e| VaultError::Unreadable(format!("{:?}", e.kind())))?;
        Self::parse(&buf).map(Some)
    }

    /// Loads the key named by `get(APERTURE_MASTER_KEY_FILE)` (or the default path), refusing a
    /// path inside `state_dir`.
    pub fn load_configured(path: &Path, state_dir: &Path) -> Result<Option<Self>, VaultError> {
        if is_inside(path, state_dir) {
            return Err(VaultError::InsideStateDir(path.display().to_string()));
        }
        Self::load(path)
    }

    /// The identity in age's text format (for `aperture keygen` only).
    pub fn identity_string(&self) -> SecretString {
        self.identity.to_string()
    }

    /// The public recipient (`age1...`), safe to show.
    pub fn recipient(&self) -> String {
        self.recipient.to_string()
    }

    /// age-encrypts `plaintext` to this key.
    pub fn encrypt(&self, plaintext: &[u8]) -> Result<Vec<u8>, VaultError> {
        age::encrypt(&self.recipient, plaintext).map_err(|_| VaultError::Encrypt)
    }

    /// Decrypts an age file encrypted to this key.
    pub fn decrypt(&self, ciphertext: &[u8]) -> Result<Zeroizing<Vec<u8>>, VaultError> {
        age::decrypt(&self.identity, ciphertext).map(Zeroizing::new).map_err(|_| VaultError::Decrypt)
    }

    /// The DB field cipher derived from this key.
    pub fn fields(&self) -> &FieldCipher {
        &self.fields
    }
}

/// The configured master key path (`APERTURE_MASTER_KEY_FILE` or the default).
pub fn configured_path(get: &impl Fn(&str) -> Option<String>) -> PathBuf {
    PathBuf::from(get(MASTER_KEY_FILE_VAR).unwrap_or_else(|| DEFAULT_MASTER_KEY_FILE.into()))
}

fn is_inside(path: &Path, dir: &Path) -> bool {
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let file = match path.parent() {
        Some(parent) => canon(parent).join(path.file_name().unwrap_or_default()),
        None => canon(path),
    };
    file.starts_with(canon(dir))
}

/// XChaCha20-Poly1305 for DB fields, keyed by HKDF-SHA256(master identity).
pub struct FieldCipher {
    key: SecretBox<[u8; 32]>,
}

impl fmt::Debug for FieldCipher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("FieldCipher(<redacted>)")
    }
}

impl FieldCipher {
    fn derive(identity: &age::x25519::Identity) -> Self {
        let ikm = identity.to_string();
        let hk = hkdf::Hkdf::<sha2::Sha256>::new(Some(HKDF_SALT), ikm.expose_secret().as_bytes());
        let mut key = SecretBox::new(Box::new([0u8; 32]));
        hk.expand(HKDF_INFO, secrecy::ExposeSecretMut::expose_secret_mut(&mut key)).expect("32 bytes is a valid HKDF-SHA256 length");
        Self { key }
    }

    fn cipher(&self) -> XChaCha20Poly1305 {
        XChaCha20Poly1305::new(&(*self.key.expose_secret()).into())
    }

    /// Encrypts `plaintext` for the column `aad` into a `v1:` envelope.
    pub fn seal(&self, aad: &str, plaintext: &[u8]) -> Result<String, VaultError> {
        let mut nonce = [0u8; NONCE_LEN];
        SystemRandom::new().fill(&mut nonce).map_err(|_| VaultError::Encrypt)?;
        let ct = self
            .cipher()
            .encrypt(&XNonce::from(nonce), Payload { msg: plaintext, aad: aad.as_bytes() })
            .map_err(|_| VaultError::Encrypt)?;
        let mut out = Vec::with_capacity(NONCE_LEN + ct.len());
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&ct);
        Ok(format!("{ENVELOPE_V1}{}", B64.encode(out)))
    }

    /// Decrypts a `v1:` envelope sealed for the column `aad`.
    pub fn open(&self, aad: &str, envelope: &str) -> Result<Zeroizing<Vec<u8>>, VaultError> {
        let b64 = envelope.strip_prefix(ENVELOPE_V1).ok_or(VaultError::NotEnvelope)?;
        let raw = B64.decode(b64).map_err(|_| VaultError::Decrypt)?;
        if raw.len() < NONCE_LEN + 16 {
            return Err(VaultError::Decrypt);
        }
        let (nonce, ct) = raw.split_at(NONCE_LEN);
        let nonce: [u8; NONCE_LEN] = nonce.try_into().map_err(|_| VaultError::Decrypt)?;
        self.cipher()
            .decrypt(&XNonce::from(nonce), Payload { msg: ct, aad: aad.as_bytes() })
            .map(Zeroizing::new)
            .map_err(|_| VaultError::Decrypt)
    }

    /// Encrypts text for a `text` column.
    pub fn seal_str(&self, aad: &str, s: &str) -> Result<String, VaultError> {
        self.seal(aad, s.as_bytes())
    }

    /// Decrypts a `text` column; legacy plaintext (no envelope) is returned unchanged.
    pub fn open_str(&self, aad: &str, s: &str) -> Result<String, VaultError> {
        if !is_envelope(s) {
            return Ok(s.to_string());
        }
        let b = self.open(aad, s)?;
        String::from_utf8(b.to_vec()).map_err(|_| VaultError::Decrypt)
    }

    /// Encrypts JSON for a `jsonb` column: the envelope stored as a JSON string.
    pub fn seal_json(&self, aad: &str, v: &Value) -> Result<Value, VaultError> {
        let s = Zeroizing::new(serde_json::to_vec(v).map_err(|_| VaultError::Encrypt)?);
        self.seal(aad, &s).map(Value::String)
    }

    /// Decrypts a `jsonb` column; legacy plaintext JSON (not an envelope string) is returned unchanged.
    pub fn open_json(&self, aad: &str, v: &Value) -> Result<Value, VaultError> {
        match v.as_str() {
            Some(s) if is_envelope(s) => {
                let b = self.open(aad, s)?;
                serde_json::from_slice(&b).map_err(|_| VaultError::Decrypt)
            }
            _ => Ok(v.clone()),
        }
    }
}

/// True for a `v1:` envelope.
pub fn is_envelope(s: &str) -> bool {
    s.starts_with(ENVELOPE_V1)
}

/// True for a `jsonb` value holding an envelope.
pub fn is_envelope_json(v: &Value) -> bool {
    v.as_str().is_some_and(is_envelope)
}

/// `encryption` in `GET /api/v1/security` (`EncryptionStatus` in docs/API.md).
#[derive(serde::Serialize, Clone, Debug, PartialEq, Eq, utoipa::ToSchema)]
pub struct EncryptionStatus {
    /// The master key is loaded: `secrets.age`, Ion history and raw Tesla JSON are encrypted.
    pub at_rest: bool,
    /// The age identity at `APERTURE_MASTER_KEY_FILE`.
    #[schema(pattern = "^(present|missing)$", example = "present")]
    pub master_key: &'static str,
    /// Secrets file format (age X25519).
    #[schema(pattern = "^age$", example = "age")]
    pub scheme: &'static str,
    /// A legacy plaintext `secrets.env` is waiting for a master key.
    pub plaintext_pending: bool,
    /// Ion conversations are stored (encrypted).
    pub ion_history: bool,
    /// Raw Tesla charging-history JSON is stored (encrypted).
    pub tesla_raw_json: bool,
}

impl EncryptionStatus {
    pub fn new(key_present: bool, plaintext_pending: bool) -> Self {
        Self {
            at_rest: key_present,
            master_key: if key_present { "present" } else { "missing" },
            scheme: "age",
            plaintext_pending,
            ion_history: key_present,
            tesla_raw_json: key_present,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_identity_file_and_reject_garbage() {
        let k = MasterKey::generate();
        let text = format!("# created: test\n# public key: {}\n{}\n", k.recipient(), k.identity_string().expose_secret());
        let k2 = MasterKey::parse(&text).unwrap();
        assert_eq!(k.recipient(), k2.recipient());
        assert_eq!(MasterKey::parse("# only comments\n").unwrap_err(), VaultError::Invalid);
        assert_eq!(MasterKey::parse("AGE-SECRET-KEY-1NOTVALID").unwrap_err(), VaultError::Invalid);
        assert_eq!(format!("{k:?}"), "MasterKey(<redacted>)");
        assert_eq!(format!("{:?}", k.fields()), "FieldCipher(<redacted>)");
    }

    #[test]
    fn age_roundtrip_and_wrong_key() {
        let k = MasterKey::generate();
        let ct = k.encrypt(b"APERTURE_ANTHROPIC_API_KEY=sk-ant-test-xxxxxxxxxxxxxxxx\n").unwrap();
        assert!(!String::from_utf8_lossy(&ct).contains("sk-ant-test"));
        assert_eq!(&k.decrypt(&ct).unwrap()[..], b"APERTURE_ANTHROPIC_API_KEY=sk-ant-test-xxxxxxxxxxxxxxxx\n");
        assert_eq!(MasterKey::generate().decrypt(&ct).unwrap_err(), VaultError::Decrypt);
    }

    #[test]
    fn field_envelope_roundtrip_aad_and_tamper() {
        let k = MasterKey::generate();
        let f = k.fields();
        let a = f.seal_str("t.c", "hello").unwrap();
        let b = f.seal_str("t.c", "hello").unwrap();
        assert!(a.starts_with("v1:") && a != b, "random nonce per value");
        assert_eq!(f.open_str("t.c", &a).unwrap(), "hello");
        assert_eq!(f.open_str("other.col", &a).unwrap_err(), VaultError::Decrypt, "AAD binds the column");
        let mut bad = a.clone().into_bytes();
        let n = bad.len() - 3;
        bad[n] = if bad[n] == b'A' { b'B' } else { b'A' };
        assert_eq!(f.open_str("t.c", std::str::from_utf8(&bad).unwrap()).unwrap_err(), VaultError::Decrypt);
        assert_eq!(MasterKey::generate().fields().open_str("t.c", &a).unwrap_err(), VaultError::Decrypt);
        // Legacy plaintext passes through.
        assert_eq!(f.open_str("t.c", "plain").unwrap(), "plain");
        let v = serde_json::json!([{"type": "text", "text": "secret question"}]);
        let s = f.seal_json("j", &v).unwrap();
        assert!(is_envelope_json(&s) && !s.to_string().contains("secret question"));
        assert_eq!(f.open_json("j", &s).unwrap(), v);
        assert_eq!(f.open_json("j", &v).unwrap(), v);
        // Same identity → same field key (restart), different identity → different key.
        let k2 = MasterKey::parse(k.identity_string().expose_secret()).unwrap();
        assert_eq!(k2.fields().open_str("t.c", &a).unwrap(), "hello");
    }

    #[test]
    fn load_missing_and_inside_state_dir() {
        let dir = tempfile::tempdir().unwrap();
        assert!(MasterKey::load(&dir.path().join("nope")).unwrap().is_none());
        let p = dir.path().join("master.key");
        std::fs::write(&p, MasterKey::generate().identity_string().expose_secret()).unwrap();
        assert!(MasterKey::load(&p).unwrap().is_some());
        let state = dir.path();
        assert!(matches!(MasterKey::load_configured(&p, state), Err(VaultError::InsideStateDir(_))));
        let other = tempfile::tempdir().unwrap();
        assert!(MasterKey::load_configured(&p, other.path()).unwrap().is_some());
    }
}
