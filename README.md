<p align="center">
  <img src="assets/logo/gbemu-text.svg" alt="gbemu" width="420">
</p>

A Game Boy and Game Boy Color emulator core in Rust, part of [emuforge](https://emuforge.org),
ported from [SameBoy](https://github.com/LIJI32/SameBoy). **It needs no file but the game:** the
program that the console runs before the game is gbemu's own.

It is new: `docs/status.md` says what works, and `ROADMAP.md` what comes next.

- **Documentation:** <https://emuforge.org/emulators/gbemu/docs/>
- **What games do on it:** <https://emuforge.org/emulators/gbemu/compatibility/>
- **All-in-one app:** [emuforge](https://emuforge.org/frontend/) runs gbemu and every other emuforge core on Linux, macOS, Windows, Android, and iOS.
- **Self-hosted library:** [emuserver](https://emuforge.org/server/) serves your games in any browser, streams from your server, and syncs saves with the emuforge app.
- **In the browser:** [wasmemu](https://emuforge.org/web/) embeds the gbemu WebAssembly core on websites and web apps via hosted `stable` and `nightly` channels.
- **To help,** with an agent or without, start from the
  [harness](https://github.com/emuforge/harness).

```
cargo build --release -p gbemu
target/release/gbemu GAME.zip
```

gbemu builds on the work of others, which `ATTRIBUTION.md` credits: above all SameBoy, by Lior
Halphon and its contributors. Please report gbemu's problems here, and not to them. You need your
own games. None are here, and please do not ask for any.

MPL-2.0 AND MIT: the whole is MPL-2.0 (`COPYING`), and the files ported from SameBoy keep its MIT
notice (`ATTRIBUTION.md`).
