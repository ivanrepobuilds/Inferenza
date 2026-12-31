//! Runtime settings. Defaults match a local Ollama install; override with env vars.

use std::env;
use std::path::{Path, PathBuf};

use crate::porte::env_first;
pub use crate::porte::{
    test_port, user_port, validate_ports, DEFAULT_TEST_PORT, DEFAULT_USER_PORT,
};
pub const DEFAULT_RAM_MARGIN: u64 = 700 * 1024 * 1024;
pub const DEFAULT_PROFILE_NAME: &str = "local-optimized";

pub fn ram_margin() -> u64 {
    env_first(&["INFERENCE_RAM_MARGIN_MIB", "INFERENZA_MARGINE_RAM_MIB"])
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|&mib| mib > 0)
        .map(|mib| mib.saturating_mul(1024 * 1024))
        .unwrap_or(DEFAULT_RAM_MARGIN)
}

pub fn profile_name() -> String {
    env_first(&["INFERENCE_PROFILE_NAME"]).unwrap_or_else(|| DEFAULT_PROFILE_NAME.into())
}

pub fn ollama_exe() -> Result<PathBuf, String> {
    if let Some(path) = env_first(&["INFERENCE_OLLAMA", "OLLAMA_EXE"]) {
        let path = PathBuf::from(path);
        return path
            .is_file()
            .then_some(path)
            .ok_or_else(|| "INFERENCE_OLLAMA does not point to an existing file.".into());
    }
    if let Some(path) = find_on_path("ollama.exe").or_else(|| find_on_path("ollama")) {
        return Ok(path);
    }
    env::var_os("LOCALAPPDATA")
        .map(|dir| PathBuf::from(dir).join("Programs/Ollama/ollama.exe"))
        .filter(|path| path.is_file())
        .ok_or_else(|| "ollama.exe not found. Install Ollama or set INFERENCE_OLLAMA.".into())
}

pub fn llama_server() -> Result<PathBuf, String> {
    if let Some(path) = env_first(&["INFERENCE_LLAMA", "INFERENZA_LLAMA"]) {
        return validate_llama_server(PathBuf::from(path));
    }
    if let Some(path) = find_on_path("llama-server.exe").or_else(|| find_on_path("llama-server")) {
        return validate_llama_server(path);
    }
    let bundled = env::var_os("LOCALAPPDATA")
        .map(|dir| PathBuf::from(dir).join("Programs/Ollama/lib/ollama/llama-server.exe"));
    match bundled {
        Some(path) if path.is_file() => validate_llama_server(path),
        _ => Err("llama-server.exe not found. Set INFERENCE_LLAMA to its absolute path.".into()),
    }
}

fn validate_llama_server(path: PathBuf) -> Result<PathBuf, String> {
    if path.is_absolute()
        && path.is_file()
        && path.file_name().is_some_and(|name| {
            name.eq_ignore_ascii_case("llama-server.exe")
                || name.eq_ignore_ascii_case("llama-server")
        })
    {
        Ok(path)
    } else {
        Err("Set INFERENCE_LLAMA to the absolute path of llama-server.".into())
    }
}

pub fn model_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(exe) = env::current_exe() {
        if let Some(parent) = exe.parent() {
            dirs.push(parent.join("models"));
            dirs.push(parent.join("modelli"));
        }
    }
    if let Some(paths) =
        env::var_os("INFERENCE_MODELS").or_else(|| env::var_os("INFERENZA_MODELLI"))
    {
        dirs.extend(env::split_paths(&paths));
    }
    dirs
}

pub fn profile_dirs() -> Vec<PathBuf> {
    let mut roots = vec![PathBuf::new()];
    if let Ok(exe) = env::current_exe() {
        if let Some(parent) = exe.parent() {
            roots.push(parent.to_owned());
        }
    }
    ["profiles", "profili"]
        .into_iter()
        .flat_map(|dir| roots.iter().map(move |root| root.join(dir)))
        .collect()
}

fn find_on_path(name: &str) -> Option<PathBuf> {
    env::var_os("PATH").and_then(|paths| {
        env::split_paths(&paths)
            .map(|dir| dir.join(name))
            .find(|path| path.is_file())
    })
}

pub fn is_profile_model(name: &str, profile: &str) -> bool {
    name.strip_suffix(":latest")
        .unwrap_or(name)
        .eq_ignore_ascii_case(profile.strip_suffix(":latest").unwrap_or(profile))
}

pub fn profile_file_stem(model: &str) -> String {
    model
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' {
                c
            } else {
                '-'
            }
        })
        .collect()
}

pub fn existing_file(path: &Path) -> bool {
    path.is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_ollama_ports_when_env_is_unset() {
        if env::var_os("INFERENCE_OLLAMA_PORT").is_none()
            && env::var_os("INFERENZA_PORTA").is_none()
        {
            assert_eq!(user_port(), DEFAULT_USER_PORT);
        }
        if env::var_os("INFERENCE_TEST_PORT").is_none()
            && env::var_os("INFERENZA_PORTA_PROVA").is_none()
        {
            assert_eq!(test_port(), DEFAULT_TEST_PORT);
        }
        assert_eq!(profile_file_stem("hf.co/a/b:Q4_K_M"), "hf.co-a-b-Q4-K-M");
        assert!(is_profile_model(
            "local-optimized:latest",
            "local-optimized"
        ));
    }
}
