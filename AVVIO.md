# Inference for Windows — Quick Guide (`v0.2.0-beta.1`)

Open **inferenza-ui.exe**. The **Engine** panel chooses between **Ollama** and **llama.cpp**. The logo and fonts (Figtree + egui fallback fonts) are embedded. The desktop app is a portable Rust executable and uses engines and models already installed on the PC. It does **not** bundle or download models, engines, or drivers. The window title is **Inference**.

> **Beta notice:** `v0.2.0-beta.1` executables are **unsigned** (Windows SmartScreen may ask for confirmation on first run) and have been tested on a single Windows 11 x64 PC so far (Ryzen 5 3500U, Vega 8, Ollama `0.40.26`).

## Requirements

- Windows 10/11 64-bit (`x86_64`).
- Enough free RAM for a single local model (plus at least `700 MiB` free margin by default for Measure/Optimize).
- At least one local inference engine installed separately:
  - **Ollama** on `127.0.0.1:11434` (override with `INFERENCE_OLLAMA_PORT`) and a local text-generation model.
  - **llama.cpp** (`llama-server.exe` + libraries on `PATH`, in `%LOCALAPPDATA%\Programs\Ollama\lib\ollama`, or set via `INFERENCE_LLAMA`) and one or more local `.gguf` files.

## Persistent server

Choose **Server**, a GGUF and a profile. Start, wait for **Ready**, then use **Copy URL** and **Copy key** to connect a trusted client. The key stays masked. Use **Stop** before rotating the key, switching engines, chatting or running optimization. The GUI generates its key in memory. A new CLI serving session generates a fresh key. When the Server workspace shows no new GPU samples, check the selected backend and the [Vulkan guide](docs/VULKAN.md).

The new CLI and GUI share a model reservation, a health monitor and profile validation. The GUI's **Optimize for my hardware** searches the selected profile. **Optimize for AI Agents** selects the agent profile first. These actions run in a cancellable worker. Switching to Chat keeps the supervisor active. Stop it to release the engine.

```powershell
.\inferenza.exe models
.\inferenza.exe serve --profile chat --port 8080
```

The serving command stays in the foreground. In a separate PowerShell window use `.\inferenza.exe status`, `.\inferenza.exe copy-key` and finally `.\inferenza.exe stop`. The base URL is `http://127.0.0.1:8080/v1`. Production uses `INFERENCE_SERVER_PORT` or `--port`. Ollama uses `INFERENCE_OLLAMA_PORT` (11434) and isolated tests use `INFERENCE_TEST_PORT` (11435). Configure three distinct nonzero ports. A busy port fails without trying to replace its owner.

For chat-compatible API requests see [API](docs/API.md) and [Hermes](docs/HERMES.md). See [profile settings and measurement](docs/HARDWARE.md) for all seven profile IDs and the difference between an initial setting and a confirmed result. The application does not configure a Windows service or require administrator access.

## Model choice

**Ollama** uses the local service on the configured user port (default `11434`, override with `INFERENCE_OLLAMA_PORT`). The selector accepts installed models that declare text generation. If the catalog omits capabilities, the app reads model details via `/api/show` without loading the model. Remote entries, embedding-only models, and models whose compatibility cannot be verified stay disabled. Chat handles text only.

**Automatic choice** evaluates models of the selected engine. It considers on-disk size, free RAM, and any model already resident. It prefers a margin of at least the configured RAM margin (default `700 MiB`, override with `INFERENCE_RAM_MARGIN_MIB`) and the best times from available trials of the same model version. When those are equal it prefers a confirmed saved profile or the `local-optimized` (or legacy `locale-ottimizzato`) name, then the resident model, then the lightest model. Measurements used for the choice stay in memory until the app closes. The suggestion is about resources and times, not subject skill.

Choice happens at startup, in new sessions, and before the first automatic send. Returning to a session restores its model, engine, device, tuning mode and parameters. Pick a name to lock it manually. You can turn **Automatic choice** back on from the model menu.

## Direct chat with llama.cpp

Select **llama.cpp** to open a GGUF without the Ollama service. If the service is off, the app chooses this mode when it finds both the engine and a GGUF. A compatible `llama-server` build with its libraries is required. The app looks on `PATH`, then in `%LOCALAPPDATA%\Programs\Ollama\lib\ollama`. You can set `INFERENCE_LLAMA` to the absolute path of `llama-server.exe` before startup.

