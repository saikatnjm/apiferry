//! Brotli-compress the web app once, at build time (quality 11), so the server sends the
//! smallest files without compressing them again for every visitor. The copies go to
//! OUT_DIR, not web-dist: the desktop app bundles web-dist and doesn't need them.
use std::{fs, io::Write, path::Path};

fn main() {
    let src = Path::new("web-dist");
    println!("cargo:rerun-if-changed=web-dist");
    let out = Path::new(&std::env::var("OUT_DIR").unwrap()).join("br");
    let _ = fs::remove_dir_all(&out);
    fs::create_dir_all(&out).unwrap();
    if std::env::var_os("CARGO_FEATURE_WEB").is_none() {
        return; // no web app in this build (the desktop app's built-in server)
    }
    let Ok(dir) = fs::read_dir(src) else { return };
    for e in dir.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        let Ok(data) = fs::read(&p) else { continue };
        if !p.is_file() || data.len() < 1024 || !matches!(p.extension().and_then(|x| x.to_str()), Some("wasm" | "js" | "css" | "html")) {
            continue;
        }
        let mut buf = Vec::with_capacity(data.len() / 3);
        {
            let mut w = brotli::CompressorWriter::new(&mut buf, 64 * 1024, 11, 22);
            w.write_all(&data).unwrap();
        }
        fs::write(out.join(format!("{name}.br")), &buf).unwrap();
    }
}
