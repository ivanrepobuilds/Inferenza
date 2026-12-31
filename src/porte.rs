use std::env;

pub const DEFAULT_USER_PORT: u16 = 11434;
pub const DEFAULT_TEST_PORT: u16 = 11435;

pub(crate) fn env_first(keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| {
        env::var(key)
            .ok()
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
    })
}

fn env_u16(keys: &[&str], default: u16) -> u16 {
    env_first(keys)
        .and_then(|value| value.parse().ok())
        .filter(|&port| port > 0)
        .unwrap_or(default)
}

pub fn user_port() -> u16 {
    env_u16(
        &["INFERENCE_OLLAMA_PORT", "INFERENZA_PORTA"],
        DEFAULT_USER_PORT,
    )
}

pub fn test_port() -> u16 {
    env_u16(
        &["INFERENCE_TEST_PORT", "INFERENZA_PORTA_PROVA"],
        DEFAULT_TEST_PORT,
    )
}

pub fn validate_ports() -> Result<(), String> {
    for key in [
        "INFERENCE_OLLAMA_PORT",
        "INFERENZA_PORTA",
        "INFERENCE_TEST_PORT",
        "INFERENZA_PORTA_PROVA",
    ] {
        if let Some(v) = env_first(&[key]) {
            if v.parse::<u16>().ok().is_none_or(|p| p == 0) {
                return Err(format!("Invalid port in {key}"));
            }
        }
    }
    if test_port() == user_port() {
        return Err("The test port must differ from the personal Ollama port.".into());
    }
    Ok(())
}
