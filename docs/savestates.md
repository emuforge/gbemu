# Savestates

gbemu supports full-machine savestates between frames, exposed through `GameBoy::save_state` and
`GameBoy::load_state` (`crates/gbemu-core/src/lib.rs`, implemented in
`crates/gbemu-core/src/state.rs`). The standalone app provides ten slots per game (`F2` save,
`F4` load, `F6`/`F7` select slot) with thumbnail pictures, `--state N|FILE` startup support, and
rewind backed by the same state bytes.

SameBoy's raw-struct `save_state.c` is not ported. Instead, every field is serialized explicitly
by type in little-endian order using forge's `forge-state` crate so savestates are portable across
architectures and checked exhaustively before replacing live state.

## File wrapper and integrity

Standalone slot files (`states/<game id>/slotN.state`) are wrapped by `forge_state::pack` and
unpacked by `forge_state::unpack`:

- **File magic:** 8-byte prefix `EMUFORG\x01`.
- **File header section:** `FILE` (version 1) containing the emulator name (`"gbemu"`), the game's
  SHA-1 ID string, and a 64-bit FNV-1a checksum of the raw core state payload.
- **Core payload:** uncompressed little-endian, unpadded `forge-state` stream produced by
  `GameBoy::save_state`, ending with its own `SUM ` (v1) FNV-1a integrity section so even raw
  libretro / `forge-c` states detect corruption.

## Ordered `forge-state` sections

Every section begins with a 4-byte ASCII tag, a 32-bit little-endian version, and a 64-bit byte
length. `Gb::state` and `state::seal` write and read 14 flat top-level sections in a strict order
(`SECTIONS` in `crates/gbemu-core/src/state.rs`):

| Order | Tag | Current version | Owning crate | Contents |
|---|---|---|---|---|
| 1 | `GAME` | 1 | `gbemu-core` | Cartridge CRC-32 and `Model` enum; mismatches fail immediately before mutating live state |
| 2 | `CORE` | 1 | `gbemu-core` | SameBoy `core_state` section: SM83 registers, `IME`, `halted`/`stopped`, CGB mode/speed/WRAM bank, boot ROM unmap flag, and CPU execution state |
| 3 | `DMA ` | 1 | `gbemu-core` | SameBoy `dma` section: OAM DMA and CGB HDMA source/destination addresses, counters, and state flags |
| 4 | `MBC ` | 1 | `gbemu-core` | SameBoy `mbc` section: active mapper registers (`Mbc1`, `Mbc2`, `Mbc3`, `Mbc5`, `Mbc7`, `Mmm01`, `Huc1`, `Huc3`, `Tpp1`), RAM enable, and Pocket Camera registers |
| 5 | `HRAM` | 1 | `gbemu-core` | SameBoy `hram` section: I/O register array (`$FF00`..`$FF7F`), 127-byte HRAM (`$FF80`..`$FFFE`), and `IE` (`$FFFF`) |
| 6 | `TIME` | 1 | `gbemu-core` | SameBoy `timing` section: `div_counter`, `div_cycles`, `display_cycles`, timer reload/overflow states, serial/IR/camera/speed-switch countdowns |
| 7 | `APU ` | 1 | `gbemu-core` | SameBoy `apu` section: `Apu` global enable, frame sequencer, square channels 1 and 2, wave channel, noise channel, and glitch latches |
| 8 | `RTC ` | 1 | `gbemu-core` | SameBoy `rtc` section: latched and live `RtcTime` registers and sub-second cycle accumulators |
| 9 | `VIDE` | 1 | `gbemu-core` | SameBoy `video` section: PPU state machine label (`display_state`), `current_line`, `lcd_x`, `bg_fifo`, `oam_fifo`, visible OAM list, OAM bytes, CGB VRAM bank, BG/OBJ raw palette RAM |
| 10 | `MEM ` | 1 | `gbemu-core` | Dynamic console memory blobs: work RAM (`ram`), video RAM (`vram`), and cartridge RAM (`mbc_ram`) |
| 11 | `MORE` | 1 | `gbemu-core` | Remaining dynamic `unsaved` fields needed for bit-exact continuation: `pending_cycles`, joypad stability/keys, vblank type, IR/rumble accumulators, DMA/HDMA conflict latches, RNG and camera noise seeds, `compatibility_palettes`, and `step_clock` |
| 12 | `SND ` | 1 | `gbemu-core` | Output sample rate plus running `ApuOutput` filter state (band-limited synthesis rings, DAC discharge/delay, high-pass filter state); skipped cleanly if the host sample rate changed |
| 13 | `PICT` | 1 | `gbemu-core` | Last completed 160x144 RGBA framebuffer (`u32` pixels in little-endian byte order) |
| 14 | `SUM ` | 1 | `gbemu-core` | 64-bit FNV-1a checksum covering sections 1 through 13 |

