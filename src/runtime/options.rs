use super::*;
use std::collections::BTreeMap;

pub fn production_port() -> Result<u16> {
    let value = match env::var("INFERENCE_SERVER_PORT") {
        Ok(port) => port.parse().map_err(|_| "Invalid INFERENCE_SERVER_PORT")?,
        Err(env::VarError::NotPresent) => 8080,
        _ => return Err("Invalid server port encoding".into()),
    };
    separate(value, config::user_port(), config::test_port())
}

fn separate(value: u16, ollama: u16, test: u16) -> Result<u16> {
    if value == 0 || value == ollama || value == test {
        return Err(
            "Production port must be nonzero and distinct from Ollama and test ports".into(),
        );
    }
    Ok(value)
}

impl Settings {
    pub(super) fn parse(v: &Value) -> Result<Self> {
        let n = |name: &str| {
            v[name]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(|| format!("Invalid {name}"))
        };
        let text = |name: &str| {
            v[name]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("Invalid {name}"))
        };
        let c = Self {
            device: text("device")?,
            layers: n("layers")?,
            context: n("context")?,
            threads: n("threads")?,
            batch: n("batch")?,
            ubatch: n("ubatch")?,
            k: text("k")?,
            v: text("v")?,
            flash: text("flash")?,
        };
        c.validate()?;
        Ok(c)
    }
    pub(super) fn validate(&self) -> Result<()> {
        if !(512..=64000).contains(&self.context)
            || !self.context.is_multiple_of(256)
            || !(1..=128).contains(&self.threads)
            || !(32..=2048).contains(&self.batch)
            || !(1..=self.batch).contains(&self.ubatch)
        {
            return Err("Invalid context (512..64000 in steps of 256), threads (1..128), batch (32..2048) or micro batch (1..batch)".into());
        }
        let vulkan = self
            .device
            .strip_prefix("Vulkan")
            .is_some_and(|s| s.parse::<u8>().is_ok() && s.bytes().all(|c| c.is_ascii_digit()));
        if !((self.device == "cpu" && self.layers == 0)
            || (vulkan && (1..=512).contains(&self.layers)))
        {
            return Err("Select cpu with 0 layers or VulkanN with a positive layer count".into());
        }
        for kind in [&self.k, &self.v] {
            if !matches!(kind.as_str(), "q4_0" | "q8_0" | "f16") {
                return Err("Use q4_0, q8_0 or f16".into());
            }
        }
        if !matches!(self.flash.as_str(), "on" | "auto" | "off")
            || (self.flash == "off" && self.v != "f16")
        {
            return Err("Invalid Flash Attention setting. Quantized V requires flash.".into());
        }
        Ok(())
    }
}

pub(super) struct Options {
    pub action: String,
    pub profile: String,
    pub port: u16,
    pub idle: u32,
    pub model: Option<String>,
    pub alias: String,
    pub overrides: BTreeMap<String, String>,
}

