# Local model optimizer

Rust program that measures and optimizes an Ollama model on a PC with limited RAM and no dedicated GPU required.

## Common rules

- All code is Rust. New dependencies only if indispensable.
- Toolchain: `x86_64-pc-windows-gnu`.
- Before delivery: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`.
- An optimization counts only if measured: gain above 3% and quality not lower.
- Never more than one model in RAM. Do not run benchmarks while another agent is compiling or measuring.
- Never automatically execute commands or code produced by the local model.
- Tests use the configured test port (default 11435); the user's server stays on the user port (default 11434).

## Roles

- **Codex**: code and tests, on branch `codex/<task>`.
- **Antigravity**: review, documentation, and future interface, on branch `antigravity/<task>`.
- **Local model**: text only, no file or terminal access.

Each agent works in its own `git worktree`. Merging into `main` is decided by the user.

## Modules

- `src/config.rs`: ports, executable paths, RAM margin, profile names.
- `src/sistema.rs`: RAM and SHA256.
- `src/ollama.rs`: HTTP client and test server.
- `src/misura.rs`: speed, memory, and quality.
- `src/ottimizza.rs`: search, confirmation, and profile application.
