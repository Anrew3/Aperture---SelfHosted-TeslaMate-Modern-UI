#!/usr/bin/env bash
# Checks that backend/src/egress.rs and its external allowlist match security/egress.lock,
# and that the aperture-egress proxy (egress-proxy/: source, manifest, lockfile, Dockerfile and
# example allowlist) matches its `proxy-file` lines. The proxy's example allowlist must be a
# subset of the egress.rs allowlist: the proxy may narrow the policy, never widen it.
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
# aperture-egress: every file that defines its behaviour, hashed one by one. Not part of the
# backend fingerprint, so build.rs and egress::fingerprint_of are unaffected.
proxy_files="$(cd "$ROOT" && { ls egress-proxy/src/*.rs; echo egress-proxy/Cargo.toml; echo egress-proxy/Cargo.lock
  echo egress-proxy/Dockerfile; echo egress-proxy/allowlist.example.toml; } | LC_ALL=C sort)"
proxy_lines=""
for f in $proxy_files; do
  [ -f "$ROOT/$f" ] || { echo "egress-lock: missing $f" >&2; exit 1; }
  proxy_lines="$proxy_lines$(printf 'proxy-file %s %s' "$(sha256 < "$ROOT/$f")" "$f")"$'\n'
done
# Quoted host strings inside `hosts = [ ... ]` of the example allowlist (comments stripped).
proxy_hosts="$(awk '
  /^hosts[[:space:]]*=/ { on = 1 }
  on {
    line = $0; sub(/#.*/, "", line)
    while (match(line, /"[^"]*"/)) { print substr(line, RSTART + 1, RLENGTH - 2); line = substr(line, RSTART + RLENGTH) }
  }
  on && /\]/ { exit }
' "$ROOT/egress-proxy/allowlist.example.toml")"
[ -n "$proxy_hosts" ] || { echo "egress-lock: no hosts in egress-proxy/allowlist.example.toml" >&2; exit 1; }
while IFS= read -r h; do
  printf '%s\n' "$entries" | awk -v h="$h" '$2 == h { found = 1 } END { exit !found }' || {
    echo "egress-lock: egress-proxy/allowlist.example.toml allows $h, which is not in the egress.rs allowlist" >&2
    exit 1
  }
done <<< "$proxy_hosts"

fingerprint="$( { printf 'aperture-egress-v1\n%s\n' "$src_sha"; printf '%s\n' "$entries"; } | sha256 )"

expected="$(
  echo "# Integrity lock for Aperture's egress policy (docs/NETWORK.md). Do not edit by hand:"
  echo "# run scripts/check-egress-lock.sh --update and get the change reviewed by the owner."
  echo "source-sha256 $src_sha"
  echo "fingerprint $fingerprint"
  printf '%s\n' "$entries" | sed 's/^/allow /'
  printf '%s' "$proxy_lines"
)"

if [ "${1:-}" = "--update" ]; then
  mkdir -p "$(dirname "$LOCK")"
  printf '%s\n' "$expected" > "$LOCK"
  echo "egress-lock: updated security/egress.lock (fingerprint $fingerprint)"
  exit 0
fi

if [ ! -f "$LOCK" ] || [ "$(cat "$LOCK")" != "$expected" ]; then
  echo "egress-lock: backend/src/egress.rs, its allowlist or egress-proxy/ does not match security/egress.lock." >&2
  echo "  If this change to the network policy is intended, run scripts/check-egress-lock.sh --update" >&2
  echo "  and commit the lock; the owner must review it (CODEOWNERS)." >&2
  if [ -f "$LOCK" ]; then diff <(printf '%s\n' "$expected") "$LOCK" >&2 || true; fi
  exit 1
fi
echo "egress-lock: ok (fingerprint $fingerprint)"
