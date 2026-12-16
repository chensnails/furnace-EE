// 把 static/ant 下的前端产物内嵌进二进制，并生成文件名、内容类型与 ETag 表。
// 前端产物由 crates/server/web 的 `pnpm build` 生成，带内容哈希文件名，配合长缓存使用。
use sha2::{Digest, Sha256};
use std::env;
use std::fs;
use std::path::PathBuf;

fn etag_for(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let hex: String = digest
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("\"{hex}\"")
}

fn content_type(name: &str) -> Option<&'static str> {
    if name.ends_with(".js") {
        Some("text/javascript; charset=utf-8")
    } else if name.ends_with(".css") {
        Some("text/css; charset=utf-8")
    } else if name.ends_with(".html") {
        Some("text/html; charset=utf-8")
    } else if name.ends_with(".svg") {
        Some("image/svg+xml")
    } else if name.ends_with(".png") {
        Some("image/png")
    } else if name.ends_with(".ico") {
        Some("image/x-icon")
    } else if name.ends_with(".json") {
        Some("application/json; charset=utf-8")
    } else if name.ends_with(".woff2") {
        Some("font/woff2")
    } else {
        None
    }
}

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let static_dir = manifest_dir.join("static").join("ant");
    println!("cargo:rerun-if-changed={}", static_dir.display());
    let index_path = static_dir.join("index.html");
    println!("cargo:rerun-if-changed={}", index_path.display());
    if !index_path.exists() {
        panic!(
            "缺少 {}，请先在 crates/server/web 执行 pnpm build 生成前端产物",
            index_path.display()
        );
    }

    let mut entries: Vec<(String, &'static str, String, PathBuf)> = Vec::new();
    for item in fs::read_dir(&static_dir).expect("无法读取 static/ant 目录") {
        let path = item.expect("无法读取 static/ant 条目").path();
        if !path.is_file() {
            continue;
        }
        let name = path
            .file_name()
            .and_then(|value| value.to_str())
            .expect("静态资源文件名非法")
            .to_string();
        println!("cargo:rerun-if-changed={}", path.display());
        if name == "index.html" {
            continue;
        }
        let Some(kind) = content_type(&name) else {
            continue;
        };
        let bytes = fs::read(&path).expect("无法读取静态资源");
        entries.push((name, kind, etag_for(&bytes), path));
    }
    entries.sort_by(|left, right| left.0.cmp(&right.0));

    let mut out = String::new();
    out.push_str("// 由 build.rs 根据 static/ant 目录自动生成，请勿手工修改。\n");
    out.push_str(&format!(
        "pub const INDEX_HTML: &str = include_str!({:?});\n",
        index_path.display().to_string()
    ));
    out.push_str("pub struct EmbeddedAsset {\n");
    out.push_str("    pub name: &'static str,\n");
    out.push_str("    pub content_type: &'static str,\n");
    out.push_str("    pub etag: &'static str,\n");
    out.push_str("    pub body: &'static [u8],\n");
    out.push_str("}\n");
    out.push_str("pub const ASSETS: &[EmbeddedAsset] = &[\n");
    for (name, kind, etag, path) in entries {
        out.push_str(&format!(
            "    EmbeddedAsset {{ name: {:?}, content_type: {:?}, etag: {:?}, body: include_bytes!({:?}) }},\n",
            name,
            kind,
            etag,
            path.display().to_string()
        ));
    }
    out.push_str("];\n");

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    fs::write(out_dir.join("ant_assets.rs"), out).expect("写入 ant_assets.rs 失败");
}
