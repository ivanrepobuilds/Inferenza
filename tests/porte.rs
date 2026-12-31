use ottimizzatore::config;
use std::process::Command;

#[test]
fn porte_coincidenti_bloccano_prima_di_contattare_ollama() {
    let port = config::test_port().to_string();
    for action in ["optimize", "measure"] {
        let output = Command::new(env!("CARGO_BIN_EXE_ottimizzatore"))
            .args([action, "test-model"])
            .env("INFERENCE_OLLAMA_PORT", &port)
            .env("INFERENCE_TEST_PORT", &port)
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("test port must differ"));
        assert!(output.stdout.is_empty());
    }
}
