<p align="center">
  <img src="assets/logo/gbaemu-text.svg" alt="gbaemu" width="420">
</p>

A Game Boy Advance emulator in Rust, part of [emuforge](https://emuforge.org), ported from
[mGBA](https://github.com/mgba-emu/mgba). **It needs no file but the game:** mGBA's
high-level BIOS replacement is built in.

See `docs/status.md` for what works and `docs/performance.md` for core optimization notes.

- **Documentation:** <https://emuforge.org/emulators/gbaemu/docs/>
- **What games do on it:** <https://emuforge.org/emulators/gbaemu/compatibility/>
- **All-in-one app:** [emuforge](https://emuforge.org/frontend/) runs gbaemu and every other emuforge core on Linux, macOS, Windows, Android, and iOS.
- **Self-hosted library:** [emuserver](https://emuforge.org/server/) serves your games in any browser, streams from your server, and syncs saves with the emuforge app.
- **In the browser:** [wasmemu](https://emuforge.org/web/) embeds the gbaemu WebAssembly core on websites and web apps via hosted `stable` and `nightly` channels.
- **To help,** with an agent or without, start from the
  [harness](https://github.com/emuforge/harness).

```
cargo build --release -p gbaemu
target/release/gbaemu GAME.zip
```

gbaemu builds on the work of others, which `ATTRIBUTION.md` credits: above all mGBA, by
Jeffrey Pfau and its contributors. Please report gbaemu's problems here, and not to them.
You need your own games. None are here, and please do not ask for any.

MPL-2.0 (`COPYING`).
