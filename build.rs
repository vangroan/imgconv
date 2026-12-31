//! Embeds the icon and version info in the Windows executables.

use std::{env, io};

const ICON: &str = "assets/icon.ico";

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={ICON}");
    // Check the target, not the host: build scripts run on the host.
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // The version and product name come from Cargo.toml.
        winresource::WindowsResource::new()
            .set_icon(ICON)
            .set("FileDescription", "imgconv image converter")
            .set("LegalCopyright", "Licensed under MIT OR Apache-2.0")
            .compile()?;
    }
    Ok(())
}
