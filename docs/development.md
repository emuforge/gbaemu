# Development

Building, testing, running headless developer tools, and producing local release packages for
gbaemu.

## Prerequisites and checks

Install the Rust toolchain pinned by `rust-toolchain.toml` (MSRV 1.90, Rust 2024 edition), plus:

```sh
cargo install --locked cargo-deny
cargo install --locked --git https://github.com/emuforge/forge forge-docs
```

On Linux, the standalone app requires ALSA and udev development headers (`libasound2-dev` and
`libudev-dev` on Debian/Ubuntu). On macOS, Xcode Command Line Tools (`xcode-select --install`)
are sufficient.

```sh
cargo build --release
cargo test --workspace
tools/check.sh          # full CI suite: format, clippy, tests, bins, licenses, markdown
tools/check.sh format clippy tests bins markdown
```

## Workspace layout and extras

`crates/gbaemu-core` depends only on `forge-arm7tdmi`, `forge-state`, and `libm` and never
depends on any front end or extra. Default-built extras in `apps/gbaemu` (`lcd`, `speed`,
`audio_filter`, `debug_layers`, `autofire`) are enabled by default in all releases; build the
bare app without extras via:

```sh
cargo build --release -p gbaemu --no-default-features --features activity
```

## Running the standalone app, libretro, and WebAssembly

```sh
target/release/gbaemu path/to/game.gba [--fullscreen] [--volume N] [--data-dir DIR]
    [--frames N] [--screenshot-at N] [--screenshot-dir DIR] [--state STATE] [--log LEVEL]
```

- **Libretro and `forge-c` core:**
  ```sh
  cargo build --release -p gbaemu-libretro
  forge-libretro-check target/release/libgbaemu_libretro.so path/to/game.gba
  ```
- **WebAssembly core:**
  ```sh
  rustup target add wasm32-unknown-unknown
  ../forge/release/build-wasm.sh .
  ```
- **Android APK:** requires Android SDK/NDK, `aarch64-linux-android`, and `cargo-ndk`:
  ```sh
  ../forge/tools/android-apk.sh gbaemu org.emuforge.gbaemu gbaemu target/android/gbaemu.apk
  ```

## Developer CLI (`gbaemu-dev`) and compatibility lab (`gbaemu-lab`)

`gbaemu-dev` runs the core headlessly with deterministic input and integrates directly with
`forge/tools/builds.py`:

| Command | Purpose |
|---|---|
| `gbaemu-dev run GAME [--frames N] [--random N] [--headless] [--press F:B]` | Runs frames and prints JSON (`frames`, `us` per frame, final `ram` hash) |
| `gbaemu-dev verify GAME --out FILE [--frames N] [--random N]` | Writes per-frame 64-bit hashes of memory, picture, sound, and savestate |
| `gbaemu-dev core GAME --out FILE [--frames N] [--random N] [--headless]` | Writes per-frame combined memory/state hashes (used to check headless equivalence) |
| `gbaemu-dev shot GAME --at 120,300 --out PREFIX` | Saves raw PPM screenshots (`PREFIX-120.ppm`, `PREFIX-300.ppm`) |
| `gbaemu-dev reload GAME [--frames N] [--random N]` | Saves states mid-run, reloads into both fresh and active consoles, and checks frame/audio/memory/state equivalence |

Comparing two builds frame by frame or timing them across a directory of games:

```sh
python3 ../forge/tools/builds.py compare OLD_BIN NEW_BIN GAME --random 1200
python3 ../forge/tools/builds.py times OLD_BIN NEW_BIN GAMES_DIR --frames 1200
```

`apps/gbaemu-lab` runs unattended compatibility sweeps using `forge-sweep` and packs results for
`gbaemu-compatibility`.

## External test suites

External hardware test suites are not vendored in this repository and are run locally from
outside checkouts:

| Suite | License | Coverage |
|---|---|---|
| [SingleStepTests ARM7TDMI](https://github.com/SingleStepTests/ARM7TDMI) | MIT | Per-instruction ARM and Thumb CPU tests against `forge-arm7tdmi` |
| [gba-tests](https://github.com/jsmolka/gba-tests) | MIT | ARM/Thumb, memory, BIOS, NES/timing, and save behavior tests |
| [mGBA Suite](https://github.com/mgba-emu/suite) | MPL-2.0 | Memory, I/O, DMA, timer, PPU, BIOS, and cinema hardware tests |

## Documentation and local release builds

Documentation lives in `docs/` as plain Markdown (no HTML, no em dashes, relative links within
`docs/`). Validate with `forge-docs check .`. Build Rustdoc locally with
`cargo doc --workspace --no-deps`.

For full container and native release commands matching CI, see
[Releasing](releasing.md#local-release-builds).
