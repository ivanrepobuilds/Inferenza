# Vulkan on a shared-memory GPU

The beta's `src/vulkan.rs` builds a local explicit layer, `VK_LAYER_INFERENZA_vega_queue_compat`. The legacy Vega driver can return an invalid queue through `vkGetDeviceQueue2`. Simple queue requests with no flags or extension chain use `vkGetDeviceQueue`. Requests with flags or pNext stay on the original function. Dispatch remains per device.

The DLL is compiled into the application by `build.rs`, then written with its manifest to `%TEMP%\Inferenza\vulkan-layer`. A Vulkan child inherits the additional layer paths and activation variables. If `vulkan\ggml-vulkan.dll` exists beside llama-server, the child also receives its path through `GGML_BACKEND_PATH`. The app does not register a layer, install a driver or change global GPU settings.

## Troubleshooting

- If bare `--list-devices` lists nothing, check the selected engine installation and its backend DLL. In this installation, loading the Vulkan DLL made Vulkan0 visible.
- Confirm that the reported offload count matches the requested value. GPU utilization alone is insufficient. A runtime mismatch aborts startup. The transient desktop chat still warns and can retry on CPU before returning any text.
- If the driver works without the layer, start the app in a shell with `INFERENCE_NO_VULKAN_LAYER=1`. Remove that variable from the shell to restore the normal behavior. An explicit Vulkan request may fail on legacy drivers without the compatibility layer.
- Try `--device cpu` or fewer layers when free RAM is low. An iGPU shares physical memory. Offload can move allocations between counters without freeing that amount of system RAM.
- The diagnostic values below a one-second sampling interval can be missing. Missing counters do not count as proof of hardware activity. Check [the measured comparison](../results/CPU_VS_IGPU.md) before choosing settings.
