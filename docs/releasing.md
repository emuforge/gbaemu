# Releasing

What the repository's workflows build, and where it ends up.

## Pre-releases and stable releases

A push to `main` runs checks and release builds (`ci.yml`), which delegate to `emuforge/forge`'s
shared `emulator.yml` and `emulator-release.yml` workflows. When every job passes, it publishes a
GitHub pre-release named by the commit's short hash (prefix `gbaemu-<commit>`). Pushing a version
tag (such as `0.1.0` or `v0.1.0`) publishes a stable release with clean filenames (prefix
`gbaemu`).

Release notes come from the annotated tag message (populated from [Releases](releases.md) by
`./harness release`), or the commit message for a pre-release, followed by the CI report.
Published files (with `<prefix>` = `gbaemu-<commit>` on `main` or `gbaemu` on a stable tag):

| File | What |
|---|---|
| `<prefix>-x86_64-linux-glibc.AppImage`, `.tar.gz` | standalone Linux x86-64 app (glibc 2.28+) |
| `<prefix>-x86_64-linux-lab.tar.gz` | compatibility lab for Linux x86-64 (glibc 2.28+) |
| `<prefix>-x86_64-linux-libretro.zip` | libretro and `forge-c` core (`gbaemu_libretro.so` + `.info`) for Linux x86-64 glibc |
| `<prefix>-aarch64-linux-glibc.AppImage`, `.tar.gz` | standalone Linux arm64 app (glibc 2.28+) |
| `<prefix>-aarch64-linux-lab.tar.gz` | compatibility lab for Linux arm64 (glibc 2.28+) |
| `<prefix>-aarch64-linux-libretro.zip` | libretro and `forge-c` core for Linux arm64 glibc |
| `<prefix>-x86_64-linux-musl.AppImage`, `.tar.gz` | standalone Linux x86-64 app (musl / Alpine) |
| `<prefix>-x86_64-linux-musl-lab.tar.gz` | compatibility lab for Linux x86-64 (musl) |
| `<prefix>-x86_64-linux-musl-libretro.zip` | libretro and `forge-c` core for Linux x86-64 musl |
| `<prefix>-aarch64-linux-musl.AppImage`, `.tar.gz` | standalone Linux arm64 app (musl / Alpine) |
| `<prefix>-aarch64-linux-musl-lab.tar.gz` | compatibility lab for Linux arm64 (musl) |
| `<prefix>-aarch64-linux-musl-libretro.zip` | libretro and `forge-c` core for Linux arm64 musl |
| `<prefix>-universal-macos.zip` | universal macOS app (`gbaemu.app`, Apple silicon and Intel, macOS 12+) |
| `<prefix>-universal-macos-libretro.zip` | universal macOS libretro and `forge-c` core (`gbaemu_libretro.dylib` + `.info`) |
| `<prefix>-arm64-ios.ipa` | unsigned/ad-hoc iOS arm64 app for sideloading |
| `<prefix>-arm64-ios-core.zip` | iOS arm64 core framework (`gbaemu_core.framework`) |
| `<prefix>-x86_64-windows.zip` | portable Windows x86-64 app (`gbaemu.exe` with static MSVC CRT) |
| `<prefix>-x86_64-windows-libretro.zip` | Windows x86-64 libretro and `forge-c` core (`gbaemu_libretro.dll` + `.info`) |
| `<prefix>-arm64-android.apk` | Android arm64 app |
| `<prefix>-arm64-android-libretro.zip` | Android arm64 libretro and `forge-c` core (`gbaemu_libretro_android.so` + `.info`) |
| `<prefix>-wasm32.zip` | WebAssembly core (`gbaemu.wasm`, `gbaemu.json`, `emuforge-wasm.mjs`, `emuforge-wasm.d.ts`) |
| `SHA256SUMS` | SHA-256 checksums of the published files above |
| `ci-report.json` | per-job CI results and timings (added after publish; not in `SHA256SUMS`) |

Every published artifact carries a GitHub build provenance attestation:

```sh
gh attestation verify <file> --repo emuforge/gbaemu --signer-repo emuforge/forge
```

`gbaemu --version` prints the commit or release version a binary was built from.

## Local release builds

All release scripts live in a sibling `../forge/release/` checkout:

```sh
# Linux glibc (x86-64 or arm64 host; requires Docker or CONTAINER_ENGINE=podman)
../forge/release/build-linux.sh .
../forge/release/check-linux.sh gbaemu target/release-linux/dist "$(git rev-parse --short=7 HEAD)-local"

# Linux musl / Alpine
LIBC=musl ../forge/release/build-linux.sh .
LIBC=musl ../forge/release/check-linux.sh gbaemu target/release-linux-musl/dist "$(git rev-parse --short=7 HEAD)-local"

# macOS universal (on a Mac with Xcode Command Line Tools and both Rust Apple targets)
ARCHS="arm64 x86_64" ../forge/release/build-macos.sh .

# iOS (on a Mac with aarch64-apple-ios installed)
../forge/release/build-ios.sh .

# Windows (on Windows with MSVC toolchain)
../forge/release/build-windows.sh .

# Android (with Android SDK/NDK and cargo-ndk)
../forge/release/build-android.sh .

# WebAssembly (with wasm32-unknown-unknown target and optional wasm-opt)
../forge/release/build-wasm.sh .
```

macOS packages are signed ad hoc and not notarized; allow once in System Settings > Privacy &
Security. iOS `.ipa` bundles are unsigned/ad-hoc for sideloading.

## Workflows

| Workflow | Runs on | Does |
|---|---|---|
| `ci.yml` | pull requests, pushes to `main`, version tags | calls `emuforge/forge`'s `emulator.yml` (format, clippy, tests, bins, docs check, cargo-deny) and `emulator-release.yml` (Linux x86-64/arm64 glibc + musl, universal macOS, iOS arm64, Windows x86-64, Android arm64, WebAssembly, and GitHub release publishing) |
| `report.yml` | completion of `ci.yml` | calls `emuforge/forge`'s `build-report.yml`: attaches `ci-report.json`, posts a Discord build report, and dispatches refreshes of `hub`, `wasmemu`, and `emuforge.org` |
