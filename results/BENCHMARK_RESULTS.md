# Adaptive search and confirmation • 27 December 2026

[Screening by layer](CPU_VS_IGPU.md) · [Search and complete ABBA data](adaptive.jsonl) · [System](SYSTEM_AUDIT.md) · [Memory](MEMORY_ANALYSIS.md)

One Windows 11 Ryzen 5 3500U laptop, eight logical processors, shared Vega 8, 9.93 GiB physical memory. The same 2,707,514,688-byte Huihui Qwen3.5 4B Q4_K_M text GGUF and llama-server 1.2.0-dev 868803eb5 were used throughout. The experiment header contains the model and component digests. Measurements used the Rust development harness with the installed engine on 127.0.0.1 port 11435. No compiler ran during measurements. Use the same binaries, model and power conditions when attempting replication.

## Reproduction

Run these commands separately with the exact catalog name if needed. The first command explores layers. The second uses its best mixed-workload offload count as the starting point. `optimize` can replace a local profile only with a confirmed result.

```powershell
.\inferenza.exe benchmark --profile hermes
.\inferenza.exe optimize --profile hermes --layers 33
```

One slot, 64,000 configured, Flash Attention on unless specified, no fit, repack or prompt reuse. The server was started fresh for each row, with the Windows file cache left alone. Its first request was a short sum. The second timed request was resident, with 64 actual prompt tokens, temperature 0, seed 42, thinking disabled, and either 16 tokens for screening or 48 for confirmation. The other seven exact checks ran after the timed request during confirmation. Read top-level rates or `resident.timings`. The last rates inside `stats` can describe a subsequent quality question.

## Search

The [initial sweep](layers.jsonl) identified CPU and full offload as finalists. The partial ABBA at the end of that file is excluded. In the next run 17 screening points completed, one timed out and three were skipped. Each point has a single observation, so do not rank small differences as reliable. At 128/64 and q4_0 K/V the thread sweep gave the following rates in tokens/s.

| Threads | CPU prompt | CPU decode | Vega 33 prompt | Vega 33 decode |
| ---: | ---: | ---: | ---: | ---: |
| 2 | 8.10 | 4.61 | 31.11 | 6.02 |
| 4 | 12.17 | 5.86 | 32.06 | 5.82 |
| 6 | 16.73 | 6.85 | 37.44 | 6.36 |
| 8 | 18.39 | 7.45 | 36.85 | 6.59 |

At eight threads the GPU 32/32, 256/64 and 512/64 variants reached 33.28/6.61, 29.78/6.00 and 29.95/6.07 prompt/decode. Windows sleep coincided with the 64/64 load timeout. That point is unknown. The harness now rejects a suspension spanning a trial or confirmation. No such sleep was recorded in the complete ABBA.

With batch 128, micro batches 16, 32 and 128 reached 18.35/7.47, 33.30/7.75 and 34.51/7.08 respectively. At 128/32, q8_0 K/V reached 34.29/7.56, mixed q8_0/q4_0 reached 30.81/7.68 and auto Flash with q8_0 reached 34.38/7.10. The [memory guard](MEMORY_ANALYSIS.md) excluded F16/F16, F16/Q8 and the Flash-off F16 trial. This progressive selection leaves untested combinations, including further CPU cache tuning. A winner among tested settings is not a global optimum.

## Independent launches A–B–B–A

A used CPU, eight threads, 128/64, q4_0 K and V. B used Vulkan0, all 33 offloads confirmed, eight threads, 128/32, q8_0 K and V. Both requested Flash Attention on. Times below are seconds. Load ends at readiness. TTFT and wall refer only to the timed resident request.

| Run | Load | First request | Resident TTFT | Resident wall | Prompt t/s | Decode t/s | 512/128 estimate | Free GiB min | Quality |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A1 | 14.77 | 2.70 | 4.07 | 11.970 | 15.82 | 5.95 | 53.89 | 0.99 | 7/8 |
| B1 | 8.84 | 4.13 | 2.32 | 10.494 | 28.13 | 5.75 | 40.46 | 1.09 | 7/8 |
| B2 | 15.58 | 4.47 | 2.11 | 8.765 | 31.04 | 7.06 | 34.63 | 1.15 | 7/8 |
| A2 | 14.51 | 2.53 | 3.82 | 11.817 | 16.84 | 5.88 | 52.18 | 1.09 | 7/8 |

Two samples per side. The arithmetic means equal the two-point medians. Individual rows show the full range. CPU averaged 16.33 prompt, 5.91 decode and 3.94 s TTFT. Vega averaged 29.58 prompt, 6.40 decode and 2.21 s TTFT. **Measured resident time decreased 19.03%**, from 11.893 to 9.630 s. The paired decreases were 12.33% and 25.82%. Decode alone was slower on B1 than A1.

The profile decision uses `512 / prompt_tps + 128 / generation_tps` per launch. Its mean decreased from 53.032 to 37.548 s, **29.20% projected**, above 3% in both pairs. No 512/128 request was timed. Each launch missed the same eighth exact-answer check. This supports parity only on that narrow set. No Vulkan errors or truncation were observed. Peak per-process GPU Compute reached 96.27% and 95.75%. Minimum free memory across all four launches was 1,012.5 MiB, above 700 MiB.

Only the Hermes profile was saved locally. This comparison changes the device, cache and micro batch together. It cannot isolate a GPU-only gain, predict interactive agent accuracy or establish sustained thermal stability. See [Hermes trials](HERMES_INTEGRATION.md) for client overhead and response quality.
