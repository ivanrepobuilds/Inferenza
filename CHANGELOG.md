# Changelog

All notable changes to Inference (`Inferenza`) are documented in this file.

## [0.2.0-beta.1] - Windows x64 beta

- Added `inferenza.exe` and a native **Server** workspace in `inferenza-ui.exe`. A shared Rust supervisor hosts one authenticated local llama-server, owns a private Windows job and exposes foreground status, clipboard and stop controls.
- Added CPU/Vulkan screening and paired confirmation, raw per-process counters, context retrieval, inert API probes, disposable Hermes tests and seven independent profile IDs. Unconfirmed searches leave saved profiles intact.
- Preserved `ottimizzatore.exe`, historical profile reading, the beta palette, logo, Figtree and the Vulkan compatibility layer. The portable GUI now uses its Cargo filename to avoid colliding with the new CLI on Windows.
- Direct chat and trials now require users to release conflicting personal models explicitly. Ollama confirmation checks the minimum RAM. The personal service and Windows driver settings remain in place.
- Added experiment reports, Windows and Colab CI checks, and bundled font and dependency notices. Licensed the project under Apache-2.0.

## [0.1.0-beta.1] - 2026-12-26

Earlier Windows beta (`x86_64-pc-windows-gnu`).

### Added
- **Desktop GUI (`Inferenza.exe` / `inferenza-ui`):**
  - Integrated Figtree (`Regular` and `Semibold`, SIL OFL 1.1) typography, custom dark palette, linear vector icons, and responsive layout (auto-collapsing sidebar at narrow widths and high DPI).
  - Local streaming chat for **Ollama** (CPU, isolated `--prova` mode supported) and direct **llama.cpp** (`llama-server.exe`) GGUF execution with per-turn process lifecycle, PID ownership verification, and temporary Bearer token authentication.
  - Multi-session switching preserving per-session model, engine, accelerator, layer limit, tuning mode, and numeric parameters.
  - Automatic model selection and per-turn conservative adaptive context/batch/keep-alive tuning based on available system RAM and model limits.
  - Real-time Windows RAM telemetry bar (system, Ollama/llama.cpp resident memory, above-file-size memory, active context, and low-RAM warnings).
  - Markdown renderer supporting headings, bold/italic, inline code, fenced code blocks with `Copy` button, GFM tables, and typographic glyph normalization.
  - Local explicit Vulkan compatibility layer (`VK_LAYER_INFERENZA_vega_queue_compat`) compiled by `build.rs` and enabled only in child `llama-server` Vulkan processes (opt-out via `INFERENCE_NO_VULKAN_LAYER=1`).
- **CLI Optimizer (`ottimizzatore.exe`):**
  - `status`, `measure`, `optimize` (A–B–B–A comparison requiring >3% typical-request time reduction and non-lower 8-question quality score), optional `--apply`, and `verify` (SHA-256).
  - Atomic confirmed-profile persistence under `profiles/` (preserving previous valid profiles on unconfirmed/failed trials; backward-compatible read support for legacy `profili/` and Italian keys).
  - Cross-process named mutex and port validation preventing overlapping engine benchmarks or user/test port collisions.
- **Colab Benchmark Crate (`colab/`):**
  - Standalone `inferenza-colab` binary sharing `src/protocollo.rs`, `src/integrita.rs`, and `src/porte.rs` for future NVIDIA GPU A–B–B–A evaluation.
- **Documentation and Attributions:**
  - Updated `README.md`, `AVVIO.md`, `colab/README.md`, and `THIRD_PARTY_NOTICES.md`.

### Known Limitations
- Binaries are unsigned (no Authenticode signature).
- Real-engine testing completed on one Windows 11 x64 laptop (AMD Ryzen 5 3500U, Vega 8, 10 GiB RAM, Ollama `0.40.26`); second-PC verification pending.
- Models, Ollama, `llama-server`, and drivers are external prerequisites and not bundled.
- Cloud NVIDIA GPU benchmarks (`inferenza-colab prova`/`confronto`) have not been executed yet because the connected Colab runtime lacked an NVIDIA GPU.
- See [LICENSE](LICENSE) for the current project license.
