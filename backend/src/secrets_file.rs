//! `$APERTURE_STATE_DIR/secrets.env`: secrets entered in the UI, stored like
//! env vars on a small writable volume (never in the database).
//!
//! * Strict `KEY=VALUE` lines; blank lines and `#` comments are allowed.
//!   Nothing is ever sourced or executed. Quotes, `export`, spaces around `=`
//!   and control characters are rejected (the line is ignored with a warning
//!   that never contains the value).
//! * Only known keys are loaded into the overlay; other syntactically valid
//!   lines are preserved verbatim on rewrite.
//! * Writes are atomic (temp file in the same dir + rename) with mode 0600.
//! * A real process env var always wins over this file (see `Config`).

use std::{
    collections::HashMap,
    fmt,
    io::Write,
    path::{Path, PathBuf},
    sync::RwLock,
};

pub const FILE_NAME: &str = "secrets.env";
pub const DCFC_API_KEY: &str = "APERTURE_DCFC_API_KEY";
/// EIA Open Data API key (weekly fuel prices).
pub const EIA_API_KEY: &str = "APERTURE_EIA_API_KEY";
pub const NOTIFY_URL: &str = "APERTURE_NOTIFY_URL";
pub const NOTIFY_TOKEN: &str = "APERTURE_NOTIFY_TOKEN";
pub const ANTHROPIC_API_KEY: &str = "APERTURE_ANTHROPIC_API_KEY";
pub const OPENAI_API_KEY: &str = "APERTURE_OPENAI_API_KEY";
pub const GEMINI_API_KEY: &str = "APERTURE_GEMINI_API_KEY";
/// Optional key for a local OpenAI-compatible server.
pub const LOCAL_AI_API_KEY: &str = "APERTURE_LOCAL_AI_API_KEY";
/// The AI provider keys (Ion).
pub const AI_KEYS: [&str; 4] = [ANTHROPIC_API_KEY, OPENAI_API_KEY, GEMINI_API_KEY, LOCAL_AI_API_KEY];
/// Tesla Fleet connection: MyTeslaMate API token (static).
pub const MYTESLAMATE_TOKEN: &str = "APERTURE_MYTESLAMATE_TOKEN";
/// Tesla Fleet connection: Teslemetry access token (static).
pub const TESLEMETRY_TOKEN: &str = "APERTURE_TESLEMETRY_TOKEN";
/// Tesla Fleet connection (Tesla direct): the OAuth refresh token. Single-use: rotated on every refresh.
pub const TESLA_REFRESH_TOKEN: &str = "APERTURE_TESLA_REFRESH_TOKEN";
/// Which env-provided refresh token the rotated one in this file descends from (sha256 prefix, not a secret).
pub const TESLA_REFRESH_SEED: &str = "APERTURE_TESLA_REFRESH_SEED";
/// The Tesla Fleet token variables (provider tokens).
pub const FLEET_KEYS: [&str; 3] = [MYTESLAMATE_TOKEN, TESLEMETRY_TOKEN, TESLA_REFRESH_TOKEN];
const KNOWN_KEYS: &[&str] = &[
    DCFC_API_KEY, EIA_API_KEY, NOTIFY_URL, NOTIFY_TOKEN, ANTHROPIC_API_KEY, OPENAI_API_KEY, GEMINI_API_KEY, LOCAL_AI_API_KEY,
    MYTESLAMATE_TOKEN, TESLEMETRY_TOKEN, TESLA_REFRESH_TOKEN, TESLA_REFRESH_SEED,
];