Not stored in a savestate (`UNSAVED` table in `crates/gbemu-core/src/state.rs`): ROM and boot ROM
bytes (`Kept::Game`), player-facing settings such as DMG shades, color correction mode, high-pass
mode, monochrome color override, and rumble mode (`Kept::Setting`), derived caches rebuilt on load
such as RGB palette LUTs, `WaitPass`, and `ActiveBatch` (`Kept::Rebuilt`), and per-call inputs or
buffers (`Kept::PerCall`). When loading a state, the player's current display/color settings remain
active (including the selected monochrome color palette on Color).

## Save and load protocol

### Saving

1. `GameBoy::save_state` flushes pending active-batch cycles if needed, serializes sections 1
   through 13 into a `StateIo::save()` stream, and appends section 14 (`SUM `) via `state::seal`.
2. In standalone mode, `forge-app` wraps the bytes with `forge_state::pack("gbemu", game_id, &raw)`
   and writes the slot thumbnail (`slotN.bmp`).

### Loading

1. In standalone mode, `forge_state::unpack` verifies the `EMUFORG\x01` magic, emulator name,
   game ID, and file FNV-1a checksum before calling the core.
2. `state::unseal` runs `forge_state::check(state)`, verifies that all 14 tags appear in exact
   order, and checks the `SUM ` FNV-1a hash over sections 1 through 13.
3. Before mutating live state, `load_state` snapshots the previous state and records `Sizes::of`
   (model, RAM, VRAM, and MBC RAM sizes).
4. `Gb::state` deserializes sections 1 through 13, checking game CRC-32, `Model`, bit-field widths
   (`state_bits!`), palette/picture lengths, and APU sample-cycle bounds (`sound_is_whole`).
5. `Gb::check_loaded` validates every index, bank, FIFO bound, OAM count, PPU state/line invariant,
   VRAM address, countdown bound, and sound filter ring index against the hardware limits.
6. If any check fails, the previous state is restored intact and an error is returned.
7. On success, `Gb::after_load` rebuilds RGB palette tables, resets `WaitPass` and `ActiveBatch`,
   reapplies the player's current monochrome color choice, refreshes battery RAM state, and
   `apps/gbemu` resets transient post-processing state (LCD frame blender, hum phase, artificial
   rumble).

## Versioning and layout-test rules

- **Section versions:** Each of the 14 tags in `SECTIONS` has its own version number. Adding a
  field bumps that section's version and reads older versions compatibly.
- **Exhaustive `UNSAVED` tracking:** A unit test verifies that every field in `Gb::UNSAVED_FIELDS`
  is explicitly classified in `UNSAVED` (`In`, `Game`, `Setting`, `Rebuilt`, or `PerCall`).
- **Layout-pinning tests:**
  - `the_layout_of_each_section_is_recorded` (`crates/gbemu-core/src/state.rs`) probes all 14
    sections with `StateIo::probe()` and asserts each section's exact shape hash, so unversioned
    changes fail CI immediately.
  - Corruption fuzz tests mutate bytes across every supported cartridge type and model, confirming
    that damaged states never panic and never corrupt the running console.
  - `gbemu-dev reload` and `gbemu-lab steady` verify bit-exact continuation after mid-run state
    loads.

## Limitations

- **Game and model must match:** A savestate records both the cartridge CRC-32 and the exact
  `Model` (DMG-B, MGB, CGB-E, AGB-A, GBP-A). Loading a state saved under a different model returns
  an error naming both models and leaves the running game untouched.
- **Cartridge RAM is part of `MEM `:** Loading a savestate replaces cartridge battery RAM and RTC
  state with what was stored in the savestate (`apps/gbemu` updates its battery mirror accordingly).