impl Options {
    pub fn parse(args: Vec<String>) -> Result<Self> {
        let mut args = args.into_iter();
        let action = args.next().ok_or("Missing action")?;
        if !matches!(
            action.as_str(),
            "serve"
                | "benchmark"
                | "optimize"
                | "api-check"
                | "hermes-check"
                | "hermes-suite"
                | "context-check"
                | "runtime-check"
        ) {
            return Err("Unknown action. See inferenza --help".into());
        }
        let mut map = BTreeMap::new();
        while let Some(k) = args.next() {
            if !matches!(
                k.as_str(),
                "--device"
                    | "--threads"
                    | "--layers"
                    | "--context"
                    | "--batch"
                    | "--ubatch"
                    | "--k"
                    | "--v"
                    | "--flash"
                    | "--alias"
                    | "--profile"
                    | "--model"
                    | "--port"
                    | "--idle"
            ) {
                return Err("Unknown option. See inferenza --help".into());
            }
            if matches!(k.as_str(), "--port" | "--idle") && action != "serve" {
                return Err("Only serve accepts production options".into());
            }
            let v = args
                .next()
                .filter(|v| !v.is_empty() && !v.starts_with("--"))
                .ok_or_else(|| format!("Missing {k} value"))?;
            if map.insert(k, v).is_some() {
                return Err("Duplicate option".into());
            }
        }
        let hermes = action.starts_with("hermes-");
        let profile = map.remove("--profile").unwrap_or_else(|| {
            if hermes || action == "context-check" {
                "hermes".into()
            } else {
                "chat".into()
            }
        });
        if !PROFILES.iter().any(|(id, _)| *id == profile) || (hermes && profile != "hermes") {
            return Err("Invalid profile for this action".into());
        }
        let alias = map
            .remove("--alias")
            .unwrap_or_else(|| "inferenza-local".into());
        if alias.len() > 80
            || !alias
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphanumeric)
            || !alias
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        {
            return Err("Use a simple alphanumeric alias with dots, hyphens or underscores".into());
        }
        let port = if action == "serve" {
            if let Some(v) = map.remove("--port") {
                separate(
                    v.parse().map_err(|_| "Invalid port")?,
                    config::user_port(),
                    config::test_port(),
                )?
            } else {
                production_port()?
            }
        } else {
            config::test_port()
        };
        let idle = map
            .remove("--idle")
            .unwrap_or_else(|| "0".into())
            .parse()
            .map_err(|_| "Invalid idle timeout")?;
        if idle > 86400 {
            return Err("Use 0..86400 idle seconds".into());
        }
        let model = map.remove("--model");
        if map.get("--device").is_some_and(|s| s == "auto") {
            map.remove("--device");
        }
        Ok(Self {
            action,
            profile,
            alias,
            port,
            idle,
            model,
            overrides: map,
        })
    }
    pub fn settings(&self, file: &FileGguf, saved: Option<Settings>) -> Result<(Settings, bool)> {
        let mut c = Settings::reference();
        let confirmed = saved.is_some() && self.overrides.is_empty();
        let maximum = file.massimo.unwrap_or(64000).min(64000) as u32;
        // These are starting constraints, never presented as measured winners.
        c.context = match self.profile.as_str() {
            "hermes" | "long" => 64000,
            "agent" | "coding" => 8192,
            "low" => 2048,
            _ => 4096,
        }
        .min(maximum)
            / 256
            * 256;
        if self.action == "serve" || self.action == "runtime-check" {
            c.device = "cpu".into();
            c.layers = 0;
        }
        if self.profile == "low" {
            c.batch = 64;
            c.ubatch = 32;
        }
        let max_layers = file
            .blocchi
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(511)
            .saturating_add(1);
        c.layers = c.layers.min(max_layers);
        if confirmed {
            c = saved.unwrap();
        }
        let mut raw = c.json();
        if let Some(device) = self.overrides.get("--device") {
            raw["layers"] = if device == "cpu" {
                json!(0)
            } else {
                json!(12.min(max_layers))
            };
        } else if let Some(n) = self.overrides.get("--layers") {
            raw["device"] = if n == "0" {
                json!("cpu")
            } else {
                json!("Vulkan0")
            };
        }
        for (k, v) in &self.overrides {
            let field = &k[2..];
            raw[field] = if raw[field].is_number() {
                json!(v.parse::<u32>().map_err(|_| format!("Invalid {k}"))?)
            } else {
                json!(v)
            };
        }
        let c = Settings::parse(&raw)?;
        if c.layers > max_layers || c.context > maximum {
            return Err("Settings exceed GGUF metadata".into());
        }
        if self.profile == "hermes" && c.context != 64000 {
            return Err("Hermes requires at least 64000 real server tokens".into());
        }
        Ok((c, confirmed))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn parse(text: &str) -> Result<Options> {
        Options::parse(text.split_whitespace().map(str::to_owned).collect())
    }
    #[test]
    fn no_port_overlap() {
        for n in [0, 11434, 11435] {
            assert!(separate(n, 11434, 11435).is_err());
        }
        assert!(separate(8080, 11434, 11435).is_ok());
    }
    #[test]
    fn reject_ambiguous_options() {
        for s in [
            "serve --alias ../invalid",
            "api-check --port 8080",
            "serve --profile x",
            "serve --idle -1",
            "serve --k q4_0 --k f16",
            "serve --model",
        ] {
            assert!(parse(s).is_err(), "{s}");
        }
    }
    #[test]
    fn settings_round_trip() {
        let c = Settings::reference();
        assert_eq!(Settings::parse(&c.json()).unwrap(), c);
        for (k, v) in [
            ("batch", json!(32)),
            ("device", json!("cpu")),
            ("flash", json!("off")),
            ("k", json!("bad")),
            ("context", json!(0)),
        ] {
            let mut raw = c.json();
            raw[k] = v;
            assert!(Settings::parse(&raw).is_err());
        }
    }
}