The catalog reads, at startup, the **models** folder next to `inferenza-ui.exe` (legacy **modelli** is also scanned), files or folders listed in `INFERENCE_MODELS` as absolute paths separated by the platform path separator, and manifests from `OLLAMA_MODELS` or `%USERPROFILE%\.ollama\models`. To add a GGUF, copy it into **models** and reopen the window. Files already installed by Ollama do not need copies. The app reads GGUF v2 and v3 metadata. Architecture and chat-template compatibility depend on the `llama.cpp` version. Custom Ollama instructions are not imported from the GGUF.

Release resident Ollama models before a direct GGUF send. It starts a local process with a temporary key on `127.0.0.1` and the test port (default `11435`, override with `INFERENCE_TEST_PORT`), checks the PID before sending the request, and closes the process at the end of the response, on Stop, or on error. History stays in the app, but the model is reloaded every turn. This increases initial wait time.

**CPU** is the default. The hardware menu lists devices reported by the engine with `--list-devices`. **Layers to offload** sets the requested maximum (passing `all` only when the GGUF block count is known and fully covered; otherwise passing the numeric limit). An integrated GPU shares system RAM. An NPU is selectable only if the engine and driver expose it as a compute device. If an accelerated attempt fails before producing text, the app closes the process and retries once on CPU. Hover the warning to read the reason.

For Vulkan processes the app enables, only in the child `llama-server` process, a local explicit layer (`VK_LAYER_INFERENZA_vega_queue_compat`, DLL and manifest in `%TEMP%\Inferenza\vulkan-layer`): for queue requests without flags it uses `vkGetDeviceQueue` instead of `vkGetDeviceQueue2`, which is equivalent under the Vulkan 1.1+ specification. Requests with flags or `pNext` stay on `vkGetDeviceQueue2`. To disable the layer set `INFERENCE_NO_VULKAN_LAYER=1` before starting the app.

Field notes (Ryzen 5 3500U, Vega 8): without the layer `llama-server` exits with `vkQueueSubmit: Invalid queue` and the app falls back to CPU; with the layer the request on `Vulkan0` completes without fallback. In short 3-token chat checks startup and synchronization dominate, so short chats are not used as speed benchmarks. No general GPU speedup is claimed by Inferenza without a full confirmed A–B–B–A measurement exceeding 3% with non-lower quality.

## Chat

- Type the question and press **Ctrl + Enter**. Enter alone inserts a newline.
- **System** edits the session instructions. Conversations stay in app memory until close. An interrupted response stays readable and is excluded from later turns.
- **Stop** closes the stream. **Unload from RAM** releases the model and waits for Ollama confirmation. Files on disk stay intact.
- **AUTO** adjusts parameters on every send, independently of model choice. It starts from the profile and considers tokens from the previous turn, a text estimate, room for the reply, and remaining RAM. Context can grow up to 16,384 tokens, within model and memory limits. With little RAM it reduces batch and, with Ollama, keep-alive. Below half the RAM margin it also caps context at 2,048 tokens. A warning appears if the engine may truncate the conversation. These conservative rules do not claim a speed increase.
- Turn **AUTO** off to edit numeric values. A confirmed saved profile supplies thread, batch, and context for that model. For the configured Ollama alias and the legacy `locale-ottimizzato` alias, the GUI falls back to the installed parameters reported by Ollama. With neither source available chat starts at 4 threads, batch 512, and context 4096. Temperature `0.70` and `5` minutes keep-alive are the initial Ollama chat values.
- The personal server decides flash attention and KV cache at startup. The GUI does not restart it.

## Reading the data

Windows provides physical and available RAM. Ollama reports on-disk size in `/api/tags` and allocated memory in `/api/ps`. The bar shows in cyan the excess of allocated RAM over on-disk size, when positive. The model total already includes that part. Ollama `0.40.26` does not isolate KV-cache bytes alone. Active context is shown in tokens. The composer count uses text characters.

Tokens and speed come from Ollama's final counters. For time to first token (TTFT), the app subtracts from total duration the interval between the first text and the final message using Ollama timestamps. If reliable data is missing, the metric is omitted.

With `llama.cpp` the bar reports the process resident physical memory, including buffers, sampled after load and during streaming. Shared GPU RAM may be excluded. Speed and tokens come from the engine. TTFT is measured locally until the first text and includes startup, load, and a possible CPU retry.

## Trials with Ollama

