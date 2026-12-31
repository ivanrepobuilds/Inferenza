# Roadmap

## Windows beta validation

- Repeat the tests on another Windows x64 PC, including a CPU-only configuration. Measure wake from idle and long-running memory behavior.
- Verify more llama-server versions and more than one text model. Include a backend where quantized KV or Flash Attention is unavailable.
- Repeat the latency comparison with longer input and output, several independent paired rounds and a controlled power state. Recheck after GPU driver changes.

## Further experiments

- Compare retrieval across K/V cache formats at equal occupied lengths.
- Add coding and agent-specific quality sets using synthetic, non-executable fixtures.
- Evaluate a user-scoped credential store and signed installers. Keep foreground, service-free use available.
- Run the optional Colab experiments separately on NVIDIA hardware.
