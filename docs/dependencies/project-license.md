# Inferenza license and Windows packaging checklist

The original Inferenza source code, including the Colab tool, is available under the [Apache License, Version 2.0](../../LICENSE). Use the SPDX identifier `Apache-2.0` in the Cargo manifests. The [third-party notices](../../THIRD_PARTY_NOTICES.md) identify the separate terms for dependencies and embedded fonts.

## Verify the dependency inventory

Recheck the [Windows inventory](inventory.md) whenever the root lockfile, features or target change. From the repository root, use the same GNU host and feature flags as the release build. With the dependencies cached locally, run the following in PowerShell.

```powershell
$env:RUSTUP_TOOLCHAIN = "stable-x86_64-pc-windows-gnu"
cargo tree --locked --offline --target x86_64-pc-windows-gnu --prefix none --no-dedupe --format "{p} {l}" |
    Where-Object { $_ -notlike 'ottimizzatore *' } |
    ForEach-Object { $_ -replace ' \(proc-macro\)', '' } |
    Sort-Object -Unique
```

Compare names, versions and license expressions. To find the files for a dependency, run `cargo metadata --locked --offline --format-version 1 --filter-platform x86_64-pc-windows-gnu` and inspect its `manifest_path`. Check bundled assets, generated data, licenses and notices, then update [the texts](licenses.txt) as needed. Raw Cargo metadata can include personal paths and packages outside the selected feature tree. Keep it out of release artifacts.

## Check the portable ZIP

- Include `LICENSE`, `THIRD_PARTY_NOTICES.md` and this `docs/dependencies/` directory.
- Locate the exact build toolchain with `rustc --print sysroot`. Copy `share/doc/rust/COPYRIGHT-library.html` and the complete sibling `licenses/` directory together.
- Include the GNU distribution files from `share/doc/` alongside the Rust notices. These files are `README.txt`, `COPYING3` and `COPYING.RUNTIME`.
- Exclude compiler binaries, import libraries, the build-only `dlltool.exe` adapter, external engines, models and drivers.
