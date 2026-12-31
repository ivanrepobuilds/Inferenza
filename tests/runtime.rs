use std::process::Command;

#[test]
fn rejects_bad_settings_before_launch() {
    for args in [
        &["serve", "--port", "11434"][..],
        &["serve", "--port", "11435"],
        &["serve", "--port", "0"],
        &["serve", "--alias", "-file"],
        &["benchmark", "--port", "8080"],
        &["serve", "--profile", "unknown"],
        &["stop", "--port", "1234"],
        &["serve", "--model"],
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_inferenza"))
            .args(args)
            .env("INFERENCE_OLLAMA_PORT", "11434")
            .env("INFERENCE_TEST_PORT", "11435")
            .output()
            .unwrap();
        assert!(!out.status.success(), "{args:?}");
        assert!(out.stdout.is_empty());
    }
}

#[test]
fn legacy_and_runtime_are_distinct_binaries() {
    for (binary, keyword, args) in [
        (
            env!("CARGO_BIN_EXE_inferenza"),
            "hermes-suite",
            vec!["--help"],
        ),
        (env!("CARGO_BIN_EXE_ottimizzatore"), "verify", vec![]),
    ] {
        let out = Command::new(binary).args(args).output().unwrap();
        assert!(out.status.success());
        assert!(String::from_utf8_lossy(&out.stdout).contains(keyword));
    }
}

#[test]
fn malformed_ports_fail_closed_before_discovery() {
    for (name, value) in [
        ("INFERENCE_TEST_PORT", "invalid"),
        ("INFERENCE_SERVER_PORT", "65536"),
        ("INFERENCE_OLLAMA_PORT", "0"),
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_inferenza"))
            .arg("serve")
            .env(name, value)
            .output()
            .unwrap();
        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
        assert!(String::from_utf8_lossy(&out.stderr).contains(name));
    }
}
