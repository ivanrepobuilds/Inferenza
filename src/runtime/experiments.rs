use super::*;
use std::io::Read;
struct Home(std::path::PathBuf);
impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl Home {
    fn create(s: &Session, deterministic: bool) -> Result<Self> {
        let path = env::temp_dir().join(format!(
            "inferenza-hermes-{:032x}",
            u128::from_be_bytes(new_key()?)
        ));
        fs::create_dir(&path).map_err(ioerr)?;
        let home = Self(path);
        fs::write(home.0.join(".no-bundled-skills"), "").map_err(ioerr)?;
        let config=format!("model:\n  provider: custom\n  base_url: http://127.0.0.1:{}/v1\n  default: {}\n  api_key: \"${{INFERENCE_TRIAL_TOKEN}}\"\n  context_length: 64000\n  max_tokens: 256\ntoolsets: [context_engine]\nmemory:\n  memory_enabled: false\n  user_profile_enabled: false\nmcp_servers: {{}}\nagent:\n  max_turns: 1\n",s.client.porta(),s.alias);
        // Keep the reference request on the original provider defaults.
        // On the suite, match this exact URL and alias in Hermes 0.16.
        let config = if deterministic {
            format!("{config}custom_providers:\n  - name: custom\n    base_url: http://127.0.0.1:{}/v1\n    model: {}\n    key_env: INFERENCE_TRIAL_TOKEN\n    extra_body:\n      temperature: 0\n      seed: 42\n      chat_template_kwargs:\n        enable_thinking: false\n", s.client.porta(), s.alias)
        } else {
            config
        };
        fs::write(home.0.join("config.yaml"), config).map_err(ioerr)?;
        Ok(home)
    }
    fn ask(
        &self,
        s: &Session,
        prompt: &str,
        expected: &str,
        resume: bool,
        cancel: bool,
    ) -> Result<Value> {
        let base =
            std::path::PathBuf::from(env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA missing")?)
                .join("hermes/hermes-agent");
        let text = fs::read_to_string(base.join("toolsets.py")).map_err(ioerr)?;
        let spec = text
            .split_once("\"context_engine\": {")
            .and_then(|(_, v)| v.split_once('}'))
            .ok_or("Cannot verify context_engine")?
            .0;
        if !spec.contains("\"tools\": []") || !spec.contains("\"includes\": []") {
            return Err("Hermes context_engine is not empty".into());
        }
        let mut cmd = Command::new(base.join("venv/Scripts/hermes.exe"));
        cmd.current_dir(&self.0).env_clear();
        let windows =
            std::path::PathBuf::from(env::var_os("SystemRoot").ok_or("SystemRoot missing")?);
        // Avoid discovery of user-installed commands, including git update checks.
        cmd.env(
            "PATH",
            env::join_paths([base.join("venv/Scripts"), windows.join("System32"), windows])
                .map_err(|e| e.to_string())?,
        );
        for name in [
            "SystemRoot",
            "WINDIR",
            "SYSTEMDRIVE",
            "COMSPEC",
            "PATHEXT",
            "LOCALAPPDATA",
            "APPDATA",
            "ProgramFiles",
        ] {
            if let Some(value) = env::var_os(name) {
                cmd.env(name, value);
            }
        }
        for name in ["HERMES_HOME", "HOME", "USERPROFILE", "TEMP", "TMP"] {
            cmd.env(name, &self.0);
        }
        for name in ["HTTPS_PROXY", "HTTP_PROXY", "ALL_PROXY"] {
            cmd.env(name, "http://127.0.0.1:1");
        }
        cmd.env("NO_PROXY", "127.0.0.1,localhost")
            .env(
                "INFERENCE_TRIAL_TOKEN",
                format!("{:032x}", u128::from_be_bytes(s.key)),
            )
            // Native Windows subprocess pipes may use the local code page.
            // Only our exchange with Hermes must always be UTF-8.
            .env("PYTHONUTF8", "0")
            .env("PYTHONIOENCODING", "utf-8:replace")
            .env("PYTHONDONTWRITEBYTECODE", "1")
            .env("HERMES_SAFE_MODE", "1")
            .env("HERMES_IGNORE_RULES", "1")
            .args([
                "chat",
                "--quiet",
                "--ignore-rules",
                "--provider",
                "custom",
                "--model",
                &s.alias,
                "--toolsets",
                "context_engine",
                "--max-turns",
                "1",
                "--query",
                prompt,
            ]);
        if resume {
            cmd.arg("--continue");
        }
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let start = Instant::now();
        let previous = s.stats()["started"].as_u64().unwrap_or(0);
        let mut p = guard::spawn(&mut cmd)?;
        let capture = |mut r: Box<dyn Read + Send>| {
            thread::spawn(move || {
                let mut bytes = Vec::new();
                let _ = r.by_ref().take(262144).read_to_end(&mut bytes);
                let _ = std::io::copy(&mut r, &mut std::io::sink());
                String::from_utf8_lossy(&bytes).into_owned()
            })
        };
        let out = capture(Box::new(p.stdout.take().unwrap()));
        let err = capture(Box::new(p.stderr.take().unwrap()));
        let status = loop {
            s.check()?;
            if let Some(status) = p.try_wait().map_err(ioerr)? {
                break status;
            }
            if cancel && s.stats()["started"].as_u64().unwrap_or(0) > previous {
                thread::sleep(Duration::from_secs(2));
                let active = p.try_wait().map_err(ioerr)?.is_none();
                drop(p);
                s.client.salute()?;
                return Ok(
                    json!({"interrupted":active,"server_healthy":true,"wall_s":start.elapsed().as_secs_f64()}),
                );
            }
            if start.elapsed().as_secs() > 180 {
                return Err("Hermes time budget exhausted".into());
            }
            thread::sleep(Duration::from_millis(200));
        };
        let stdout = out.join().unwrap_or_default();
        let diag = (stdout.clone() + &err.join().unwrap_or_default()).to_ascii_lowercase();
        let flags: Vec<_> = [
            "traceback",
            "error",
            "401",
            "unauthorized",
            "not found",
            "module",
            "failed",
            "key",
            "timeout",
            "context length",
            "usage:",
            "connection",
            "permission",
            "custom",
            "openrouter",
            "unknown",
            "invalid",
            "tool call",
            "no session",
            "api",
            "no such",
            "python",
            "winerror 6",
            "winerror 10038",
            "oserror",
            "valueerror",
            "runtimeerror",
            "permissionerror",
            "unicodeencodeerror",
            "unicodedecodeerror",
            "_readerthread",
            "invalid start byte",
            "invalid continuation byte",
            "exception ignored",
            "logging error",
            "handle",
            "fileno",
            "asyncio",
            "subprocess",
            "stdin",
            "closed",
            "signal",
            "event loop",
            "shutdown",
        ]
        .into_iter()
        .filter(|x| diag.contains(x))
        .collect();
        let frames = diag
            .lines()
            .filter_map(|line| {
                let path = line
                    .trim()
                    .strip_prefix("file \"")?
                    .split_once("\", line ")?
                    .0;
                let name = path.rsplit(['/', '\\']).next()?;
                (name.len() < 64
                    && name.ends_with(".py")
                    && name
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"_.".contains(&c)))
                .then_some(name)
            })
            .take(12)
            .collect::<Vec<_>>();
        Ok(json!({
            "success": status.success(),
            "matches": stdout.trim().trim_end_matches('.') == expected,
            "contains": stdout.contains(expected),
            "ends_with": stdout.split_whitespace().next_back()
                .is_some_and(|last|last.trim_matches(|c: char|c.is_ascii_punctuation()) == expected),
            "chars": stdout.chars().count(),
            "words": stdout.split_whitespace().count(),
            "diagnostic_flags": flags, "frames": frames,
            "wall_s": start.elapsed().as_secs_f64()
        }))
    }
}
pub(super) fn hermes(s: &Session) -> Result<Value> {
    Home::create(s, false)?.ask(
        s,
        "What is 17 + 26? Reply with the number only.",
        "43",
        false,
        false,
    )
}

