# Contributing to Inferenza

Inferenza uses the [Apache License 2.0](LICENSE). Submit only code and assets that you have permission to contribute. Include attribution and license texts for third-party material. Report vulnerabilities through [the private process](SECURITY.md).

## Local checks

Use a separate branch and Git worktree for each task. Keep changes small, write application code and tests in Rust, and explain why any new dependency is essential. Preserve the existing CLI and the ability to read older profiles. Include an error-path test for changes to process ownership, authentication, cancellation, memory checks or profile writes.

Follow the [PowerShell build guide](AVVIO.md). Use `stable-x86_64-pc-windows-gnu` and compile `tools/dlltool.rs` into `target\dlltool.exe` before building. Prepend that target directory to the current shell's PATH. The adapter uses rust-lld and stays out of portable archives.

```powershell
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --release --locked
```

Record toolchain versions and test results. CI runs on pull requests, pushes to main and manual dispatch. The Windows job uses the GNU host toolchain, locked dependencies and the adapter. It runs only the model-free suite and a release build. The Linux job checks the standalone Colab crate without loading a model. Neither job publishes artifacts.

## Reproducible experiments

1. Keep hardware tests opt-in. Use the configured test port, normally 11435. Leave Ollama's personal port and the production endpoint alone. Postpone tests if another process owns the port or a model is already resident.
2. Finish all builds before starting inference. Run one model and one experiment at a time. Avoid changes to the user's services, personal agent settings, drivers, global environment or paging configuration.
3. Identify the model by hash, record the exact engine, device, context, KV formats, threads, batch sizes and offload settings. Separate startup from resident requests. Retain the raw timings, quality checks, minimum free memory, offload evidence, errors and stop reasons.
4. Screen candidates before confirming a winner. Repeat A–B–B–A comparisons on equivalent requests. Report the central estimate, spread and repetition count. A confirmed optimization requires more than 3% reduction in the chosen time metric, at least baseline quality, stable execution, the memory margin and the intended device.
5. Stop only processes started by the experiment. Check that test listeners and model allocations have been released. Keep synthetic inputs and sanitized measurements separate from local profiles and personal data.

Before packaging, check the [dependency inventory](docs/dependencies/inventory.md) and [notices](THIRD_PARTY_NOTICES.md). Use an explicit file list. Exclude credentials, private paths, chats, raw logs, GGUF files, engines, drivers, developer tools, build directories and personal profiles. Verify the SHA-256 of the completed archive.