/// A secret string whose `Debug`/`Display` never reveal it.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(s: impl Into<String>) -> Self {
        Self(s.into())
    }
    pub fn expose(&self) -> &str {
        &self.0
    }
    /// Last four characters, for display only.
    pub fn last4(&self) -> String {
        let n = self.0.chars().count();
        self.0.chars().skip(n.saturating_sub(4)).collect()
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum SecretsError {
    /// The state directory is missing or not writable.
    NotWritable,
    /// The value failed validation (message is safe to show; never echoes the value).
    Invalid(&'static str),
}

impl fmt::Display for SecretsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SecretsError::NotWritable => f.write_str("state directory is not writable"),
            SecretsError::Invalid(m) => f.write_str(m),
        }
    }
}

/// Validates a DCFC Tracker API key: `dcfc_` prefix, `[A-Za-z0-9_-]`, 12..=200 chars.
pub fn validate_dcfc_key(v: &str) -> Result<(), SecretsError> {
    if v.contains(['\n', '\r', '\0']) {
        return Err(SecretsError::Invalid("the API key must be a single line"));
    }
    if !v.starts_with("dcfc_") {
        return Err(SecretsError::Invalid("a DCFC Tracker API key starts with dcfc_"));
    }
    if !(12..=200).contains(&v.len()) {
        return Err(SecretsError::Invalid("the API key has an unexpected length"));
    }
    if !v.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Err(SecretsError::Invalid("the API key contains characters that are not allowed"));
    }
    Ok(())
}

/// Validates an EIA API key: `[A-Za-z0-9_-]`, 8..=128 chars (EIA issues 40-character keys).
pub fn validate_eia_key(v: &str) -> Result<(), SecretsError> {
    if v.contains(['\n', '\r', '\0']) {
        return Err(SecretsError::Invalid("the API key must be a single line"));
    }
    if !(8..=128).contains(&v.len()) {
        return Err(SecretsError::Invalid("the API key has an unexpected length"));
    }
    if !v.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Err(SecretsError::Invalid("the API key contains characters that are not allowed"));
    }
    Ok(())
}

/// Validates a notification target: `https://` (or `http://` for a LAN ntfy), ≤ 512 chars,
/// a host, no user-info, and nothing `secrets.env` cannot hold verbatim.
pub fn validate_notify_url(v: &str) -> Result<(), SecretsError> {
    let rest = v
        .strip_prefix("https://")
        .or_else(|| v.strip_prefix("http://"))
        .ok_or(SecretsError::Invalid("the URL must start with https:// (or http:// on your LAN)"))?;
    if v.len() > 512 {
        return Err(SecretsError::Invalid("the URL is too long"));
    }
    if v.chars().any(|c| c.is_control() || c.is_whitespace() || matches!(c, '"' | '\'' | '`' | '$' | '\\' | '<' | '>')) {
        return Err(SecretsError::Invalid("the URL contains characters that are not allowed"));
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains('@') {
        return Err(SecretsError::Invalid("put credentials in the token field, not in the URL"));
    }
    let host = match authority.rsplit_once(':') {
        Some((h, port)) if !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) => h,
        _ => authority,
    };
    if host.is_empty() || !host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '[' | ']' | ':')) {
        return Err(SecretsError::Invalid("the URL has no valid host"));
    }
    // Where it may point (private Docker network only) is the egress guard's job:
    // `egress::validate_internal_url` at save time, `egress::internal` at connect time.
    Ok(())
}

/// Host (and port) of a notification URL, for display only: never the path,
/// which can be a secret ntfy topic.
pub fn url_host(v: &str) -> Option<String> {
    let rest = v.strip_prefix("https://").or_else(|| v.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    (!authority.is_empty()).then(|| authority.to_string())
}

/// Validates an optional bearer token: 8..=256 chars of `[A-Za-z0-9._~+/=:-]`.
pub fn validate_notify_token(v: &str) -> Result<(), SecretsError> {
    if !(8..=256).contains(&v.len()) {
        return Err(SecretsError::Invalid("the token must be 8 to 256 characters"));
    }
    if !v.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '~' | '+' | '/' | '=' | ':' | '-')) {
        return Err(SecretsError::Invalid("the token contains characters that are not allowed"));
    }
    Ok(())
}

