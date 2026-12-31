# Use Hermes Agent with Inferenza

## Reproduce the isolated test

The installed Hermes Agent 0.16.0 sets `MINIMUM_CONTEXT_LENGTH = 64_000` in `agent/model_metadata.py`. The harness requires an actual server context of 64,000. It verifies the returned context before starting the agent. If the model or available RAM cannot support it, use a short-context standalone client instead of claiming 64K.

Run the built CLI after closing the production session. The standalone tests use the configured test port. Choose the exact catalog name if there is more than one model.

```powershell
.\inferenza.exe hermes-check --device Vulkan0 --layers 12
.\inferenza.exe hermes-suite --device Vulkan0 --layers 33 --threads 8 --batch 128 --ubatch 32 --k q8_0 --v q8_0 --flash on
```

The suite runs the installed `%LOCALAPPDATA%\hermes\hermes-agent\venv\Scripts\hermes.exe`. A fresh random temporary folder is used for `HERMES_HOME`, HOME, USERPROFILE, working directory and temporary files. No API key appears on the command line. The key is resolved through a child environment variable. The Rust harness strips inherited provider keys, sets a local-only provider, routes ordinary non-loopback HTTP proxy traffic to a closed local port, disables plugin and MCP discovery, disables automatic rule loading, avoids bundled skills, checks the empty `context_engine` declaration and asks for that toolset alone. This is configuration-level isolation, not a network sandbox. No model output is passed to the OS for execution. The home is removed on normal completion, cancellation or error. Do not reuse a profile from a previous interrupted test.

The single arithmetic check preserves the provider defaults. The multi-turn suite requests temperature 0, seed 42 and `chat_template_kwargs.enable_thinking: false` via the matching `custom_providers` entry in the temporary configuration. Its output distinguishes CLI exit, expected content and verified hardware. Any failed stage causes a failing exit after collecting the remaining evidence. A blank answer does not count as correct. The installed model can fail the combined memory and arithmetic task even with a healthy connection.

## Connect a separate local client

1. Start `.\inferenza.exe serve --profile hermes`. Check the actual server context, RAM and device. An unconfirmed automatic session starts on CPU. Use an explicit device and layer count to override the automatic choice.
2. In a separate PowerShell session, point `HERMES_HOME` at a fresh empty directory outside your personal profile. Use that directory as your working directory. Set `HERMES_SAFE_MODE=1` and `HERMES_IGNORE_RULES=1` in that shell only. Do not use the CLI `--safe-mode` switch in this version because it also ignores the isolated provider configuration.
3. Put the following in the new directory's `config.yaml`, adjusting the port or alias to match. Do not modify `~/.hermes`.

```yaml
model:
  provider: custom
  base_url: http://127.0.0.1:8080/v1
  default: inferenza-local
  api_key: "${INFERENCE_TRIAL_TOKEN}"
  context_length: 64000
  max_tokens: 256
toolsets: [context_engine]
memory:
  memory_enabled: false
  user_profile_enabled: false
mcp_servers: {}
agent:
  max_turns: 1
```

4. Use **Copy key** or request a clipboard copy with `inferenza.exe copy-key`. Enter it in the local shell without adding it to command history. PowerShell 7 example for the already isolated directory.

```powershell
$env:INFERENCE_TRIAL_TOKEN = Read-Host 'Local runtime key' -MaskInput
try {
    hermes chat --quiet --ignore-rules --provider custom --model inferenza-local --toolsets context_engine --max-turns 1 --query "What is 17 + 26? Reply with digits only."
} finally {
    Remove-Item Env:INFERENCE_TRIAL_TOKEN -ErrorAction SilentlyContinue
}
```

Close the isolated client shell when done. Stop Inferenza and clear sensitive clipboard history. The automatic harness is the reproducible test and uses stronger environment isolation than the interactive example.

Review [the measured integration report](../results/HERMES_INTEGRATION.md) and [the Hermes configuration reference](https://hermes-agent.nousresearch.com/docs/user-guide/configuration/). Check the installed version again after updates. Other releases may resolve custom credentials or toolsets differently.
