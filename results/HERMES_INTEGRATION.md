# Hermes Agent integration • 27 December 2026

[Client instructions](../docs/HERMES.md) · [Hardware and versions](SYSTEM_AUDIT.md) · [Context tests](LONG_CONTEXT_REPORT.md) · [API verification](API_COMPATIBILITY.md)

Windows 11 x64, Ryzen 5 3500U, Radeon Vega 8, 9.93 GiB physical memory. Installed Hermes Agent 0.16.0 at revision 197337cc47, llama-server 1.2.0-dev 868803eb5. The same Huihui Qwen3.5 4B Q4_K_M text GGUF was used for all new requests. The installed agent requires 64,000 tokens. The harness verifies that value at the server, identifies the model as `inferenza-local` and checks rejection of keyless chat before launching the client. Only the test port on 127.0.0.1 was used.

## Arithmetic with a fresh client

All trials used one slot, Vulkan0, Flash Attention on, no repack and no automatic fit. Each row represents one successful transport, so its value is also its only observation. No estimate of dispersion is available. Engine time is the server total. Client time includes agent startup and processing, with the server already running.

| Trial | Offload, threads, batch/micro, cache | Input + output tokens | Prompt / decode t/s | Engine s | Client s | Minimum free GiB | Peak compute | Exact 43 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| Owner's earlier run | 12 requested, 4, 128/64, Q4 | 686 + 57 | 19.09 / 3.90 | 50.30 reported | unknown | 1.93–2.15 observed | 86% sample | yes |
| [Local repeat](hermes-reference.jsonl) | 12/33, 4, 128/64, Q4 | 741 + 53 | 19.20 / 2.85 | 56.86 | 73.04 | 1.15 | 97.18% | yes |
| [Tuned single query](hermes-q8.jsonl) | 33/33, 8, 128/32, Q8 | 731 + 56 | 36.02 / 6.15 | 29.23 | 43.91 | 1.74 | 100% | yes |

The local 12-layer launch took 10.89 s. The tuned launch took 9.09 s. Its prompt rate was close to the prior report while decode was slower. Startup and output lengths varied. There is no matched client-level performance claim. The comparable paired speed test is [reported separately](BENCHMARK_RESULTS.md).

## Multiple turns and reconnection

Each suite used fresh temporary configuration, custom provider, 64,000 requested and observed, 33/33 actual offloads, eight threads, 128/32, Q8 K/V, Flash Attention on. Each stage was observed once per suite. The two suites used different generation options, so they cannot be pooled. Updated requests use temperature 0, seed 42 and request thinking off. Repeated turns use `--continue` within that same isolated session. Server logs can report only the newly evaluated part of a cached prompt.

| Stage | [Initial suite](hermes-suite-first.jsonl) | [Stricter suite](hermes-suite.jsonl) | Updated client time |
| --- | --- | --- | ---: |
| Remember CITRUS and compute 17 + 26 | Expected number absent | Expected number absent | 38.30 s |
| Recall without including the word in the next question | Empty stdout despite successful exit | Exact CITRUS | 15.45 s |
| Generate longer text | 133 words containing GREEN. Exact ending was not checked | 103 words, required final GREEN missing | 37.73 s |
| Interrupt a long request | Interrupted, health ok | Interrupted, health ok | 11.65 s |
| Restart with a fresh key, then 9 × 7 | Old credential rejected, exact 63 | Old credential rejected, exact 63 | 36.75 s |

**The stricter suite failed two of five checks.** A completed client process can return empty or wrong text. The initial suite checked process status too loosely. The updated harness checks actual output and hardware separately, retains stage results and exits with an error on failed checks. It does not retry to obtain a better answer. The long-text prompts differed slightly. The revised criterion requires at least 70 words and the final keyword. Neither run tested an entire 64K conversation.

Both suites had 100% peak PID Compute. The minimum free memory was 1.72 GiB initially and 1.49 GiB on the stricter run. The latter had startup times of 9.35 s and 14.58 s. No Vulkan error or truncation was reported. For interruption the harness closes only its owned Hermes job after evidence of request activity and checks server health. Metrics in that row can belong to the previous completed generation. No interrupted completion speed is claimed.

The first run and the 12-layer repeat had Python diagnostic flags despite successful process exits. Sanitized first-suite frames point to threading and subprocess. Native pipe decoding was a possible cause. After limiting the child search path and separating native decoding from UTF-8 CLI output the stricter suite had no such flags. No full diagnostic text was retained, so the exact cause remains unconfirmed.

## Isolation and limits

The temporary home, working directory and environment exclude personal chat history and inherited provider credentials. Rule loading, plugin discovery, MCP, memory and bundled skills are disabled for the probe. The installed `context_engine` definition was checked for empty tools and includes. No operational tools, command execution, delegation or external inference were requested. The settings constrain the client and are not an OS network sandbox. Output is treated as data only. The tool schema was separately forced in a synthetic API probe with no implementation. It established a valid call shape for that one input. It did not establish general agent reliability.

Use a 64,000 server allocation for this Hermes release, with short real inputs around 1,000 tokens including system text as a starting budget. Require independent checks on arithmetic and exact formatting. Keep the installation for supervised text use.