**Measure** requires the personal server to have no resident model and uses an isolated Ollama process on the test port. It runs a warm-up and three repetitions, with temperature zero and a fixed seed. It reports median read and write speeds, model RAM, and the minimum sampled free RAM.

**Optimize** compares server settings, threads and batch. To confirm a configuration, typical-request time must drop by more than 3% in the alternating A–B–B–A trial and the score on the eight questions must not worsen. Both the GUI and CLI save confirmed profiles under `profiles/` in the working directory. An unsuccessful trial keeps the previous profile intact. **Use parameters in chat** copies the confirmed settings into manual mode. A confirmation is rejected if the minimum sampled available RAM during the comparison falls below the configured margin.

The GUI leaves Ollama startup settings and model files unchanged. The optional CLI flag `optimize <model> --apply` creates or updates the configured Ollama alias and persists server settings using `setx`. Restart Ollama for those server settings to take effect.

The eight quality questions require a single short answer. The check rejects alternatives, negations, and different numeric values even when they contain the expected value. It is a narrow check and may reject correct answers that add explanations.

Wait for trials to finish before using Ollama from other applications, starting other measurements, or compiling. The RAM margin beyond on-disk size is required for GUI measurements. In chat it is a warning. Close heavy apps if RAM is not enough.

## Build from PowerShell

Open PowerShell in the repository folder. Use Rust 1.100 or newer for the Windows main thread handle API. The expected toolchain is `stable-x86_64-pc-windows-gnu`. Some installations lack the assembler required by GNU `dlltool`. The small Rust adapter (`tools/dlltool.rs`) uses the LLVM linker (`rust-lld`) included in the toolchain. Its executable is only for Cargo during the build. `PATH` changes apply to the current PowerShell session.

```powershell
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
$env:RUSTUP_TOOLCHAIN = "stable-x86_64-pc-windows-gnu"
New-Item -ItemType Directory -Force target | Out-Null
rustc --edition 2021 tools\dlltool.rs -o target\dlltool.exe
$env:Path = "$($PWD.Path)\target;$env:Path"
$env:CARGO_BUILD_JOBS = "2"
$env:CARGO_ENCODED_RUSTFLAGS = "--remap-path-prefix=$env:USERPROFILE=/user" + [char]31 + "--remap-path-prefix=$($PWD.Path)=/inferenza"
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --release --locked
.\target\release\inferenza-ui.exe
```

To check the CLI use `.\target\release\ottimizzatore.exe status`. To exercise chat on a temporary server, leave Ollama RAM empty and start `.\target\release\inferenza-ui.exe --prova`. During that check the test port is already reserved and the two measurement buttons are disabled.

## Real engine checks

These commands are opt-in. Run the built executable outside Cargo and use one test at a time. The runtime checks for interfering processes, a busy port and personal models. Its synthetic inputs do not need your chat history. If more than one GGUF is listed, add `--model` with the exact catalog name.

```powershell
.\target\release\inferenza.exe api-check --device cpu
.\target\release\inferenza.exe runtime-check --device cpu
.\target\release\inferenza.exe context-check --profile hermes --device Vulkan0 --layers 12
.\target\release\inferenza.exe hermes-check --device Vulkan0 --layers 12
```

`runtime-check` simulates a crash by stopping its own test child and checking the restart. `hermes-suite` adds synthetic multi-turn, longer output, cancellation, credential replacement and reconnection probes. None of these commands uses the production port. Use the GUI or the CLI command `serve` for production.

### Original Ollama and direct-chat checks

With Ollama active, at least one local chat model installed, and no model in RAM, you can run the real-engine checks sequentially. Do not start other builds or measurements while the engines are under test.

```powershell
cargo test --bin inferenza-ui alias_reale_senza_caricare_modelli -- --ignored --nocapture --test-threads=1
cargo test --bin inferenza-ui chat_reale_ -- --ignored --nocapture --test-threads=1
```

The Ollama trial checks the response, interruption of the second turn, and unload. The `llama.cpp` trial uses the first GGUF and checks that the answer to `17 + 26` contains `43`, that metrics are available, and that the port becomes free again. To also check Stop with `llama.cpp` set `INFERENZA_TEST_STOP=1` in the test session. To request an accelerator set `INFERENZA_TEST_DEVICE` to its identifier (for example `Vulkan0`) and optionally `INFERENZA_TEST_STRATI` (for example `33` for a 32-block model). Any fallback to CPU is reported in the log.
