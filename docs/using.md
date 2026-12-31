# Using gbaemu

How to start games, configure controls and settings, manage saves and savestates, and run gbaemu
on desktop, mobile, libretro, `forge-c`, and WebAssembly.

## Starting a game

gbaemu opens Game Boy Advance ROM images in `.gba` format (directly or inside a `.zip` archive).
No external BIOS file is required: games boot directly using the built-in HLE BIOS.

- **Graphical picker:** launch `gbaemu` with no arguments (from a desktop menu, Finder/Dock on
  macOS, or the app icon on Android/iOS) to open the system file picker.
- **Command line:**

```sh
gbaemu path/to/game.gba [options]
```

Common command-line options (shared across `forge-app` emulators):

| Option | Effect |
|---|---|
| `--data-dir DIR` | Override the data folder (saves, savestates, screenshots, settings, controls) |
| `--fullscreen` | Start in fullscreen and save the setting |
| `--volume N` | Set output volume (`0` to `100`) |
| `--state N\|FILE` | Boot directly from savestate slot `0`..`9` or a `.state` file |
| `--log LEVEL` | Log verbosity (`off`, `error`, `warn`, `info`, `debug`, `trace`) |
| `--frames N` | Exit after `N` frames (useful for automated runs) |
| `--screenshot-at N` | Capture a screenshot at frame `N` |
| `--screenshot-dir DIR` | Override screenshot output directory |
| `--install-desktop` | Install the Linux desktop entry and icon |
| `--install-libretro DIR` | Copy `libgbaemu_libretro` and `.info` into a libretro cores directory |
| `--version`, `--help` | Print build version/commit or command-line help |

## Controls

### Emulator hotkeys

| Key / Input | Action |
|---|---|
| `F1`, `Escape`, or gamepad Guide button | Open or close the menu (pauses the game) |
| `F2` / `F4` | Save / load state in the current slot |
| `F6` / `F7` | Previous / next savestate slot (`0` to `9`) |
| `Tab` (held) | Fast forward |
| `Backspace` (or bound rewind hotkey) | Rewind (when enabled in `forge-app`) |
| `F11`, `Alt+Enter`, or double-click | Toggle fullscreen |
| `F12` | Save a screenshot |

### Default GBA button mapping

Every button can be rebound from the menu's **Controls** page and is saved in `controls.txt`
(delete `controls.txt` to restore defaults).

| Gamepad (by position) | Keyboard | GBA button |
|---|---|---|
| D-pad or left stick | Arrow keys or `W A S D` | D-pad |
| East / South | `X` / `Z` | A / B |
| Left / Right shoulder (`L1` / `R1`) | `1` / `2` | L / R |
| Start / Select | `Enter` / `Backspace` | Start / Select |

For cartridges with a rumble motor on GPIO (or when **Game Boy Player Rumble** is forced on),
rumble intensity is integrated each frame and forwarded to the host gamepad.

## Settings

Press `F1`, `Escape`, or the gamepad Guide button in standalone mode to open the shared
`forge-app` mini-frontend pause menu. It supports gamepad, keyboard, mouse, and touch navigation
across 16 languages (matching the OS locale automatically), with DPI-aware landscape and portrait
layouts, ten savestate slot cards with thumbnails, and categorized display, audio, core, controls,
and touch settings.

The menu exposes shared `forge-app` settings (Fullscreen, Aspect, Integer scaling, VSync, Show
FPS, Volume, Rumble) plus the GBA settings below (defined in `apps/gbaemu/src/lib.rs` and saved
in `settings.txt`). Every GBA setting applies **immediately** without requiring a reset:

| Setting | Values (default first) | Cargo feature / Notes |
|---|---|---|
| LCD Color Correction | `Off`, GBA LCD color profiles (`forge-extra-lcd`) | `lcd` extra |
| Frame Blending | `Off`, frame blend presets (`forge-extra-lcd`) | `lcd` extra |
| Audio Low-Pass Filter | `Off` / `On` (first-order stereo IIR smoothing) | `audio_filter` extra |
| CPU Speed | `100%` (stock 16.78 MHz) up to `400%` (`forge-extra-speed`) | `speed` extra; scales ARM7TDMI execution while keeping master timing, PPU, timers, DMA, and audio locked at 16.78 MHz |
| Turbo A/B Rate | `Off`, deterministic rapid-fire rates (`forge-extra-autofire`) | `autofire` extra |
| Solar Sensor | `0` (dark) to `10` (full sunlight), step `1` | Core GPIO light sensor (e.g. *Boktai*) |
| Game Boy Player Rumble | `Auto`, `On`, `Off` | Core GPIO rumble hardware override |
| Real-Time Clock | `Auto`, `Force On`, `Off` | Core S-3511A RTC presence override |
| Remove Sprite Limit | `Off` / `On` (lifts per-scanline hardware OBJ cycle limit) | `debug_layers` extra |
| Video Layers (Debug) | `All Layers`, `No Sprites`, `Sprites Only`, `No BG0`, `No BG1`, `No BG2`, `No BG3` | `debug_layers` extra |
| Audio Channels (Debug) | `All Channels`, `Direct Sound Only`, `PSG Only`, `Mute Ch 1`..`4`, `Mute FIFO A`, `Mute FIFO B` | `debug_layers` extra |

## Saves, savestates, and data directory

Default data directory: `~/.local/share/gbaemu` on Linux,
`~/Library/Application Support/gbaemu` on macOS, `%APPDATA%\gbaemu` on Windows, and app-private
storage on Android/iOS. Use `--data-dir` to override.

- **Cartridge saves:** SRAM/FRAM (16/32 KiB), Flash (64/128 KiB), and EEPROM (512 B / 8 KiB) are
  auto-detected from Nintendo SDK strings or first access and persisted automatically whenever
  modified.
- **Savestates:** Ten slots per game (`slot0`..`slot9`) with thumbnails. States serialize the full
  console deterministically via `forge-state`, including save RAM, and validate everything atomically
  before committing ([Savestates](savestates.md)).

## Platform notes and the emuforge ecosystem

- **Linux (x86-64 and arm64, glibc 2.28+ and musl):** AppImage and `.tar.gz` bundles; Wayland and
  X11 supported.
- **macOS (universal arm64 + x86-64, macOS 12+):** Unzip `gbaemu.app`. Signed ad hoc and not
  notarized; allow once in System Settings > Privacy & Security.
- **iOS (arm64):** Sideload the unsigned/ad-hoc `.ipa` or embed `gbaemu_core.framework`.
- **Windows (x86-64):** Portable `.zip` with static MSVC CRT (no redistributables required).
- **Android (arm64):** Install the signed `.apk`; ROMs are opened through the system document
  picker.
- **WebAssembly (`gbaemu-wasm`) and [wasmemu](https://emuforge.org/web/):** Zero-import
  `gbaemu.wasm` module paired with `forge`'s shared `emuforge-worker.mjs` runtime and
  `wasmemu-ui.wasm` in-game overlay, with native `.zip`/`.gba` loading. Published automatically to
  the `stable` and `nightly` channels at `wasmemu.emuforge.org` for embedding with
  `<emuforge-player>` or bundling with `wasmemu-pack`.
- **[emuforge frontend](https://emuforge.org/frontend/):** Multi-system desktop and mobile app
  that downloads gbaemu's SHA-256-verified `forge-c` core on demand and shares battery saves and
  savestates with standalone builds.
- **[emuserver](https://emuforge.org/server/):** Self-hosted library server that plays your games
  in any browser via WebAssembly or streams them from the server, pairs with the emuforge app for
  native playback, and syncs saves and savestates across devices.
- **Libretro and `forge-c` (`gbaemu-libretro`):** Install into RetroArch or another libretro
  front end with `gbaemu --install-libretro ~/.config/retroarch/cores`. All core and extra
  settings are exposed as libretro core options. The same dynamic library (`gbaemu_libretro`)
  exports the `emuforge_*` C API along with embedded AGB-001 controller SVG/layout assets and ROM
  header identification (title, serial, region, revision).
