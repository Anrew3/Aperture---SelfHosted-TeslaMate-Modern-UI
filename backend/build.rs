//! Chooses the folder that rust-embed bundles as the SPA.
//!
//! If `../web/dist/index.html` exists, that folder is embedded. Otherwise a
//! placeholder folder is generated in `OUT_DIR`, so the backend builds without
//! the frontend (and without writing into `web/`).
use std::{env, fs, path::PathBuf};

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let dist = manifest.join("../web/dist");
    println!("cargo:rerun-if-changed=../web/dist");
    println!("cargo:rerun-if-env-changed=APERTURE_WEB_DIST");

    let folder = if let Ok(custom) = env::var("APERTURE_WEB_DIST") {
        PathBuf::from(custom)
    } else if dist.join("index.html").is_file() {
        dist.canonicalize().unwrap_or(dist)
    } else {
        let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("placeholder-dist");
        fs::create_dir_all(&out).unwrap();
        fs::write(
            out.join("index.html"),
            "<!doctype html><html><head><meta charset=\"utf-8\"><title>Aperture</title></head>\
             <body><p>Aperture backend is running. The web UI was not built into this binary \
             (build <code>web/</code> first).</p></body></html>\n",
        )
        .unwrap();
        out
    };
    println!("cargo:rustc-env=APERTURE_EMBED_DIR={}", folder.display());

    egress_fingerprint(&manifest);
}

/// Embeds the egress policy fingerprint (docs/NETWORK.md):
/// `sha256("aperture-egress-v1\n" + sha256(src/egress.rs) + "\n" + "key host\n"…)`.
/// Must match `egress::fingerprint_of` and scripts/check-egress-lock.sh.
fn egress_fingerprint(manifest: &std::path::Path) {
    use sha2::{Digest, Sha256};
    let path = manifest.join("src/egress.rs");
    println!("cargo:rerun-if-changed=src/egress.rs");
    let src = fs::read(&path).expect("read src/egress.rs");
    let hex = |d: &[u8]| d.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let src_sha = hex(&Sha256::digest(&src));

    let text = String::from_utf8(src).expect("egress.rs is UTF-8");
    let body = text
        .split_once("// egress-allowlist:begin\n")
        .and_then(|(_, rest)| rest.split_once("// egress-allowlist:end"))
        .map(|(b, _)| b)
        .expect("egress.rs must contain the egress-allowlist markers");
    let mut entries = Vec::new();
    for line in body.lines().map(str::trim) {
        if line.starts_with("pub const EXTERNAL_ALLOWLIST") || line == "];" || line.is_empty() {
            continue;
        }
        let pair = line
            .strip_prefix("(\"")
            .and_then(|l| l.strip_suffix("\"),"))
            .and_then(|l| l.split_once("\", \""))
            .unwrap_or_else(|| panic!("unexpected line in the egress allowlist: {line}"));
        entries.push(pair);
    }
    assert!(!entries.is_empty(), "empty egress allowlist");

    let mut h = Sha256::new();
    h.update(format!("aperture-egress-v1\n{src_sha}\n"));
    for (k, v) in &entries {
        h.update(format!("{k} {v}\n"));
    }
    println!("cargo:rustc-env=APERTURE_EGRESS_SRC_SHA256={src_sha}");
    println!("cargo:rustc-env=APERTURE_EGRESS_FINGERPRINT={}", hex(&h.finalize()));
}
