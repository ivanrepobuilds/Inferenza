# Inferenza v0.2.0-beta.1 for Windows x64

This beta includes desktop chat, a persistent local server for GGUF models and an Ollama optimizer. The portable Windows binaries are unsigned. The [changelog](../CHANGELOG.md) covers the transition from the earlier desktop build.

## Install

1. Download `Inferenza-v0.2.0-beta.1-windows-x86_64.zip` and its matching `.zip.sha256` file from the same trusted release.
2. Run the PowerShell commands below in the download directory. Stop if the hashes differ.
3. Extract the archive into a fresh folder. On Windows, the old GUI name `Inferenza.exe` collides with the new CLI name `inferenza.exe`.
4. Start `inferenza-ui.exe` and choose an engine. Follow the [quick guide](../AVVIO.md) for model discovery and CLI settings.

```powershell
$zip = 'Inferenza-v0.2.0-beta.1-windows-x86_64.zip'
$expected = (Get-Content "$zip.sha256" -Raw).Split(' ')[0]
if ((Get-FileHash $zip -Algorithm SHA256).Hash -ne $expected) { throw 'Checksum mismatch' }
```

The archive contains a separate `SHA256SUMS.txt` covering the packaged files. Checksums help detect corrupted downloads. The build has no Authenticode signature.

## Scope of verification

- The [Windows build procedure](../AVVIO.md#build-from-powershell) uses locked dependencies and the GNU toolchain. Automated checks run without loading a model. Three engine-dependent tests require explicit opt-in.
- Prior [hardware measurements](SYSTEM_AUDIT.md) cover one laptop and one text GGUF. Results can vary with available RAM, model, driver and workload. A dedicated GPU is optional.
- [API tests](API_COMPATIBILITY.md) cover loopback authentication, streaming, cancellation and restart on one backend. The tested health endpoint is readable without a key.
- [Long-context tests](LONG_CONTEXT_REPORT.md) verified retrieval with 2,045 input tokens. A 64,000-token allocation alone says little about interactive speed or retrieval quality.
- The [Hermes trials](HERMES_INTEGRATION.md) include two content failures. Review generated text before use and keep tool execution disabled.

No model weights, inference engines, drivers or local profiles are included. See [security guidance](../SECURITY.md), [third-party notices](../THIRD_PARTY_NOTICES.md) and the [Apache License 2.0](../LICENSE).
