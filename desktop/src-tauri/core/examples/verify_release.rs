//! Offline verification using the same public key and version rules as Studio.
use std::{env, fs, path::Path};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args_os().collect();
    if args.len() != 3 {
        return Err("Expected latest.json and the Windows installer".into());
    }
    amdl_studio_core::updates::verify_release(&fs::read(&args[1])?, Path::new(&args[2]))?;
    println!("Verified AMDL Studio installer, version and signature");
    Ok(())
}
