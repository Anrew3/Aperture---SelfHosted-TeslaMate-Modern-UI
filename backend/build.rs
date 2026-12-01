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
}
