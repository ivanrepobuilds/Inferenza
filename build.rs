use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=src/vulkan.rs");
    println!("cargo:rustc-check-cfg=cfg(vulkan_cdylib)");

    let rustc = env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is missing"));
    let dll = out_dir.join("vk_vega_compat.dll");
    let target = env::var("TARGET").unwrap_or_default();

    let mut cmd = Command::new(rustc);
    cmd.args([
        "--edition",
        "2021",
        "--crate-type",
        "cdylib",
        "--cfg",
        "vulkan_cdylib",
        "-C",
        "opt-level=2",
        "-C",
        "strip=symbols",
        "-D",
        "warnings",
        "src/vulkan.rs",
        "-o",
    ])
    .arg(&dll);
    if !target.is_empty() {
        cmd.args(["--target", &target]);
    }
    let stato = cmd
        .status()
        .expect("Unable to start rustc for vk_vega_compat");
    assert!(stato.success(), "Failed to compile vk_vega_compat.dll");
}