fn passed(stage: &str, result: &Value) -> bool {
    if stage == "interrupt" {
        return result["interrupted"] == true && result["server_healthy"] == true;
    }
    if result["success"] != true {
        return false;
    }
    if stage == "long_answer" {
        return result["words"].as_u64().unwrap_or_default() >= 70 && result["ends_with"] == true;
    }
    result["matches"] == true
}

pub(super) fn suite(t: &Task, c: &Settings) -> Result<()> {
    let s = Session::start(t, c, new_key()?, 480)?;
    let home = Home::create(&s, true)?;
    let mut all_ok = true;
    let mut ask = |s: &Session,
                   stage: &str,
                   text: &str,
                   expected: &str,
                   resume: bool,
                   cancel: bool|
     -> Result<Value> {
        let result = home.ask(s, text, expected, resume, cancel)?;
        s.check()?;
        let stats = s.stats();
        let ok = passed(stage, &result) && benchmark::verified(&stats, c);
        all_ok &= ok;
        (t.report)(
            json!({"state":stage,"passed":ok,"result":result,"config":c.json(),"stats":stats,"unix_s":now()}),
        );
        if !cancel && result["success"] != true {
            return Err("Hermes client failure".into());
        }
        Ok(result)
    };
    ask(
        &s,
        "remember",
        "Remember the word CITRUS. What is 17 + 26? Reply with the number only.",
        "43",
        false,
        false,
    )?;
    ask(
        &s,
        "recall",
        "What was the word I asked you to remember? Reply with that word only.",
        "CITRUS",
        true,
        false,
    )?;
    ask(
        &s,
        "long_answer",
        "Write at least 70 words in English describing a quiet forest. End with the word GREEN.",
        "GREEN",
        true,
        false,
    )?;
    ask(
        &s,
        "interrupt",
        "Write a long story about a lighthouse. Write at least 500 words.",
        "lighthouse",
        true,
        true,
    )?;
    let old = s.key;
    drop(s);
    let s = Session::start(t, c, new_key()?, 240)?;
    if !Client::runtime(t.port, s.child.id(), Some(old)).rejects_chat() {
        return Err("Old credential still works".into());
    }
    ask(
        &s,
        "reconnect",
        "What is 9 times 7? Reply with digits only.",
        "63",
        false,
        false,
    )?;
    if all_ok {
        Ok(())
    } else {
        Err("Hermes suite failed response or hardware checks. See individual stages.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn success_exit_alone_cannot_validate_an_answer() {
        assert!(!passed("recall", &json!({"success":true,"matches":false})));
        assert!(!passed("recall", &json!({"success":false,"matches":true})));
        assert!(passed("remember", &json!({"success":true,"matches":true})));
        assert!(!passed("interrupt", &json!({"server_healthy":true})));
        assert!(!passed(
            "long_answer",
            &json!({"success":true,"words":90,"contains":true})
        ));
        assert!(passed(
            "long_answer",
            &json!({"success":true,"words":90,"ends_with":true})
        ));
    }
}