/// Validates an Anthropic API key: `sk-ant-` prefix, `[A-Za-z0-9_-]`, 20..=300 chars.
pub fn validate_anthropic_key(v: &str) -> Result<(), SecretsError> {
    if v.contains(['\n', '\r', '\0']) {
        return Err(SecretsError::Invalid("the API key must be a single line"));
    }
    if !v.starts_with("sk-ant-") {
        return Err(SecretsError::Invalid("an Anthropic API key starts with sk-ant-"));
    }
    if !(20..=300).contains(&v.len()) {
        return Err(SecretsError::Invalid("the API key has an unexpected length"));
    }
    if !v.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Err(SecretsError::Invalid("the API key contains characters that are not allowed"));
    }
    Ok(())
}

/// Validates an AI provider key for `var` (one of [`AI_KEYS`]).
pub fn validate_ai_key(var: &str, v: &str) -> Result<(), SecretsError> {
    if var == ANTHROPIC_API_KEY {
        return validate_anthropic_key(v);
    }
    if v.contains(['\n', '\r', '\0']) {
        return Err(SecretsError::Invalid("the API key must be a single line"));
    }
    if var == OPENAI_API_KEY && !v.starts_with("sk-") {
        return Err(SecretsError::Invalid("an OpenAI API key starts with sk-"));
    }
    let min = if var == LOCAL_AI_API_KEY { 1 } else { 20 };
    if !(min..=300).contains(&v.len()) {
        return Err(SecretsError::Invalid("the API key has an unexpected length"));
    }
    if !v.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')) {
        return Err(SecretsError::Invalid("the API key contains characters that are not allowed"));
    }
    Ok(())
}

/// Validates a Tesla Fleet token (provider API token or Tesla OAuth refresh token):
/// 8..=4096 characters of `[A-Za-z0-9._~+/=:-]` (JWTs and UUID-style tokens).
pub fn validate_fleet_token(v: &str) -> Result<(), SecretsError> {
    if v.contains(['\n', '\r', '\0']) {
        return Err(SecretsError::Invalid("the token must be a single line"));
    }
    if !(8..=4096).contains(&v.len()) {
        return Err(SecretsError::Invalid("the token has an unexpected length"));
    }
    if !v.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '~' | '+' | '/' | '=' | ':' | '-')) {
        return Err(SecretsError::Invalid("the token contains characters that are not allowed"));
    }
    Ok(())
}

fn validate_seed(v: &str) -> Result<(), SecretsError> {
    if v.len() == 16 && v.chars().all(|c| c.is_ascii_hexdigit()) { Ok(()) } else { Err(SecretsError::Invalid("invalid seed")) }
}

fn validate_known(key: &str, value: &str) -> Result<(), SecretsError> {
    match key {
        k if FLEET_KEYS.contains(&k) => validate_fleet_token(value),
        TESLA_REFRESH_SEED => validate_seed(value),
        DCFC_API_KEY => validate_dcfc_key(value),
        EIA_API_KEY => validate_eia_key(value),
        NOTIFY_URL => validate_notify_url(value),
        NOTIFY_TOKEN => validate_notify_token(value),
        k if AI_KEYS.contains(&k) => validate_ai_key(k, value),
        _ => Err(SecretsError::Invalid("unknown key")),
    }
}

fn valid_name(k: &str) -> bool {
    let mut c = k.chars();
    matches!(c.next(), Some('A'..='Z')) && c.all(|ch| ch.is_ascii_uppercase() || ch.is_ascii_digit() || ch == '_')
}

#[derive(Debug, PartialEq, Eq)]
pub enum Line {
    Blank(String),
    Pair(String, String),
}

