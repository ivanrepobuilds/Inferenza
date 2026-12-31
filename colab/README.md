# Inferenza Colab Benchmark (`inferenza-colab`)

Standalone Rust program for running the shared Inferenza measurement and A–B–B–A comparison protocol on an NVIDIA GPU runtime (for example Google Colab with an NVIDIA GPU).

It reuses the desktop comparison protocol (`src/protocollo.rs`), port configuration (`src/porte.rs`), and SHA-256 verification (`src/integrita.rs`).

## Requirements

- Linux x86_64 runtime with an NVIDIA GPU (`nvidia-smi` available). CPU-only and TPU runtimes are rejected by design.
- Stable Rust toolchain (`rustc`, `cargo`, `rustfmt`, `clippy`) and `curl`.
- Ollama Linux `0.40.26` extracted under `./runtime/` (binary at `./runtime/bin/ollama`).
- Verified public GGUF file placed at `./qwen.gguf` (`Huihui-Qwen3.5-4B-abliterated.Q4_K_M.gguf`, expected SHA-256 `423f10b6ec2d99c3378143d7cd3b80eb4887b3ed92103103ac59173b404f4f7c`).

The program starts and stops its own isolated Ollama server on the configured test port (default `11435`, separate from `11434`). Model weights and Ollama binaries are not included in this repository.

## Build and Run

```bash
nvidia-smi --query-gpu=name,driver_version,memory.total --format=csv
cargo fmt --manifest-path colab/Cargo.toml --check
cargo clippy --locked --manifest-path colab/Cargo.toml --all-targets -- -D warnings
cargo test --locked --manifest-path colab/Cargo.toml
cargo build --locked --release --manifest-path colab/Cargo.toml

# Verify the GGUF SHA-256 before starting Ollama
./colab/target/release/inferenza-colab verifica

# Single quick run (batch 512)
./colab/target/release/inferenza-colab prova

# Full A-B-B-A comparison (batch 512 -> 1024 -> 1024 -> 512)
./colab/target/release/inferenza-colab confronto
```

## Acceptance Rule

- Estimated typical-request time: `512 / median_read_tok_s + 128 / median_write_tok_s`.
- Candidate batch `1024` is accepted only when estimated time drops by strictly more than `3%` and total quality score across the repeated 8-question checks is not lower than batch `512`.
- Results are written as JSON under `/content/inferenza-<timestamp>.json`.
- Cloud GPU measurements apply only to the tested VM and do not validate desktop CPU or integrated GPU profiles.