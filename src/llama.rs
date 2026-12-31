use std::{
    env,
    os::windows::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
};
#[link(name = "bcrypt")]
extern "system" {
    fn BCryptGenRandom(
        algoritmo: *mut std::ffi::c_void,
        buffer: *mut u8,
        lunghezza: u32,
        flag: u32,
    ) -> i32;
}

pub fn new_key() -> Result<[u8; 16], String> {
    let mut chiave = [0; 16];
    // SAFETY: BCRYPT_USE_SYSTEM_PREFERRED_RNG richiede handle nullo.
    // Il buffer è scrivibile per l'intera lunghezza passata a Windows.
    let stato = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            chiave.as_mut_ptr(),
            chiave.len() as u32,
            2,
        )
    };
    if stato != 0 {
        return Err("Unable to initialize the private session".into());
    }
    Ok(chiave)
}

pub fn layer_enabled() -> bool {
    env::var_os("INFERENCE_NO_VULKAN_LAYER")
        .or_else(|| env::var_os("INFERENZA_NO_VULKAN_LAYER"))
        .is_none()
}

pub fn comando(exe: &Path, vulkan: bool) -> Result<Command, String> {
    let mut cmd = Command::new(exe);
    cmd.creation_flags(0x08000000).stdin(Stdio::null());
    for (nome, _) in env::vars_os() {
        let chiave = nome.to_string_lossy().to_ascii_uppercase();
        if chiave.starts_with("LLAMA_ARG_")
            || chiave == "GGML_BACKEND_PATH"
            || chiave == "LLAMA_API_KEY"
        {
            cmd.env_remove(nome);
        }
    }
    if let Some(cartella) = exe.parent() {
        cmd.current_dir(cartella);
        let dll = cartella.join("vulkan/ggml-vulkan.dll");
        if vulkan {
            if dll.is_file() {
                cmd.env("GGML_BACKEND_PATH", dll);
            }
            // Layer esplicito solo per questo processo figlio: corregge i
            // driver legacy che restituiscono una coda nulla da
            // vkGetDeviceQueue2. INFERENZA_NO_VULKAN_LAYER=1 lo disattiva.
            if layer_enabled() {
                crate::vulkan::attiva(&mut cmd)?;
            }
        }
    }
    Ok(cmd)
}
