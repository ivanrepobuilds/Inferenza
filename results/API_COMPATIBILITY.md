# API interoperability • 27 December 2026

[Raw API probe](api.jsonl) · [Host inventory](SYSTEM_AUDIT.md) · [Client guide](../docs/API.md)

One test session on IPv4 loopback, port 11435. llama-server 1.2.0-dev 868803eb5 and the local Qwen3.5 Q4_K_M text model, alias `inferenza-local`. Vulkan0 33/33, 4 threads, 64,000 configured, 128/64, q4_0 K/V, Flash Attention on, one slot. Load 21.07 s, free RAM minimum 1.03 GiB, PID peak Compute 100%. No sample variance from one run. Each row covers the specific tested interaction.

| Interface or condition | Observed |
| --- | --- |
| GET /health | Readiness status ok |
| GET /v1/models | Authenticated lookup returned the selected alias |
| POST /v1/chat/completions | Correct text in streamed and ordinary responses |
| Missing or incorrect inference key | 401. Wrong key returned an error object with code, type and message |
| Malformed messages | 400, JSON error with code, type and message |
| SSE with usage | Two content events, correct answer, 27 prompt and 3 completion tokens, DONE received |
| Cancel on first content | Client returned after 0.21 ms. Follow-up returned 200 and correct text after 1.18 s |
| Parameters | Temperature 0, seed 17 and top_p 1 accepted. One-token cap observed with finish reason length |
| Two concurrent clients | Both 200, correct distinct answers and matching aliases. Connections overlapped 1.72 s. One slot reported |
| Forced inert tool schema | Server accepted the schema with 200. Model returned one syntactically valid mark call and the exact expected argument. No invocation |

A client-side close and successful follow-up do not time the release of server computation. The overlap measures client intervals. It does not imply parallel model decoding. The forced tool test cannot establish autonomous tool selection, broad parameter semantics or general OpenAI compatibility. No embeddings, images, remote media, multiple-model routing, Responses API or executable tools were tested.

## Supervised restart and authentication

The [lifecycle run](lifecycle.jsonl) used the automatically matched Hermes profile, Vulkan0 33/33, eight threads, 128/32, q8_0 K/V, Flash Attention on and a 64,000-token server. One simulated crash of the owned child caused one restart on 11435. Startup times were 10.20 and 9.95 s, with a sampled minimum of 1.87 GiB available. Status reported the confirmed profile both times. Process IDs were removed from the exported records. No generation rate or quality was measured here.

After recovery, anonymous GET /health returned 200. Anonymous GET /v1/models returned 401 and the keyless chat probe was rejected. The backend exposes local readiness without a key. Restrict access to a trusted machine. A separate [Hermes restart](HERMES_INTEGRATION.md) checked rejection of the old key across sessions. A crash restart within one session retains the current credential.

In a [second launch](stop.json) using the same profile the controller verified the owned child by its parent and observed its working set above 50 MiB while status was still loading. Remote stop returned the session to stopped in 0.40 s including the control command and parent exit. The child exited and the supervisor returned zero. This single trial covers cancellation during loading, without a generation or a variance estimate.
