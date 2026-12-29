use std::fs;
use std::path::{Path, PathBuf};

fn copy_or_placeholder(dist: &Path, out: &Path, name: &str, placeholder: &str) {
    let src = dist.join(name);
    let dst = out.join(name);
    if src.is_file() {
        fs::copy(&src, &dst).expect("copy built UI asset");
    } else {
        fs::write(&dst, placeholder).expect("write fallback UI asset");
    }
}

fn main() {
    println!("cargo:rerun-if-changed=../desktop/dist/index.html");
    println!("cargo:rerun-if-changed=../desktop/dist/app.js");
    println!("cargo:rerun-if-changed=../desktop/dist/app.css");
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let dist = manifest.join("../desktop/dist");
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let ui_out = out_dir.join("embedded_ui");
    fs::create_dir_all(&ui_out).expect("create embedded ui dir");
    let fallback_html = r#"<!doctype html><html><head><meta charset="utf-8"><title>Organon</title></head><body style="font-family:sans-serif;background:#0f172a;color:#e2e8f0;padding:48px"><h2>Organon desktop assets not built</h2><p>Run <code>npm ci &amp;&amp; npm run build</code> in <code>desktop/</code>, then rebuild Organon.</p></body></html>"#;
    copy_or_placeholder(&dist, &ui_out, "index.html", fallback_html);
    copy_or_placeholder(&dist, &ui_out, "app.js", "");
    copy_or_placeholder(&dist, &ui_out, "app.css", "");
    let gen = format!(
        "pub const INDEX_HTML: &str = include_str!({:?});\npub const APP_JS: &str = include_str!({:?});\npub const APP_CSS: &str = include_str!({:?});\n",
        ui_out.join("index.html").display().to_string().replace('\\', "\\\\"),
        ui_out.join("app.js").display().to_string().replace('\\', "\\\\"),
        ui_out.join("app.css").display().to_string().replace('\\', "\\\\"),
    );
    fs::write(out_dir.join("embedded_assets.rs"), gen).expect("write embedded_assets.rs");
}
