# Inferenza for Windows

**v0.2.0-beta.1** · [Install](results/RELEASE_READINESS.md) · [Build from source](AVVIO.md#build-from-powershell) · [Local API](docs/API.md) · [Rapporto in italiano](results/RAPPORTO_FINALE.md) · [Apache 2.0](LICENSE)

Chat with a local model, run a GGUF server on your PC, and measure which settings work best with the RAM you have. Inferenza runs one model at a time and works on CPU alone. A compatible integrated GPU can take on part of the workload through Vulkan.

![Desktop chat showing session selection, available RAM and the model settings panel](docs/desktop.png)

*Chat view from the earlier desktop beta. Version 0.2 adds a separate Server workspace.*

## Get started

You need Windows 10 or 11 x64, enough free RAM for the model and engine, and one of these setups.

| Goal | Install separately | Start here |
| --- | --- | --- |
| Chat with a model already in Ollama | Ollama and a local text model | Open `inferenza-ui.exe` and choose **Ollama** |
| Chat directly with a GGUF | `llama-server.exe`, its libraries and a text GGUF | Open `inferenza-ui.exe` and choose **llama.cpp** |
| Connect a local application | Same llama.cpp setup | Choose **Server** in the GUI or run `inferenza.exe serve` |
| Compare Ollama configurations | Ollama and a local text model | Run `ottimizzatore.exe` for CLI usage |

Extract the **unsigned Windows ZIP** into a new folder. The [installation guide](results/RELEASE_READINESS.md) explains how to verify its SHA-256. If you have the source tree, [build the three executables](AVVIO.md#build-from-powershell) and use the `target\release` folder. Models, engines and drivers are installed separately.

For llama.cpp, put your GGUF in `models\` beside the executables or configure `INFERENCE_MODELS`. If discovery fails, set `INFERENCE_LLAMA` to the absolute path of `llama-server.exe`. See [model discovery and RAM settings](AVVIO.md).

## Start a local server

Release any resident Ollama model first. From PowerShell in the executable folder, run the following commands. With multiple models, add `--model "exact catalog name"` to the second command.

```powershell
.\inferenza.exe models
.\inferenza.exe serve
```

Leave this terminal open. From a second terminal in the same folder, run `.\inferenza.exe status` and `.\inferenza.exe copy-key`. Use the key only in a trusted local client. Clipboard history can retain it.

| Client setting | Default |
| --- | --- |
| OpenAI-compatible base URL | `http://127.0.0.1:8080/v1` |
| Model ID | `inferenza-local` |
| Authentication | Bearer key from the running session |

Run `.\inferenza.exe stop` when finished. The [API guide](docs/API.md) describes supported requests and the [Hermes guide](docs/HERMES.md) covers an optional text-only integration.

## Measure before tuning

Stop the server and keep other engines and compilers idle. Run `.\inferenza.exe benchmark --profile chat` to compare offload settings. Run `.\inferenza.exe optimize --profile chat` separately to search for a profile. Automatic mode starts on CPU until a matching profile is confirmed.

A candidate must reduce the projected request time by **more than 3%** in paired A–B–B–A trials, preserve the eight-question quality score and stay above the RAM margin. The [methodology](docs/HARDWARE.md) covers all seven profiles, the default 700 MiB margin and how settings are saved.

### One measured example

On a Ryzen 5 3500U laptop with 9.93 GiB visible RAM, a 4B Q4_K_M model and the Hermes profile, changing the device, cache and micro batch together reduced average resident request time by **19.03%**.

| Configuration | Average time for 64 input and 48 output tokens | Exact answers |
| --- | ---: | ---: |
| CPU, 8 threads | 11.893 s | 7/8 |
| Radeon Vega 8, 33 layers | 9.630 s | 7/8 |

Two launches per configuration on one PC. The [full comparison](results/BENCHMARK_RESULTS.md) separates measured latency from projected throughput. The [Hermes tests](results/HERMES_INTEGRATION.md) also show two content failures. Review model output before using it.

## Documentation

- [Desktop and CLI guide](AVVIO.md) · [Hardware](docs/HARDWARE.md) · [Vulkan](docs/VULKAN.md)
- [Test system](results/SYSTEM_AUDIT.md) · [Memory](results/MEMORY_ANALYSIS.md) · [Context limits](results/LONG_CONTEXT_REPORT.md) · [API verification](results/API_COMPATIBILITY.md)
- [Release notes](CHANGELOG.md) · [Roadmap](ROADMAP.md) · [Contributing](CONTRIBUTING.md) · [Security](SECURITY.md)

Inferenza is licensed under the [Apache License 2.0](LICENSE). Fonts and other dependencies retain their [third-party licenses](THIRD_PARTY_NOTICES.md).
