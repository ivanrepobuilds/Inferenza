//! Adattatore per la toolchain GNU di rustup priva di as.exe.
//! rustc passa una definizione di import a dlltool. Il linker LLVM incluso
//! nella stessa toolchain può creare direttamente la libreria per Windows x64.
use std::{env, path::PathBuf, process::Command};

fn main() {
    let args: Vec<_> = env::args().collect();
    let arg = |flag: &str| {
        args.windows(2)
            .find(|pair| pair[0] == flag)
            .map(|pair| &pair[1])
            .unwrap_or_else(|| panic!("Missing parameter {flag}"))
    };
    let sysroot = Command::new("rustc")
        .args(["--print", "sysroot"])
        .output()
        .expect("rustc is not available");
    let linker = PathBuf::from(String::from_utf8_lossy(&sysroot.stdout).trim())
        .join("lib/rustlib/x86_64-pc-windows-gnu/bin/rust-lld.exe");
    let status = Command::new(linker)
        .args(["-flavor", "link", "/dll", "/noentry", "/machine:x64"])
        .arg(format!("/def:{}", arg("-d")))
        .arg(format!("/implib:{}", arg("-l")))
        .arg(format!("/out:{}", arg("-D")))
        .status()
        .expect("rust-lld is not available");
    std::process::exit(status.code().unwrap_or(1));
}
