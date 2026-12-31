# Benchmark environment

The [December 2026 measurements](BENCHMARK_RESULTS.md) come from one Windows 11 x64 laptop. They describe the hardware and engine used for the tests. Other configurations can have different results.

| Component | Test configuration |
| --- | --- |
| Processor | AMD Ryzen 5 3500U, 4 cores, 8 logical processors |
| Memory | 9.93 GiB visible to Windows, 700 MiB free-memory guard |
| Graphics | Integrated Radeon Vega 8, driver 27.20.1026.1, shared system memory |
| Runtime | llama-server 1.2.0-dev, build 1, revision `868803eb5` |
| Ollama | 0.40.26, no resident model during GGUF trials |
| Model | Huihui Qwen3.5 4B Q4_K_M text GGUF, 2,707,514,688 bytes |
| Model SHA-256 | `423f10b6ec2d99c3378143d7cd3b80eb4887b3ed92103103ac59173b404f4f7c` |
| Optional client | Hermes Agent 0.16.0, revision `197337cc47` |
| Toolchain | Rust 1.101.0, x86_64-pc-windows-gnu, LLD |

The tested engine needed a child-process `GGML_BACKEND_PATH` pointing to its own `vulkan/ggml-vulkan.dll` to enumerate Vulkan0. The [Vulkan guide](../docs/VULKAN.md) describes the compatibility layer. Shared GPU usage overlaps physical RAM.

Trials used a single local model on loopback port 11435. The [experiment records](adaptive.jsonl) include component hashes and per-run settings. The records contain synthetic test metrics. No model weights, user conversations or saved profiles are required to read them.

See the [measurement protocol](../docs/HARDWARE.md), [client verification](API_COMPATIBILITY.md) and [memory analysis](MEMORY_ANALYSIS.md) for reproduction details and limitations.
