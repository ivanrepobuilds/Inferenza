# Occupied context • 27 December 2026

[Raw run](context.jsonl) · [Hardware and versions](SYSTEM_AUDIT.md) · [GGUF metadata](model.json)

One request per level, fresh process, Vulkan0 with 33 of 33 layers, 4 threads, 128/64 batch, q4_0 K and V, Flash Attention on, one slot. No repack, automatic fit off. All measurements use the same local Qwen3.5 Q4_K_M text GGUF. The application rendered the chat template, sized the deterministic Rust prompt using the actual tokenizer and checked the reported usage. The 256-token reserve covers the reply and framing. Each retrieval request allowed 48 output tokens.

| Target | Actual input | Generated | First text | Request time | Prompt rate | Free RAM minimum | IDs recovered |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1,024 | 1,021 | 12 | 33.79 s | 36.45 s | 30.23 t/s | 1.83 GiB | 3/3 |
| 2,048 | 2,045 | 12 | 78.13 s | 80.81 s | 26.18 t/s | 2.01 GiB | 3/3 |

The beginning, middle and end contained different numeric identifiers. All six were returned in the correct order. The server and tokenizer agreed. There were no cached input tokens and no reported truncation. No per-level variance estimate is possible from one observation. Repeated filler and three simple keys make this an easier task than reasoning over a long codebase.

The next step, 4,096 tokens, was projected at **156.46 seconds for input alone** using the last measured rate. The interactive test budget is 120 seconds per level. 4K, 8K, 16K, 32K, 48K and the largest prompt below 64K were therefore skipped. This is a latency bound for this experiment. It does not show that a larger context cannot fit in memory.

| Meaning | Tokens |
| --- | ---: |
| Theoretical GGUF context | 262,144 |
| Server size confirmed by /props | 64,000 |
| Largest verified retrieval input | 2,045 |
| Total usage for that request | 2,057 |
| Initial interactive budget recommended on this PC | about 1,000 input tokens, including system text |

For Hermes 0.16.0 configure the full 64,000 and keep the actual input short. 1K already took over half a minute to first text. The 1K recommendation is a practical starting point, not a latency guarantee. For other clients a smaller allocation can be tested independently. The [memory report](MEMORY_ANALYSIS.md) separates cache allocation and physical pressure.

## Confirmed profile with q8_0

The [first Q8 attempt](context-q8-interrupted.jsonl) reached 1,021 tokens in 39.41 s with 3/3 identifiers, then Windows went to sleep during the 2K attempt. The suspension guard rejected that measurement. The [complete repeat](context-q8.jsonl) used a temporary execution request during the bounded measurement. Settings were eight threads, 128/32, 33/33 on Vulkan0, q8_0 K/V and Flash Attention on. The model, engine, prompt construction and 64,000 allocation were unchanged.

| Target | Actual input | Generated | First text | Request time | Prompt rate | Free RAM minimum | IDs recovered |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1,024 | 1,021 | 12 | 30.81 s | 33.41 s | 33.16 t/s | 1.83 GiB | 3/3 |
| 2,048 | 2,045 | 12 | 76.03 s | 78.53 s | 26.90 t/s | 1.79 GiB | 3/3 |

Across both valid Q8 1K observations the median wall time was 36.41 s and the range was 33.41–39.41 s. Only one valid Q8 2K trial is available. The complete repeat recorded peak system page inputs of about 2,703 and 49,994 pages/s. Both prompts matched the template count, with no truncation reported. Offload and Compute were verified. The 4K projection was 152.24 s, again above the budget. The maximum verified length remains unchanged.

Q8 consumed 500 MiB more KV allocation than Q4. Retrieval was equally successful at these lengths. The CPU thread count and micro batch also changed, so the timings cannot isolate the effect of KV precision. Neither test establishes attention quality at 64K.
