# Third-party notices

## Inferenza 0.2.0-beta.1 for Windows x64

Inferenza's original code is licensed under the [Apache License, Version 2.0](LICENSE). The components listed here retain their own terms. Keep this notice, the [Windows dependency inventory](docs/dependencies/inventory.md) and the [third-party license texts](docs/dependencies/licenses.txt) together in the portable archive.

### Embedded typefaces

The GUI embeds two Figtree files directly and enables four fallback fonts through `eframe`'s `default_fonts` feature and `epaint_default_fonts` 0.32.3. The license file includes all five families' notices, including the copyright lines from Noto and Ubuntu font metadata.

| Files | Rights holders and terms |
| --- | --- |
| `Regular.ttf`, `Semibold.ttf` | Copyright 2022 [The Figtree Project Authors](https://github.com/erikdkennedy/figtree). SIL OFL 1.1. Source copy in `assets/figtree/OFL.txt`. |
| `Hack-Regular.ttf` | Copyright 2018 Source Foundry Authors, MIT. Includes public domain DejaVu contributions and Bitstream Vera Sans Mono, copyright 2003 Bitstream Inc., under the Bitstream Vera license. |
| `NotoEmoji-Regular.ttf` | Copyright 2013 Google Inc. All Rights Reserved. SIL OFL 1.1. |
| `Ubuntu-Light.ttf` | Copyright 2011 Canonical Ltd. Ubuntu Font Licence 1.0. |
| `emoji-icon-font.ttf` | Copyright 2014 John Slegers, MIT. |

Distribute the fonts under their original terms. Both the [SIL Open Font License](https://openfontlicense.org/open-font-license-official-text/) and [Ubuntu Font Licence](https://canonical.com/legal/font-licence) allow embedding with the required notices. Do not sell OFL font files by themselves. Check naming restrictions before distributing modified typefaces.

### Rust dependencies

Direct dependencies are `eframe` 0.32.3, `serde_json` 1.0.157 and `sha2` 0.10.9. All three offer MIT or Apache-2.0. The inventory covers 122 unique third-party package/version pairs from Cargo's Windows GNU tree, including build scripts and procedural macros. Some packages only run during compilation. The Windows archive excludes the separate Colab tool and dependencies for other targets.

The included texts use the Apache-2.0 option wherever available and the MIT option for `Unlicense OR MIT`. Older `MIT/Apache-2.0` declarations indicate a choice. Combined obligations remain in force, including the following.

- `dpi` includes the libm MIT notice in addition to Apache-2.0.
- `unicode-ident` also carries the Unicode license. Its copyright dates differ from those of ICU4X.
- `epaint_default_fonts` carries separate terms for its fonts.
- The EGL registry used to generate Windows bindings includes a Khronos permission notice in `khronos_api/api_egl/api/egl.xml`.
- `cfg_aliases` and `tracing-core` include downstream notices. The MIT, ISC, Boost and Unicode texts in the archive cover the remaining packages as identified in the inventory.

### Rust and GNU runtime components

The portable ZIP includes the Rust library copyright file and licenses from the build toolchain, together with the GNU distribution notes, GPLv3 and GCC Runtime Library Exception. See the [packaging checklist](docs/dependencies/project-license.md) for the corresponding filenames and inventory checks.

### External prerequisites

Users supply their own [Ollama](https://ollama.com/), [llama.cpp](https://github.com/ggml-org/llama.cpp), optional [Hermes Agent](https://github.com/NousResearch/hermes-agent), models, drivers and Vulkan runtime. Each has its own terms. Inferenza's Vulkan compatibility layer is built from `src/vulkan.rs`.
