//! Embeds the mascot avatars found in `assets/avatars/*.webp` and pre-gzips the large UI
//! assets (`index.html`, `app.css`, `app.js`) at build time.
//!
//! The avatars are optional: a missing file, or an empty folder, still builds. The UI shows
//! the flat SVG "S" badge for every role without an image.

use flate2::{Compression, write::GzEncoder};
use std::{env, error::Error, fmt::Write as _, fs, io::Write as _, path::Path};

fn main() -> Result<(), Box<dyn Error>> {
    let out_dir = Path::new(&env::var("OUT_DIR")?).to_path_buf();
    let dir = Path::new("assets/avatars");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut names = Vec::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            // Plain file names only: they become URL segments and Rust string literals.
            let plain = name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.');
            if plain && name.ends_with(".webp") && entry.path().is_file() {
                names.push(name);
            }
        }
    }
    names.sort();
    let mut code = String::from(
        "/// Mascot avatars embedded from `assets/avatars/`.\npub const AVATARS: &[(&str, &[u8])] = &[\n",
    );
    for name in &names {
        let path = Path::new(&env::var("CARGO_MANIFEST_DIR")?)
            .join(dir)
            .join(name);
        writeln!(
            code,
            "    ({name:?}, include_bytes!({:?})),",
            path.display().to_string()
        )?;
    }
    code.push_str("];\n");
    fs::write(out_dir.join("avatars.rs"), code)?;

    for asset in ["index.html", "app.css", "app.js"] {
        let src = Path::new("assets").join(asset);
        println!("cargo:rerun-if-changed={}", src.display());
        let raw = fs::read(&src)?;
        let mut encoder = GzEncoder::new(Vec::new(), Compression::best());
        encoder.write_all(&raw)?;
        let gz = encoder.finish()?;
        fs::write(out_dir.join(format!("{asset}.gz")), gz)?;
    }
    Ok(())
}
