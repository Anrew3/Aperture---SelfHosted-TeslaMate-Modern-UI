//! One structured `key=value` line per event on stdout (logfmt).
//!
//! Only metadata is ever logged: host names that passed validation, the
//! decision, the reason, byte counts and durations. Never payloads, headers or
//! raw client input.

use std::{
    fmt::Write as _,
    io::Write as _,
    time::{SystemTime, UNIX_EPOCH},
};

pub enum V<'a> {
    S(&'a str),
    N(u64),
}

impl From<&'static str> for V<'static> {
    fn from(s: &'static str) -> Self {
        V::S(s)
    }
}

/// Formats one line (without the trailing newline). Values that are not plain
/// tokens are quoted with Rust's escaping, so a line can never be split.
pub fn format(fields: &[(&str, V<'_>)]) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let mut line = format!("ts={}.{:03}", now.as_secs(), now.subsec_millis());
    for (k, v) in fields {
        match v {
            V::N(n) => {
                let _ = write!(line, " {k}={n}");
            }
            V::S(s) if !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._:/[]".contains(&b)) => {
                let _ = write!(line, " {k}={s}");
            }
            V::S(s) => {
                let _ = write!(line, " {k}={s:?}");
            }
        }
    }
    line
}

pub fn emit(fields: &[(&str, V<'_>)]) {
    let mut line = format(fields);
    line.push('\n');
    let _ = std::io::stdout().lock().write_all(line.as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting() {
        let l = format(&[("event", "tunnel".into()), ("host", V::S("a b\n")), ("bytes", V::N(5))]);
        assert!(l.starts_with("ts="));
        assert!(l.ends_with(r#" event=tunnel host="a b\n" bytes=5"#), "{l}");
        assert!(!l.contains('\n'));
    }
}
