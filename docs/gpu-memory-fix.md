# ProCraft GPU memory fix

Base: `artcraft-android/procraft`, commit `7f73ab17fabe2b4a536a564c1dbdc702833ee407`.

## Changes

- Size the wet-pass and smudge uniform buffers for the largest submitted piece of work, including carried-over stamps, rather than the whole redraw. Keep the existing 256-byte alignment and multi-slot smudge stride.
- Release completed groups of 64 stamps from the final input frame. Keep only its incomplete group, preserving consecutive frame runs, preview timing keys, and stamp order.
- Store a dual brush's second stroke in a growing 256-pixel-aligned rectangle. Draw through the original full-canvas viewport, temporarily backing up the first stroke's affected region, to preserve interpolation and pixel values. Composite and synthesis shaders read the rectangle using its origin and return zero outside it.
- When the rectangle plus backup would cost at least a full canvas, use the original full-size second target and release the backup. This avoids increasing retained storage for strokes covering most of the canvas.
- Include the backup texture in memory accounting. Stamp and stamp-rule shaders are unchanged.

## Validation

On a Linux Vulkan software GPU (Mesa llvmpipe), not on the user's phone:

- Full GPU suite: **225 passed, 0 failed, 6 intentionally ignored manual tests**.
- Eight new regression tests cover buffer bounds, pass grouping, work/upload boundaries, compact storage, fallback, pixel equality, commit, undo and redo.
- Against the unmodified base renderer: **62 snapshots have exactly equal bytes**. These cover 12 dual-brush combinations, fractional and off-canvas stamps, live display, commit, and two 6,000-stamp wet strokes.
- The original code fails both initial regressions: 6,000 wet stamps use 33,554,432 uniform-buffer bytes and a single input frame retains all 6,000 stamps. Patched buffers use **2,097,152 bytes (2 MiB)**; fewer than 64 stamps remain pending.
- Imported all 20 brushes from the supplied `gemmsenn most used.brushset`. The five dual brushes below all rendered nonempty strokes on **10,000 × 10,000** canvases without GPU validation errors or refused strokes.

### Imported-brush measurements

Retained GPU allocations after commit; the original second texture alone occupied **800,000,000 bytes (762.94 MiB)**, from its full-canvas RGBA16F dimensions.

| Brush | Patched second texture + backup | Patched wet/smudge uniform buffers |
| --- | ---: | ---: |
| Kombu | 8.59 MiB | 2.00 MiB |
| Watercolor edge | 8.29 MiB | 0.03 MiB |
| Firetail | 8.47 MiB | 0.03 MiB |
| Lineart | 8.56 MiB | 2.00 MiB |
| Fahan | 8.97 MiB | 2.00 MiB |

The measurement is a 121-sample stylus stroke over 960 ms, spanning 1,200 horizontal canvas pixels with a 240-pixel vertical wave, brush-size slider 0.15, opacity 1, and varying pressure. It renders halfway through and again after the final redraw. It uses the supplied brushes' imported settings.

These are retained allocations after the GPU has finished, not total-process peak RAM. Storage grows with the painted bounds. The canvas itself still retains about 1.5 GiB before painting in this test; Watercolor edge reached about 1.9 GiB of GPU allocations after commit. This fix does not remove every full-canvas allocation or guarantee that every 10k workload fits on a phone.

## Reproduce

Apply the patch to a checkout of the base commit:

```sh
git checkout 7f73ab17fabe2b4a536a564c1dbdc702833ee407
git apply --check /path/to/ProCraft_GPU_Memory_Fix.patch
git apply /path/to/ProCraft_GPU_Memory_Fix.patch
cargo test -p procraft-gpu -- --test-threads=1
cargo clippy -p procraft-gpu --all-targets --no-deps -- -D warnings
BRUSH_SET='/path/to/gemmsenn most used.brushset' BRUSH_MATCH=Kombu   cargo test -p procraft-core imported_brush_memory_at_10k -- --ignored --nocapture
```

Use `BRUSH_MATCH=list` to list imported brushes, or another exact brush name to measure it. The test requires a functioning headless GPU and fails if no GPU is available.

For the baseline pixel comparison, copy `crates/gpu/tests/memory_fix_reference.rs` into an otherwise unmodified checkout of the base commit. Run its ignored test in both checkouts with distinct absolute `PIXEL_DUMP` directories, then compare every corresponding `.rgba` file byte for byte.

Build the Android arm64 debug APK with the project's Android SDK/NDK and Rust tooling installed:

```sh
cd android
./gradlew --no-daemon --max-workers=1 :app:assembleDebug -Pprocraft.abis=arm64-v8a
```

The debug application ID ends in `.debug`, so it installs alongside the original release and has separate app data. The Rust library uses the release optimization profile even in this debug APK. No device installation or Android launch test was performed here.

## Built APK

`ProCraft-Memory-Fix-arm64.apk` was built successfully with `assembleDebug`, using arm64-v8a only. APK v2 signature verification and `zipalign -c -P 16 -v 4` both passed. Package: `io.github.artcraftandroid.procraft.debug`; minimum Android API 28; target API 36. It is signed with the build environment's debug certificate, not the upstream release certificate.

SHA-256: `a339699ca701974185cd7be0d73264570255b4b25a8e3fdeb78b8370fb16933f`.

Formatting and scoped GPU Clippy checks passed. Workspace-wide Clippy on Rust 1.95 reports pre-existing `nonminimal_bool` warnings in `crates/engine/src/view.rs:167`; that unrelated code was not changed.
