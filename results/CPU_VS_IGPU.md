# CPU versus Vega 8

## Progressive screening

[Raw rows](layers.jsonl) · [Hardware and versions](SYSTEM_AUDIT.md) · [Confirmation](BENCHMARK_RESULTS.md)

Windows 11 x64, Ryzen 5 3500U, Radeon Vega 8, llama-server 868803eb5, local Huihui Qwen3.5 Q4_K_M. One process per row, four CPU threads, 64,000 context, Flash Attention on, q4_0 K/V, 128/64 batch, one slot, fit and repack off. The compatibility layer is enabled for Vulkan. After the arithmetic first request, the timed request used 64 uncached prompt tokens and 16 generated tokens. All nine screening arithmetic answers were correct. The last column estimates 512 prompt and 128 generated tokens from measured rates. Lower is better.

| Layers offloaded | Prompt t/s | Generation t/s | Minimum free MiB | Projected seconds |
| ---: | ---: | ---: | ---: | ---: |
| 0, CPU | 10.83 | 5.21 | 1,123 | 71.9 |
| 4 | 14.95 | 3.66 | 1,352 | 69.2 |
| 8 | 18.98 | 3.90 | 1,650 | 59.8 |
| 12 | 19.02 | 3.95 | 1,597 | 59.3 |
| 16 | 18.85 | 3.28 | 1,766 | 66.1 |
| 20 | 15.22 | 2.64 | 1,744 | 82.1 |
| 24 | 20.05 | 2.88 | 1,849 | 70.0 |
| 28 | 21.46 | 3.23 | 1,854 | 63.4 |
| 33, all | 24.85 | 4.48 | 1,810 | 49.2 |

CPU had the fastest generation in this first sweep. Full offload won on prompt rate and the mixed estimate. At 20 layers even the mixed estimate was slower than CPU. The output layer counts toward the 33. A higher offload count does not imply a monotonic speedup.

One observation per point provides no estimate of dispersion. The first attempted confirmation retained only A1, B1 and B2. Missing A2 invalidates that comparison. Those rows are included for audit and excluded from every gain calculation. Measurements in the [later independent search](adaptive.jsonl) were substantially different, including a faster CPU at eight threads. Only within-run paired results are used for confirmation. See [the final benchmark report](BENCHMARK_RESULTS.md) for per-side repetition counts and variability.
