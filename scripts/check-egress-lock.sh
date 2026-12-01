#!/usr/bin/env bash
# Checks that backend/src/egress.rs and its external allowlist match security/egress.lock.
#
#   scripts/check-egress-lock.sh           # verify (pre-commit hook, CI job egress-integrity)
#   scripts/check-egress-lock.sh --update  # rewrite the lock after an intended policy change
#
# Any change to egress.rs needs a lock update, which CODEOWNERS routes to the owner for review.
# The fingerprint is the same value the binary logs at startup and reports in
# /api/v1/health (egress.fingerprint); it must match build.rs and egress::fingerprint_of.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SRC="$ROOT/backend/src/egress.rs"
LOCK="$ROOT/security/egress.lock"

sha256() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum | cut -d' ' -f1; else shasum -a 256 | cut -d' ' -f1; fi
}

# `("key", "host"),` lines between the markers -> `key host`.
allowlist() {
  awk '
    /^\/\/ egress-allowlist:begin$/ { on = 1; next }
    /^\/\/ egress-allowlist:end$/   { on = 0; found = 1 }
    on && /^[[:space:]]*\("/ {
      line = $0
      gsub(/^[[:space:]]*\("/, "", line); gsub(/"\),[[:space:]]*$/, "", line); sub(/", "/, " ", line)
      print line
    }
    END { if (!found) exit 1 }
  ' "$SRC"
}

src_sha="$(sha256 < "$SRC")"
entries="$(allowlist)" || { echo "egress-lock: allowlist markers missing in $SRC" >&2; exit 1; }
[ -n "$entries" ] || { echo "egress-lock: empty allowlist in $SRC" >&2; exit 1; }
fingerprint="$( { printf 'aperture-egress-v1\n%s\n' "$src_sha"; printf '%s\n' "$entries"; } | sha256 )"

expected="$(
  echo "# Integrity lock for Aperture's egress policy (docs/NETWORK.md). Do not edit by hand:"
  echo "# run scripts/check-egress-lock.sh --update and get the change reviewed by the owner."
  echo "source-sha256 $src_sha"
  echo "fingerprint $fingerprint"
  printf '%s\n' "$entries" | sed 's/^/allow /'
)"

if [ "${1:-}" = "--update" ]; then
  mkdir -p "$(dirname "$LOCK")"
  printf '%s\n' "$expected" > "$LOCK"
  echo "egress-lock: updated security/egress.lock (fingerprint $fingerprint)"
  exit 0
fi

if [ ! -f "$LOCK" ] || [ "$(cat "$LOCK")" != "$expected" ]; then
  echo "egress-lock: backend/src/egress.rs or its allowlist does not match security/egress.lock." >&2
  echo "  If this change to the network policy is intended, run scripts/check-egress-lock.sh --update" >&2
  echo "  and commit the lock; the owner must review it (CODEOWNERS)." >&2
  if [ -f "$LOCK" ]; then diff <(printf '%s\n' "$expected") "$LOCK" >&2 || true; fi
  exit 1
fi
echo "egress-lock: ok (fingerprint $fingerprint)"
