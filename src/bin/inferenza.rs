use ottimizzatore::{ollama::Stop, runtime};

const HELP: &str = r#"Inferenza 0.2.0-beta.1 | Windows local GGUF runtime
  inferenza models
  inferenza serve [--model NAME] [--profile ID] [--port PORT] [--idle SECONDS]
  inferenza status | copy-key | stop
  inferenza benchmark | optimize [--model NAME] [--profile ID]
  inferenza api-check | context-check | hermes-check | hermes-suite | runtime-check

Serve stays in the foreground on 127.0.0.1. In a second terminal, use copy-key
to request a clipboard copy. Clipboard history may retain it. Stop to invalidate.
All experiments use the test port only. Run after building, outside cargo.
Profiles: chat, agent, hermes, coding, long, low, custom
Manual settings override automatic profile selection. For comparisons they seed the search.
  --alias NAME --device auto|cpu|Vulkan0 --layers N --threads N
  --context N (512..64000, multiple of 256) --batch N --ubatch N
  --k f16|q8_0|q4_0 --v f16|q8_0|q4_0 --flash on|off|auto
The separate ottimizzatore.exe retains the original Ollama commands."#;

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args == ["--help"] || args == ["-h"] {
        println!("{HELP}");
        return std::process::ExitCode::SUCCESS;
    }
    let serving = args.first().is_some_and(|s| s == "serve");
    let last = std::cell::RefCell::new(None);
    match runtime::run(
        args,
        &Stop::default(),
        |v| {
            if serving {
                let display = serde_json::json!({"state":v["state"],"model":v["model"],"port":v["port"],"alias":v["alias"],"message":v["message"],"device":v["device"],"layers":v["layers"],"context":v["context"],"requests":v["requests"],"warning":v["warning"]});
                if last.borrow().as_ref() != Some(&display) {
                    println!("{display}");
                    last.replace(Some(display));
                }
            } else {
                println!("{v}")
            }
        },
        None,
    ) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Error: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}
