# Hardware, workload selection and experiments

Use a Windows x64 PC with enough available physical memory for the chosen GGUF plus engine allocations and the configured margin. This project has been exercised on one 4-core Ryzen 5 3500U with eight logical threads, about 9.93 GiB visible RAM and integrated Vega 8 graphics. See [the audit](../results/SYSTEM_AUDIT.md). The server works without a dedicated GPU.

## Profiles

| ID | Name | Initial context ceiling | Starting batch / micro batch |
| --- | --- | ---: | ---: |
| chat | Local Chat | 4096 | 128 / 64 |
| agent | AI Agent | 8192 | 128 / 64 |
| hermes | Hermes Agent | 64000 required | 128 / 64 |
| coding | Coding Assistant | 8192 | 128 / 64 |
| long | Long Context | 64000 | 128 / 64 |
| low | Low Memory | 2048 | 64 / 32 |
| custom | Custom API | 4096 | 128 / 64 |

These values seed the search. They are unconfirmed until measured for the selected profile. GGUF metadata limits context. All profiles use the same narrow quality and throughput protocol. A coding or agent label does not validate code generation or agent reasoning. Override settings with `--context` (512 through 64000 in steps of 256), `--threads`, `--batch`, `--ubatch`, `--k`, `--v`, `--flash`, `--layers` or `--device`. The micro batch cannot exceed the batch. Manual settings bypass saved settings. For full allocation choose the GGUF block count plus one output layer.

## Search and evidence

Run built binaries directly. `cargo run` leaves Cargo active and blocks measurement. Stop the production server first. CLI experiments emit newline-delimited JSON. Keep raw results in a private directory. Example for an already screened GPU with 32 blocks plus output.

```powershell
.\inferenza.exe optimize --profile hermes --layers 33 | Tee-Object -FilePath local-trials.jsonl
```

1. `benchmark` screens the seed, CPU and progressive offload counts 4, 8, 12, 16, 20, 24, 28 and all when known. Consecutive incompatible offloads terminate that branch. An explicit `--layers` limits offload screening to that value and CPU.
2. `optimize` also tries 2, 4, 6 and 8 threads on the CPU and GPU finalists. It explores batch sizes 32–512 and micro batches 16–128 by powers of two, q4_0, q8_0, f16 and mixed caches, then Flash Attention on, auto and off where compatible. Each axis starts from the best observed result. Quantized V with flash off is excluded. Larger caches can be skipped using the sampled q4_0 KV allocation, the larger relative block width and the free-memory floor. This is a conservative screening heuristic. The RAM watchdog remains active.
3. Each launch checks physical free memory and PID ownership. A short arithmetic request exercises first use. A fixed synthetic resident request disables prompt reuse. At temperature 0 the engine reports prompt and generation rates. Screening uses 16 output tokens. Confirmation uses 48. A lower `512 / prompt_rate + 128 / generation_rate` is better. This represents a projected workload, distinct from elapsed seconds. Cold start here means a new process. Windows file caches are left alone.
4. Two launches per finalist in A–B–B–A order must pass both paired comparisons and the aggregate comparison by strictly more than 3%, with non-lower exact-match scores on eight questions, no observed truncation or Vulkan error, sufficient RAM and verified hardware. If two devices qualify they are compared. A single-device search can compare two settings on the same device.
5. Only `optimize` saves confirmed results, atomically in `%LOCALAPPDATA%\Inferenza\profiles`. Hardware labels, visible RAM, backend version, backend component hashes and the model SHA-256 are checked again. The loader recomputes the scores and quality comparisons. Retest after a driver-only upgrade or a change in power/thermal conditions. Old Ollama profiles remain separate.

## Safety and interpretation

The default RAM margin is 700 MiB. Keep a larger reserve if the PC is busy. Abort if pressure grows. Automatic checks cover the current session, known engine and compiler names, the test port and local Ollama. External programs can still start independently. A GPU counter is per-process, sampled roughly once per second. Short spikes and unrelated user load can affect results. Integrated GPU memory overlaps system RAM. Never add shared GPU bytes to working set or private commit. System page-ins include mapped model reads. They cannot establish page-file traffic alone.

Use `context-check` with the requested cache and device to evaluate actual prompt occupancy. It stops on failed retrieval, timeout or memory protection. See [context results](../results/LONG_CONTEXT_REPORT.md). Long prompts, thermal throttling and other quantizations can reverse a ranking.

During bounded measurements the worker uses a temporary [Windows thread execution request](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-setthreadexecutionstate) to avoid automatic idle sleep. It leaves the display, manual sleep and power plan alone and restores the prior request when done. Serving does not use this request. A separate check compares Windows uptime to [unbiased interrupt time](https://learn.microsoft.com/en-us/windows/win32/api/realtimeapiset/nf-realtimeapiset-queryunbiasedinterrupttime) and rejects measurements interrupted by more than one second of suspension.