/// Parses one line strictly. `Err` carries a reason (never the value).
pub fn parse_line(line: &str) -> Result<Line, &'static str> {
    let t = line.trim();
    if t.is_empty() || t.starts_with('#') {
        return Ok(Line::Blank(line.to_string()));
    }
    let Some((k, v)) = line.split_once('=') else { return Err("missing '='") };
    if !valid_name(k) {
        return Err("invalid key name");
    }
    if v.is_empty() {
        return Err("empty value");
    }
    if v.chars().any(|c| c.is_control() || c.is_whitespace() || matches!(c, '"' | '\'' | '`' | '$' | '\\')) {
        return Err("value contains whitespace, quotes or shell characters");
    }
    Ok(Line::Pair(k.to_string(), v.to_string()))
}

/// Parses a whole file: returns the lines to keep and the known, valid pairs.
pub fn parse(content: &str) -> (Vec<Line>, HashMap<String, String>) {
    let mut lines = Vec::new();
    let mut known = HashMap::new();
    for (i, raw) in content.lines().enumerate() {
        match parse_line(raw) {
            Ok(Line::Pair(k, v)) => {
                if KNOWN_KEYS.contains(&k.as_str()) {
                    match validate_known(&k, &v) {
                        Ok(()) => {
                            known.insert(k.clone(), v.clone());
                        }
                        Err(e) => tracing::warn!(line = i + 1, key = %k, reason = %e, "ignoring invalid value in secrets.env"),
                    }
                }
                lines.push(Line::Pair(k, v));
            }
            Ok(blank) => lines.push(blank),
            Err(reason) => tracing::warn!(line = i + 1, reason, "ignoring malformed line in secrets.env"),
        }
    }
    (lines, known)
}

fn render(lines: &[Line]) -> String {
    let mut s = String::new();
    for l in lines {
        match l {
            Line::Blank(b) => s.push_str(b),
            Line::Pair(k, v) => {
                s.push_str(k);
                s.push('=');
                s.push_str(v);
            }
        }
        s.push('\n');
    }
    s
}

/// The env-style overlay loaded from `secrets.env`.
pub struct SecretsFile {
    dir: PathBuf,
    overlay: RwLock<HashMap<String, String>>,
    /// Serialises writers (a std mutex: all file I/O here is short and blocking).
    write_lock: std::sync::Mutex<()>,
}

impl fmt::Debug for SecretsFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SecretsFile").field("dir", &self.dir).field("keys", &self.overlay.read().map(|m| m.len()).unwrap_or(0)).finish()
    }
}

impl SecretsFile {
    /// Opens the state dir and loads `secrets.env` if present.
    pub fn open(dir: impl Into<PathBuf>) -> Self {
        let s = Self { dir: dir.into(), overlay: RwLock::new(HashMap::new()), write_lock: std::sync::Mutex::new(()) };
        s.reload();
        s
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn path(&self) -> PathBuf {
        self.dir.join(FILE_NAME)
    }

    /// Re-reads the file into the overlay (missing file → empty overlay).
    pub fn reload(&self) {
        let known = match std::fs::read_to_string(self.path()) {
            Ok(c) => parse(&c).1,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => HashMap::new(),
            Err(e) => {
                tracing::warn!(error = %e.kind(), "could not read secrets.env");
                HashMap::new()
            }
        };
        if let Ok(mut m) = self.overlay.write() {
            *m = known;
        }
    }

    pub fn get(&self, key: &str) -> Option<Secret> {
        self.overlay.read().ok()?.get(key).cloned().map(Secret::new)
    }

    /// True when the directory exists and a file can be created in it.
    pub fn is_writable(&self) -> bool {
        tempfile::Builder::new().prefix(".probe-").tempfile_in(&self.dir).is_ok()
    }

    /// Sets (`Some`) or removes (`None`) a known key, rewriting the file atomically.
    pub fn set(&self, key: &str, value: Option<&str>) -> Result<(), SecretsError> {
        if !KNOWN_KEYS.contains(&key) {
            return Err(SecretsError::Invalid("unknown key"));
        }
        if let Some(v) = value {
            validate_known(key, v)?;
        }
        let _g = self.write_lock.lock().map_err(|_| SecretsError::NotWritable)?;
        let mut lines = match std::fs::read_to_string(self.path()) {
            Ok(c) => parse(&c).0,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(_) => return Err(SecretsError::NotWritable),
        };
        lines.retain(|l| !matches!(l, Line::Pair(k, _) if k == key));
        if let Some(v) = value {
            lines.push(Line::Pair(key.to_string(), v.to_string()));
        }
        let empty = lines.iter().all(|l| matches!(l, Line::Blank(b) if b.trim().is_empty()));
        if empty {
            match std::fs::remove_file(self.path()) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => return Err(SecretsError::NotWritable),
            }
        } else {
            self.write_atomic(&render(&lines)).map_err(|e| {
                tracing::warn!(error = %e.kind(), "could not write secrets.env");
                SecretsError::NotWritable
            })?;
        }
        drop(_g);
        self.reload();
        Ok(())
    }

