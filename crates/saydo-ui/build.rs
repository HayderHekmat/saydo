//! Embeds the mascot avatars found in `assets/avatars/*.webp` at build time.
//!
//! The avatars are optional: a missing file, or an empty folder, still builds. The UI shows
//! the flat SVG "S" badge for every role without an image.

use std::{env, error::Error, fmt::Write as _, fs, path::Path};

fn main() -> Result<(), Box<dyn Error>> {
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
    fs::write(Path::new(&env::var("OUT_DIR")?).join("avatars.rs"), code)?;
    Ok(())
}
