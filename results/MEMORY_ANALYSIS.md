# Memory on Vega 8 • 27 December 2026

[System](SYSTEM_AUDIT.md) · [GGUF metadata](model.json) · [12-layer run](hermes-reference.jsonl) · [Adaptive trials](adaptive.jsonl) · [Occupied context](context.jsonl)

## What is actually allocated

The local Qwen3.5 Q4_K_M text blob is 2,707,514,688 bytes. Its separate projector is excluded. It reports 32 blocks, full attention interval 4, four KV heads, key and value dimensions 256 and recurrent SSM parameters. The [Qwen model card](https://huggingface.co/Qwen/Qwen3.5-4B) describes eight groups of three Gated DeltaNet layers and one gated attention layer. The tested GGUF is a derivative. Local engine output confirms **8 KV layers**, and separately reports a **50.25 MiB** recurrent state allocation at one slot. Applying a full-attention formula to all 32 blocks would overstate KV and omit recurrent buffers.

At 64,000 configured tokens and 12/33 offloaded layers, the backend allocated 351.56 MiB of KV on CPU and 210.94 MiB on Vulkan0. Recurrent buffers were 33.50 and 16.75 MiB. The reported Vulkan model buffer was 1,217.22 MiB and its compute buffer was 84.81 MiB. These numbers describe engine buffers. Windows may account for the same pages in multiple counters.

| K and V formats | Reported KV MiB | Difference from q4_0 pair |
| --- | ---: | ---: |
| q4_0 / q4_0 | 562.50 | 0 |
| q8_0 / q4_0 | 812.50 | +250 |
| q8_0 / q8_0 | 1,062.50 | +500 |

One screening launch per row at the matching 33-layer, 8-thread, 128/32, flash-on point. The q4_0 pair's total was also observed at the other offload levels. No independent estimate of measurement variability for the mixed cache. The engine reported a fixed allocation even with short input. Buffer size alone cannot tell us how much context the model attended to or how much the OS kept resident.

The F16 variants were skipped at 64K. Scaling the observed q4_0 cache by the largest candidate block width gave a conservative potential increase of about 1,437.5 MiB. This exceeded the allowed growth after the safety margin and screening reserve. That bound is deliberately conservative for mixed formats. Flash Attention off was paired with F16 V, so its speed remains unknown.

## Windows evidence

In the completed Hermes 12-layer reference the minimum physical RAM available was **1.15 GiB**. Peak working set 2.87 GiB, private commit 4.36 GiB and shared GPU allocation 2.16 GiB were sampled independently. The peak PID CPU share was 50.28% across eight logical processors. Peak Compute on the busiest matching GPU engine was 97.18%. These are sample maxima and can occur at different times. Never add those three memory figures.

Sampling tracks physical free memory about every 150 ms. Slower counters are sampled about once per second. K32GetProcessMemoryInfo reports cumulative process page faults, including soft faults. PDH Pages Input/sec covers the entire system, including file mappings. The 12-layer run saw a peak of about 141,982 pages/s. This does not isolate page-file reads. The short occupied-context runs likewise showed page-in peaks. Neither zero paging nor sustained swapping can be inferred. No paging settings were changed.

An early low-headroom preflight refused to load. A separate 12-layer attempt hit the configured 700 MiB floor while starting Hermes. The supervisor stopped the test children. Precise low-water telemetry was not retained for that aborted early attempt. The later successful trial began with 3.79 GiB free. Different background load, model residency, shared mappings, sampling interval and Windows cache state can change the observed floor. The recommendation is to wait for headroom, never to lower the margin for a better result.

## Confirmed profile

Two starts per side in the [complete comparison](BENCHMARK_RESULTS.md). The CPU had 0.99–1.09 GiB free at its low points. Vega had 1.09–1.15 GiB. Maximum sampled working set was 4.07 GiB on CPU and 3.98 GiB on Vega. Peak private commit reached 1.84 and 5.52 GiB respectively. The Vega shared allocation reached 2.91 GiB. Peak CPU usage reached 100% in the CPU runs and 12.69% in the Vulkan runs. System page-in peaks ranged from about 4,506 to 49,438 pages/s for the two Vulkan launches and reached about 660,000 pages/s for CPU. This includes model loading. It is not a measurement of sustained paging to disk.
