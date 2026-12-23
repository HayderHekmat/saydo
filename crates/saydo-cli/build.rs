//! Embeds the Windows application icon (`assets/saydo.ico`) into `saydo.exe`.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=assets/saydo.ico");
    #[cfg(windows)]
    {
        if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
            let mut res = winresource::WindowsResource::new();
            res.set_icon("assets/saydo.ico");
            res.compile()?;
        }
    }
    Ok(())
}