    /// Sets or removes several known keys in one atomic rewrite (all or nothing).
    pub fn set_many(&self, pairs: &[(&str, Option<&str>)]) -> Result<(), SecretsError> {
        for (key, value) in pairs {
            if !KNOWN_KEYS.contains(key) {
                return Err(SecretsError::Invalid("unknown key"));
            }
            if let Some(v) = value {
                validate_known(key, v)?;
            }
        }
        let _g = self.write_lock.lock().map_err(|_| SecretsError::NotWritable)?;
        let mut lines = match std::fs::read_to_string(self.path()) {
            Ok(c) => parse(&c).0,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(_) => return Err(SecretsError::NotWritable),
        };
        for (key, value) in pairs {
            lines.retain(|l| !matches!(l, Line::Pair(k, _) if k == key));
            if let Some(v) = value {
                lines.push(Line::Pair(key.to_string(), v.to_string()));
            }
        }
        let empty = lines.iter().all(|l| matches!(l, Line::Blank(b) if b.trim().is_empty()));
        if empty {
            match std::fs::remove_file(self.path()) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => return Err(SecretsError::NotWritable),
            }
        } else {
            self.write_atomic(&render(&lines)).map_err(|e| {
                tracing::warn!(error = %e.kind(), "could not write secrets.env");
                SecretsError::NotWritable
            })?;
        }
        drop(_g);
        self.reload();
        Ok(())
    }

    fn write_atomic(&self, content: &str) -> std::io::Result<()> {
        let mut b = tempfile::Builder::new();
        b.prefix(".secrets-").suffix(".tmp");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            b.permissions(std::fs::Permissions::from_mode(0o600));
        }
        let mut tmp = b.tempfile_in(&self.dir)?;
        tmp.write_all(content.as_bytes())?;
        tmp.as_file().sync_all()?;
        tmp.persist(self.path()).map_err(|e| e.error)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "dcfc_test_xxxxxxxxxxxx";

    #[test]
    fn parser_rejects_bad_lines() {
        assert!(matches!(parse_line("# comment"), Ok(Line::Blank(_))));
        assert!(matches!(parse_line(""), Ok(Line::Blank(_))));
        assert_eq!(parse_line("FOO=bar"), Ok(Line::Pair("FOO".into(), "bar".into())));
        for bad in [
            "export FOO=bar", "FOO = bar", "FOO=\"bar\"", "FOO='bar'", "FOO=$(id)", "FOO=`id`", "FOO=a b", "foo=bar",
            "FOO", "FOO=", "1FOO=x", "FOO=a\\b", "FOO=a\tb",
        ] {
            assert!(parse_line(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn key_validation() {
        assert!(validate_dcfc_key(KEY).is_ok());
        assert!(validate_dcfc_key("other_prefix_notakey1").is_err());
        assert!(validate_dcfc_key("dcfc_short").is_err());
        assert!(validate_dcfc_key("dcfc_test_xxxx\nEVIL=1").is_err());
        assert!(validate_dcfc_key("dcfc_test_xxxx;rm -rf").is_err());
        assert!(validate_dcfc_key(&format!("dcfc_{}", "x".repeat(300))).is_err());
    }

    #[test]
    fn anthropic_key_validation() {
        assert!(validate_anthropic_key("sk-ant-test-xxxxxxxxxxxxxxxx").is_ok());
        assert!(validate_anthropic_key("sk-test-xxxxxxxxxxxxxxxxxxxx").is_err());
        assert!(validate_anthropic_key("sk-ant-x").is_err());
        assert!(validate_anthropic_key("sk-ant-test-xxxx\nEVIL=1xxxxx").is_err());
        assert!(validate_anthropic_key("sk-ant-test-xxxx xxxxxxxxxxx").is_err());
    }

    #[test]
    fn ai_key_validation() {
        assert!(validate_ai_key(OPENAI_API_KEY, "sk-test-xxxxxxxxxxxxxxxxxxxx").is_ok());
        assert!(validate_ai_key(OPENAI_API_KEY, "pk-test-xxxxxxxxxxxxxxxxxxxx").is_err());
        assert!(validate_ai_key(GEMINI_API_KEY, "test-gemini-key-xxxxxxxxxxxx").is_ok());
        assert!(validate_ai_key(GEMINI_API_KEY, "short").is_err());
        assert!(validate_ai_key(LOCAL_AI_API_KEY, "lm-studio").is_ok());
        assert!(validate_ai_key(LOCAL_AI_API_KEY, "a b").is_err());
    }

    #[test]
    fn parse_keeps_unknown_and_drops_invalid_known() {
        let (lines, known) = parse(&format!("# hi\nOTHER_KEY=1\n{DCFC_API_KEY}=not-a-key\nbad line\n{DCFC_API_KEY}={KEY}\n"));
        assert_eq!(known.get(DCFC_API_KEY).map(String::as_str), Some(KEY));
        assert!(!known.contains_key("OTHER_KEY"));
        assert_eq!(lines.len(), 4, "malformed line dropped");
    }

    #[test]
    fn roundtrip_save_load_clear() {
        let dir = tempfile::tempdir().unwrap();
        let s = SecretsFile::open(dir.path());
        assert!(s.get(DCFC_API_KEY).is_none());
        assert!(s.is_writable());
        s.set(DCFC_API_KEY, Some(KEY)).unwrap();
        assert_eq!(s.get(DCFC_API_KEY).unwrap().expose(), KEY);
        let path = dir.path().join(FILE_NAME);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), format!("{DCFC_API_KEY}={KEY}\n"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        // A fresh instance loads it (startup path).
        assert_eq!(SecretsFile::open(dir.path()).get(DCFC_API_KEY).unwrap().last4(), "xxxx");
        // Unknown lines survive a rewrite; clearing only removes our line.
        std::fs::write(&path, format!("OTHER_KEY=1\n{DCFC_API_KEY}={KEY}\n")).unwrap();
        s.reload();
        s.set(DCFC_API_KEY, None).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "OTHER_KEY=1\n");
        assert!(s.get(DCFC_API_KEY).is_none());
        // Clearing the last line removes the file.
        std::fs::write(&path, format!("{DCFC_API_KEY}={KEY}\n")).unwrap();
        s.reload();
        s.set(DCFC_API_KEY, None).unwrap();
        assert!(!path.exists());
        // Bad values never reach the file.
        assert!(matches!(s.set(DCFC_API_KEY, Some("dcfc_x\nB=1")), Err(SecretsError::Invalid(_))));
        assert!(!path.exists());
        assert!(matches!(s.set("PATH", Some("x")), Err(SecretsError::Invalid(_))));
    }

    #[test]
    fn notify_values() {
        for ok in [
            "http://ntfy/aperture-xyz",
            "http://ntfy:80/topic",
            "http://10.0.0.12:8080/topic",
            "http://172.18.0.5/t",
            "http://192.168.1.20/t",
            "http://[fd00::12]:8080/t",
            "https://hooks.internal/a/b?x=1&y=2",
            "http://n8n.home.arpa/webhook/abc",
        ] {
            assert!(validate_notify_url(ok).is_ok(), "{ok}");
        }
        for bad in [
            "ntfy/topic",
            "ftp://ntfy/x",
            "http://user:pw@ntfy/x",
            "http:///x",
            "http://ntfy/a b",
            "http://ntfy/$(id)",
            "http://ntfy/\"x",
            "http://ntfy/x\nB=1",
        ] {
            assert!(validate_notify_url(bad).is_err(), "{bad}");
        }
        assert_eq!(url_host("http://ntfy:8080/secret?x"), Some("ntfy:8080".into()));
        assert!(validate_notify_token("tk_abcdefgh12345").is_ok());
        assert!(validate_notify_token("short").is_err());
        assert!(validate_notify_token("has space in it").is_err());
        let dir = tempfile::tempdir().unwrap();
        let s = SecretsFile::open(dir.path());
        s.set(NOTIFY_URL, Some("http://ntfy/topic-abc")).unwrap();
        s.set(NOTIFY_TOKEN, Some("tk_abcdefgh12345")).unwrap();
        let s2 = SecretsFile::open(dir.path());
        assert_eq!(s2.get(NOTIFY_URL).unwrap().expose(), "http://ntfy/topic-abc");
        assert_eq!(s2.get(NOTIFY_TOKEN).unwrap().last4(), "2345");
    }

    #[test]
    fn fleet_tokens_and_set_many() {
        assert!(validate_fleet_token("test-token-0000-0000").is_ok());
        assert!(validate_fleet_token("eyJ0ZXN0IjoxfQ.eyJ0ZXN0IjoxfQ.c2lnbmF0dXJl").is_ok());
        assert!(validate_fleet_token("short").is_err());
        assert!(validate_fleet_token("test-token\nEVIL=1xx").is_err());
        assert!(validate_fleet_token("test token with spaces").is_err());
        assert!(validate_fleet_token(&"x".repeat(5000)).is_err());
        let dir = tempfile::tempdir().unwrap();
        let s = SecretsFile::open(dir.path());
        s.set_many(&[(TESLA_REFRESH_TOKEN, Some("rt-test-0000-aaaa")), (TESLA_REFRESH_SEED, Some("0123456789abcdef"))]).unwrap();
        assert_eq!(s.get(TESLA_REFRESH_TOKEN).unwrap().expose(), "rt-test-0000-aaaa");
        assert_eq!(s.get(TESLA_REFRESH_SEED).unwrap().expose(), "0123456789abcdef");
        // A bad value aborts the whole write.
        assert!(s.set_many(&[(TESLA_REFRESH_TOKEN, Some("rt-test-0000-bbbb")), (TESLA_REFRESH_SEED, Some("nothex"))]).is_err());
        assert_eq!(s.get(TESLA_REFRESH_TOKEN).unwrap().expose(), "rt-test-0000-aaaa");
        s.set_many(&[(TESLA_REFRESH_TOKEN, None), (TESLA_REFRESH_SEED, None)]).unwrap();
        assert!(!dir.path().join(FILE_NAME).exists());
    }

    #[test]
    fn unwritable_dir() {
        let s = SecretsFile::open("/nonexistent-aperture-state-dir");
        assert!(!s.is_writable());
        assert_eq!(s.set(DCFC_API_KEY, Some(KEY)), Err(SecretsError::NotWritable));
    }

    #[test]
    fn secret_debug_is_redacted() {
        let k = Secret::new(KEY);
        assert_eq!(format!("{k:?}"), "<redacted>");
        assert_eq!(k.last4(), "xxxx");
    }
}
