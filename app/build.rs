use std::fmt::Write;
use std::path::{Path, PathBuf};

fn main() {
    embed_resource::compile("mirage.rc", embed_resource::NONE).manifest_required().unwrap();
    println!("cargo:rerun-if-changed=mirage.rc");
    println!("cargo:rerun-if-changed=mirage.manifest");
    println!("cargo:rerun-if-changed=icons/icon.ico");

    // Release builds serve the chrome UI from the binary (built by `npm run build` into ../dist).
    let dist = Path::new(env!("CARGO_MANIFEST_DIR")).join("../dist");
    println!("cargo:rerun-if-changed={}", dist.display());
    let mut files = Vec::new();
    collect(&dist, &mut files);
    let mut out = String::from("pub static ASSETS: &[(&str, &[u8])] = &[\n");
    for f in &files {
        let rel = f.strip_prefix(&dist).unwrap().to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/");
        println!("cargo:rerun-if-changed={}", f.display());
        writeln!(out, "    (\"/{rel}\", include_bytes!(r\"{}\")),", f.display()).unwrap();
    }
    out.push_str("];\n");
    let dest = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("assets.rs");
    std::fs::write(dest, out).unwrap();
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect(&p, out);
        } else {
            out.push(p);
        }
    }
}
