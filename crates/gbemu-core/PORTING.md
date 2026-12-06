# Porting SameBoy to gbemu-core

gbemu-core is a port of [SameBoy](https://github.com/LIJI32/SameBoy) v1.0.5
(commit `ea667ad79aa28409f034b1fd6da7304e1844750d`, MIT/Expat, Lior Halphon). The
base is in `~/emuforge/reference/SameBoy-v1.0.5/Core/`. This file says how the
port is done, so that every module is ported the same way. Read it before you
start on a module, and keep it true when a convention changes.

The state (`Gb` in `src/gb.rs`), the types, the constants and a stub for every
ported function are in place, and the crate builds. Each stub's body is
`todo!("port <file>.c: <C name>")`, sometimes with a note on what changes.
Phase 2 replaces the bodies, one module per agent.

## What is ported, and what is not

| Module | From SameBoy | Stubs left | Already ported |
|---|---|---:|---|
| `gb.rs` | `gb.h`, `gb.c` | 35 | `Gb` and its sections, register accessors, `log`, `attributed_log`, `attributed_logv`, `is_cgb`, `is_cgb_in_cgb_mode`, `get_model`, `get_clock_rate`, `get_unmultiplied_clock_rate` |
| `cpu.rs` | `sm83_cpu.c`, `sm83_cpu.h` | 95 | the `LD_X_Y`, `LD_X_DHL` and `LD_DHL_Y` functions (`ld_b_c` and so on) |
| `memory.rs` | `memory.c`, `memory.h` | 39 | |
| `display.rs` | `display.c`, `display.h` | 48 | the palettes, `rgb_encode`, `display_sync` |
| `apu.rs` | `apu.c`, `apu.h` | 49 | `BAND_LIMITED_STEPS` (filled by the `band_limited_init` stub) |
| `timing.rs` | `timing.c`, `timing.h` | 15 | `gb_state_machine!`, `gb_sleep!`, `gb_batchpoint!` and a test of them |
| `mbc.rs` | `mbc.c`, `mbc.h` | 3 | `CART_DEFS` |
| `joypad.rs` | `joypad.c`, `joypad.h` | 16 | |
| `camera.rs` | `camera.c`, `camera.h` | 6 | |
| `rumble.rs` | `rumble.c`, `rumble.h` | 2 | |
| `random.rs` | `random.c`, `random.h` | 0 | all of it |
| `model.rs` | `model.h` | 0 | all of it |
| `defs.h` | | | its macros map to Rust as listed under "C to Rust" |

Left out entirely, with no fields and no stubs: the debugger, cheats and cheat
search, the disassembler, symbol hashes, rewind, the Super Game Boy, the printer,
the Workboy, GBS music files, `save_state.c` (savestates are forge's
`forge-state`, in `state.rs`), the borders of `Core/graphics`, audio recording (WAV, AIFF and
VGM), loading anything from a file (ROMs, boot ROMs, batteries, ISX), turbo mode,
host-clock timing, thread checks, and SameBoy's `BootROMs/` (never read or copy
anything from that folder).

### Calls into what is left out

Drop the call, and leave a `// Left out: <what>` comment where it was. Where
SameBoy tests a left-out part, take the branch it takes when that part is absent:

- `GB_is_sgb(gb)` and `GB_is_hle_sgb(gb)` are false; `gb->sgb` is NULL; the
  Super Game Boy models do not exist, so `gb->model & GB_MODEL_NO_SFC_BIT` and
  `GB_MODEL_PAL_BIT` are 0 and `(gb->model & ~...) == GB_MODEL_SGB2` is false.
- `gb->border_mode` is never `GB_BORDER_ALWAYS`; `gb->turbo` is false;
  `gb->accessory` is `GB_ACCESSORY_NONE`; `gb->backstep_instructions` is 0.
- `gb->rtc_mode` is always `GB_RTC_MODE_ACCURATE`.
- Callbacks are NULL except the ones that became fields (below).
- `GB_debugger_*`, `GB_rewind_*`, `GB_apply_cheat`, `GB_sgb_*`,
  `GB_apu_vgm_*`, `GB_ASSERT_NOT_RUNNING*`, `GB_set_running_thread` and
  `GB_clear_running_thread` are dropped.

Functions dropped from the ported files, so do not look for them:

- `gb.c`: `default_input_callback`, `default_async_input_callback`,
  `load_default_border`, `GB_alloc`, `GB_free`, `GB_dealloc`,
  `GB_allocation_size`, `GB_load_boot_rom`, `GB_borrow_sgb_border`, `GB_load_rom`,
  `generate_gbs_entry`, `GB_gbs_switch_track`, `GB_load_gbs_from_buffer`,
  `GB_load_gbs`, `GB_load_isx`, `GB_save_battery`, `GB_load_battery`, every
  `GB_set_*_callback`, `GB_disconnect_serial`, `GB_get_built_in_accessory`,
  `GB_is_inited`, `GB_is_sgb`, `GB_is_hle_sgb`, `GB_set_turbo_mode`,
  `GB_set_turbo_cap`, `GB_get_user_data`, `GB_set_user_data`,
  `GB_set_border_mode`, `GB_get_thread_id`, `GB_set_running_thread`,
  `GB_clear_running_thread`.
- `memory.c`: `GB_set_read_memory_callback`, `GB_set_write_memory_callback`,
  `bitwise_glitch_quaternary_read_sgb2` (`bitwise_glitch_mgb`,
  `bitwise_glitch_quaternary_read_mgb` and `oam_bug_tertiary_read_corruption_mgb`
  are commented out in SameBoy).
- `display.c`: `GB_set_vblank_callback`, `GB_set_rgb_encode_callback`,
  `GB_set_pixels_output`, `GB_set_enable_skipped_frame_vblank_callbacks`,
  `render_line_sgb`, `scale_channel_with_curve_sgb`.
- `apu.c`: `GB_apu_set_sample_callback`, `GB_start_audio_recording`,
  `GB_stop_audio_recording`, `GB_apu_vgm_advance`, `GB_apu_vgm_write` and the
  static `vgm_*` functions.
- `timing.c`: `get_nanoseconds`, `nsleep`, `printer_run`, `GB_set_rtc_mode`, and
  the timekeeping versions of `GB_timing_sync` and `GB_timing_sync_turbo` (the
  `GB_DISABLE_TIMEKEEPING` versions are ported).
- `joypad.c`: `GB_icd_set_joyp`, `GB_set_update_input_hint_callback`.
- `camera.c`: `GB_set_camera_get_pixel_callback`,
  `GB_set_camera_update_request_callback`.
- `random.c`: `init_seed`.

## Names and places

- A C function is a Rust function of the same name, without `GB_`, in lower
  case: `GB_STAT_update` is `stat_update`, `GB_apu_is_DAC_enabled` is
  `apu_is_dac_enabled`, `GB_reset_internal` is `reset_internal`. `_nrx2_glitch`
  keeps its name. Parameters keep their names (`type` and `use` are `r#type` and
  `r#use`).
- A function that takes `gb` is a method of `Gb` in the module of its C file;
  one that does not is a free function there. C's `static` is a private `fn`
  (Rust privacy is per module, like C's per file); anything else is
  `pub(crate) fn`. Every name is unique across the `impl Gb` blocks of all
  modules, as it is in C.
- Methods take `&mut self` where C takes `GB_gameboy_t *` and `&self` where it
  takes `const GB_gameboy_t *`. A getter whose port only reads may become
  `&self`.
- Fields keep SameBoy's names: `gb->io_registers[GB_IO_LCDC]` is
  `self.io_registers[IO_LCDC as usize]`.
- C constants drop `GB_`: `GB_IO_LCDC` is `IO_LCDC`, `GB_LCDC_ENABLE` is
  `LCDC_ENABLE`, `GB_CARRY_FLAG` is `CARRY_FLAG`, `GB_KEY_START` is `KEY_START`,
  `GB_SQUARE_1` is `SQUARE_1`, `GB_CAMERA_EXPOSURE_LOW` is `CAMERA_EXPOSURE_LOW`.
  Enums whose values are only compared are Rust enums (`Model::CgbC`,
  `VblankType::NormalFrame`, `MbcType::Mbc5`, `ColorCorrectionMode`,
  `HighpassMode`, `RumbleMode`); `GB_ENUM(uint8_t, ...)` fields stay `u8` with
  constants (`TIMA_RELOADING`, `FRAMESKIP_LCD_TURNED_ON`, `SKIP_DIV_EVENT_SKIP`,
  `FETCHER_PUSH`), and indexes stay `usize` (`Channel`, `Key`).
- Where things are: `gb.rs` has the registers, flags, LCDC bits, I/O registers,
  `LCDC_PERIOD`, `CPU_FREQUENCY`, `DIV_CYCLES`, log attributes, `RtcTime` and the
  `RTC_*` indexes; `model.rs` the models; `display.rs` `LINES`, `WIDTH`,
  `LINE_LENGTH`, `MODE2_LENGTH`, `VIRTUAL_LINES`, the FIFO and palette types;
  `apu.rs` the channel indexes and APU types; `timing.rs` the TIMA states and
  the state machine macros; `mbc.rs` the mapper types and `CART_DEFS`;
  `joypad.rs` the keys; `camera.rs` the camera registers. Modules use
  `crate::gb::*` and import the rest by name.
- A static table or a static constant of one C file goes in its module as a
  `const` or `static` in upper case (`TAC_TRIGGER_BITS`, `CGB_CONFLICT_MAP`,
  `OPCODES`); a `static const` inside a function stays inside it.
- Each module keeps its header comment: `// Ported from SameBoy
  (https://github.com/LIJI32/SameBoy) v1.0.5, Core/<file>.c. Copyright (c)
  2015-2026 Lior Halphon, MIT (Expat) license; see ATTRIBUTION.md.`
- SameBoy's comments are kept where they say why; comments say what is true
  now, not how the port came to be.

## State

`Gb` is declared through `gb_struct!` in `gb.rs`, which also makes:

- `Gb::zeroed()`: SameBoy's `memset(gb, 0, sizeof(*gb))`.
- `Gb::clear_section(Section::mbc)`: `memset(GB_GET_SECTION(gb, mbc), 0,
  GB_SECTION_SIZE(mbc))`.
- `SAVED_SECTIONS`: the sections before `unsaved`, which is a block of its own
  (`unsaved { .. }`) at the end. SameBoy's
  `memset(gb, 0, GB_SECTION_OFFSET(unsaved))` in `GB_reset_internal`, which keeps
  the `rtc` section, is `for s in SAVED_SECTIONS { if s != Section::rtc {
  self.clear_section(s) } }`.

- `Gb::section_state`: saves or loads a saved section's fields in their order,
  for `state.rs`. Each field's type implements forge's `Stateful` there.
- `Gb::UNSAVED_FIELDS`: the names of the `unsaved` fields, which `state.rs` lists
  with whether a savestate keeps each and why.

A field the port needs and `Gb` lacks is added in its section, in SameBoy's
order, with the value it has after `memset`. A field added to a saved section
changes that section's layout in a savestate: give it the next version in
`state.rs`. One added to `unsaved` is listed in `state.rs`'s `UNSAVED`. The struct already has every field
that the ported C files use; check `gb.h` before adding one.

- **Unions.** The registers are `registers: [u16; 6]`, indexed by `REGISTER_AF`
  .. `REGISTER_PC`, with `af()`, `set_af()`, `a()`, `set_a()`, `f()`, `set_f()`
  and the same for `bc`, `de`, `hl`, plus `sp()`, `set_sp()`, `pc()`,
  `set_pc()`. `gb->pc++` is `self.registers[REGISTER_PC] =
  self.pc().wrapping_add(1)` or a helper the CPU port writes. The mappers' union
  is one field per member (`self.mbc1`, `self.huc3`, ...); only the cartridge's
  own mapper uses its member. `mode2_x_bus` is also `object_flags`. `RtcTime` is
  the five bytes `data`, named by `RTC_SECONDS` .. `RTC_HIGH`, with
  `tpp1_hours()`, `tpp1_weekday()` and their setters for the TPP1 view.
- **Bit fields** are plain fields with their width in a comment. A write MUST be
  masked to the width, as C truncates it: `self.mbc1.bank_low = value & 0x1F`.
- **Pointers** are owned buffers (`rom`, `ram`, `vram`, `mbc_ram`, `screen`:
  `Vec`) or copies (`cartridge_type: Cartridge`, `dmg_palette:
  Option<Palette>`). Pointer arithmetic is an index. Where SameBoy steps
  `gb->cartridge_type++`, keep the index into `CART_DEFS` and take the next entry.
  Casts of byte arrays to `uint16_t *` (the OAM bug's `base[-4]`) read and write
  two bytes little-endian at the byte offset; write small helpers for them.
- **Pointers into `gb` passed with `gb`.** Rust does not allow `&mut self` and a
  `&mut` to one of its fields at once. Such a function takes what it reads of `gb`
  instead of `self`: `nrx2_glitch(model: Model, volume: &mut u8, ...)` is called as
  `nrx2_glitch(self.model, &mut self.apu.noise_channel.current_volume, ...)`. If
  that is not possible, pass an index or copy the value out and back.
- **Function pointer tables** (`opcodes`, `read_map`, `write_map`) are `static`
  arrays of `fn(&mut Gb, ...)` (`Gb::nop` and so on) or a `match`.

## State machines

`display_run` and `timers_run` are SameBoy's coroutines (`timing.h`):
`GB_STATE_MACHINE` adds the cycles and jumps, through a `switch` on
`<unit>_state`, to a label that may be deep inside loops; `GB_SLEEP` subtracts
cycles and, when the unit runs out, saves its label in `<unit>_state` and
returns. Rust has no `goto`, so every such function is ported in this one form:

1. `gb_state_machine!(self.display_cycles, cycles);` is the
   `GB_STATE_MACHINE` (`GB_BATCHABLE_STATE_MACHINE` also sets
   `let allow_batching = !force;` before it).
2. `let mut label: u16 = match self.display_state { <the labels listed by
   GB_STATE> => self.display_state as u16, _ => 0 };`. A state that is not
   listed starts at the top, as the C `switch` falls through to the code after it.
3. `loop { match label { ... } }`. Arm `0` is the code before the first label.
   Each C label `N` is arm `N`, from that label to the next label. A `while`,
   `for` or `if` with a label inside is taken apart: its head (the condition,
   and the increment of a `for`) and the code after it become arms of their own,
   numbered from 100 up, which exist only in Rust. A `break` out of such a loop is
   `label = <arm after the loop>; continue`; reaching the end of an arm is
   `label = <next arm>; continue`.
4. `GB_SLEEP(gb, display, 23, 1)` is
   `gb_sleep!(self.display_cycles, self.display_state, 2, label, 23, 1)`,
   with the machine's divisor (2 for display, 1 for div). It stores only the C
   label, and only when it returns, so `display_state` holds what it holds in
   SameBoy (memory.c tests `display_state == 22` and `== 29`).
5. `GB_BATCHPOINT(gb, display, 5, 80)` is the first statement of arm 5:
   `gb_batchpoint!(self.display_cycles, self.display_state, allow_batching, 5,
   80)`. `GB_BATCHED_CYCLES(gb, display)` is `self.display_cycles / 2`.
6. A `return` inside the machine is `return`: like C, it leaves `<unit>_state`
   as it was. A local that C keeps across a `GB_SLEEP` (which C would lose on a
   real return) is declared before the loop, so both paths behave as in C.

The test in `timing.rs` (`a_state_machine_resumes_at_the_label_it_slept_at`) is
a small machine in this form. In outline:

```rust
gb_state_machine!(self.div_cycles, cycles);
let mut label: u16 = match self.div_state { 1 | 2 => self.div_state as u16, _ => 0 };
loop {
    match label {
        0 => gb_sleep!(self.div_cycles, self.div_state, 1, label, 1, 3),
        1 | 100 => {
            // while (true) { ...; GB_SLEEP(gb, div, 2, 4); ... }
            gb_sleep!(self.div_cycles, self.div_state, 1, label, 2, 4)
        }
        2 => {
            // the rest of the loop body, then back to its head
            label = 100;
            continue;
        }
        _ => unreachable!(),
    }
}
```

## Callbacks

SameBoy calls back to its user; the core has no user code to call, so each
callback is either a field that the front end reads, or gone:

| Callback | Here |
|---|---|
| vblank | `vblank_just_occured` (as in SameBoy) and `vblank_type`, set where the callback was called; the frame is in `screen` |
| rgb_encode | `self.rgb_encode(r, g, b)`: RGBA, red in the low byte. "Is the callback set" is true |
| pixels output (`gb->screen`) | `screen: Vec<u32>`, `WIDTH * LINES`, allocated in `init`; never NULL |
| APU sample | `self.apu_output.samples.push(sample)` in `render` |
| log | `log` / `attributed_log` with `format_args!`, kept in `log_messages` (at most 256) |
| infrared | `infrared_output = value & 1 != 0` |
| camera get pixel | `camera_image: Option<Vec<u8>>`, 128 x 112; `None` means SameBoy's noise |
| rumble | `rumble_amplitude`, set where the callback was called (always: the port has no "callback not set" case) |
| boot ROM load | `request_boot_rom` sets `boot_rom_type`; the user calls `load_boot_rom_from_buffer` |
| serial bit start / end | gone: no link partner (`SB` shifts in 1s, as SameBoy does without a callback) |
| camera update request | gone: a shot takes the camera's own time (SameBoy's path without the callback) |
| execution, LCD line, LCD status, input, async input, input hint, ICD, JOYP write, read/write memory, printer, Workboy | gone |

## Boot ROM

As in SameBoy: the core holds `boot_rom: [u8; 0x900]`, maps it at reset
(`boot_rom_finished = false`) and unmaps it on the write to FF50. The image is
given by the core's user; gbemu supplies its own. No boot ROM of SameBoy's (its
`BootROMs/` folder) is read, ported or copied.

## Determinism

The core reads no clock, random source, file or environment variable.

- **Time.** SameBoy's `time(NULL)` is replaced by the console's own clock:
  `last_rtc_second` counts emulated seconds, starting at `RTC_EPOCH` (set in
  `init`), and no time passes while the console is off. So:
  - `GB_reset_internal`: `last_rtc_second = time(NULL)` is dropped (the value
    stays, with the rest of the `rtc` section).
  - `GB_load_battery_from_buffer`: `last_rtc_second > time(NULL)` is false, and
    `GB_rtc_set_time(gb, time(NULL))` is dropped; under `reset_rtc`,
    `last_rtc_second = RTC_EPOCH`.
  - Battery saves write `last_rtc_second` where SameBoy writes `time(NULL)`.
  - `GB_time_to_alarm`: `time(NULL) % 60` is `last_rtc_second % 60`.
  A front end that wants the clock to catch up after time away will call
  `rtc_set_time`, as an input, through the public API that comes later.
- **Random numbers.** `random_seed` and `random_enabled` are fields (they were
  statics). `init` sets `random_enabled = true`; the seed is the user's.
- **Floating point.** Every function of floating point comes from the `libm`
  crate (pure Rust), never from `std` (`f64::powf`, `sin`, `cos`, `sqrt`,
  `round`...), whose results come from the platform's math library and can
  differ in the last bit between machines. With `libm`, colour correction and
  the sound's band-limited table are the same to the bit everywhere. C's `round`
  is `libm::round`.
  `long` (camera.c) is `i64`.

## C to Rust

- **Integers.** Make every conversion explicit with `as` (which truncates as C
  does). The dev profile checks overflow, so where C relies on unsigned
  wraparound use `wrapping_add`, `wrapping_sub`, `wrapping_mul`, `wrapping_shl`.
  C does arithmetic on `uint8_t` and `uint16_t` in `int`: widen first where the
  intermediate value matters (`a + b > 0xFF`, comparisons of differences).
  `bool` in arithmetic is `x as u8`; `!!x` is `x != 0`.
- **Arrays.** Rust panics out of bounds where C reads past the end. Mask indexes
  as SameBoy does; where SameBoy reads past an array into the next field, port
  what it reads, and say so in a comment.
- **defs.h and friends.** `likely`, `unlikely`, `unrolled`, `nounroll`,
  `noinline`, `internal` disappear. `nodefault` and `unreachable()` are
  `unreachable!()`. `MIN`/`MAX` are `.min()`/`.max()` (or `core::cmp`).
  `inline_const(uint8_t[], {...})[i]` is a `const` array indexed. `LE16`/`BE16`
  and friends are `u16::from_le_bytes` / `to_le_bytes` and the like.
  `memcpy`/`memset` are `copy_from_slice` / `fill`. `assert` is
  `debug_assert!`. `GB_display_sync(gb)` is `self.display_sync()`.
- **Logging.** `GB_log(gb, "fmt %02x", v)` is
  `self.log(format_args!("fmt {v:02x}"))`; `GB_attributed_log(gb, GB_LOG_WARNING,
  ...)` is `self.attributed_log(LOG_WARNING, format_args!(...))`.

## Working on a module

- Port only your module's stubs. Read the C function whole, port it line by
  line in the same order, and keep SameBoy's comments that explain why.
- If you need a function of another module that is still `todo!`, call it
  anyway; do not port it in your module. If you need a field, a constant or a type
  that is missing, add it where it belongs (see "Names and places") and say so in
  your report.
- `#![allow(dead_code, unused)]` stays in `lib.rs` until the port is complete.
- No `unsafe`. Tests are named as sentences that must be true, and use only
  programs whose license allows it in git.
- `cargo build -p gbemu-core` and `cargo clippy -p gbemu-core --all-targets --
  -D warnings` pass when you are done, and `cargo fmt` has been run.

## Decided while porting

- **Clippy and a faithful form.** Where clippy objects to SameBoy's form and an
  idiom does exactly the same, use the idiom and keep C's form in a comment
  (`value.rotate_left(4) // (value >> 4) | (value << 4)`). Where SameBoy keeps
  cases apart that do the same, keep them and allow the lint on that statement
  only, with a comment (`#[allow(clippy::if_same_then_else)]`).
- **C's `++` and `--` in expressions** are small helpers of the module that has
  them: `cpu.rs` has `pc_post_inc` (`gb->pc++`), `pc_dec`, `sp_post_inc`,
  `sp_pre_dec` (`--gb->sp`), `hl_post_inc` and `hl_post_dec`, all wrapping.
- **Flags in AF.** `cpu.rs` declares `CARRY_FLAG`, `HALF_CARRY_FLAG`,
  `SUBTRACT_FLAG` and `ZERO_FLAG` again as `u16`, shadowing the `u8` ones of
  `gb.rs` in that module, so that `self.registers[REGISTER_AF] &= !(ZERO_FLAG |
  CARRY_FLAG)` is C's `gb->af &= ~(...)`. Elsewhere, widen before `!`:
  `!(FLAG as u16)`, never `!FLAG as u16`.
- **Testing one part alone.** A part may be tested without the parts it calls
  (which may not be ported yet) through a test-only stand-in. The CPU reaches the
  rest of the console only through `bus_read_memory`, `bus_write_memory`,
  `bus_advance_cycles`, `bus_trigger_oam_bug`, `bus_display_sync`, `bus_dma_run`,
  `bus_hdma_run` and `bus_timing_sync`, each the SameBoy call it names. Under
  `#[cfg(test)]` each first asks the test's flat 64 KiB memory, when one is set;
  outside tests each is only the call. No other behavior may depend on `cfg(test)`.
- **Test sets that are not ours** (SingleStepTests and the like) stay out of the
  repository. As in forge, `CHIP_TESTS` names the folder that has them
  (`$CHIP_TESTS/sm83/v1`); without it the test prints that it did not run, and
  passes. Run them in release:
  `CHIP_TESTS=FOLDER cargo test --release -p gbemu-core -- --nocapture sm83`.
  Where SameBoy does more than such a set models, SameBoy is the base, and the
  test lists each such case and what it leaves out.

## The machine and its public API

- **Battery saves** are SameBoy's bytes, laid out as SameBoy lays out its packed
  structs on the little-endian, 64-bit machines whose saves it reads and writes:
  RAM, then for an MBC3 clock `rtc_save.vba64` (48 bytes: `rtc_real` and
  `rtc_latched`, each byte followed by 3 bytes of zero padding, then
  `last_rtc_second` as a little-endian `u64`), for HuC3 `GB_huc3_rtc_time_t`
  (17 bytes, little-endian) and for TPP1 `tpp1_rtc_save_t` (20 bytes; `magic` and
  `version` big-endian). Loading also takes `vba32` (44 bytes) and
  `sameboy_legacy` (13 bytes, its `time_t` read as a little-endian `u64`).
- **What reset drops**: `gb->apu.apu_cycles_in_2mhz = true` (the field is only for
  SameBoy's old save states), `gb->version` and `gb->magic`.
- **The CRC-32 table** of `GB_get_rom_crc32` is computed by a `const` block; a
  test checks it against SameBoy's listed values.
- **Getters that only read** take `&self`: `save_battery_size`,
  `save_battery_to_buffer`, `get_battery_dirty`, `time_to_alarm`,
  `rom_supports_alarms`, `has_accelerometer`, `get_rom_crc32`.
- **The public API** in `lib.rs` (`GameBoy`) is SameBoy's calls in this order:
  - `GameBoy::new(model, boot_rom, seed)` is `GB_init`, then
    `GB_load_boot_rom_from_buffer`, `random_seed(seed)` and `GB_reset`, so that
    the power-on RAM comes from the user's seed (`init`'s own reset draws from
    seed 0 first; the same calls give the same console). The boot ROM image must
    be the model's size, 256 or 2304 bytes.
  - `load_rom` is `GB_load_rom_from_buffer` then `GB_reset`: a cartridge is put in
    and the console turned on, as a front end of SameBoy does. ROM images over
    2 GiB are refused, as their rounded size would not fit `rom_size`.
  - `run_frame(buttons)` empties `apu_output.samples`, calls `GB_set_key_mask`
    with the bits in SameBoy's key order, then `GB_run_frame`. The picture is
    `screen`, the sound `apu_output.samples` of that frame.
  - The template's `PowerOn { ram_fill, seed }` is gone: what RAM holds at power
    on is SameBoy's per model, from the seed.

## Decisions made while porting

- **C's `rand()`** (apu.c `interference`, the optional interference noise) is
  the C standard's example `rand` (`RAND_MAX` 32767) in `apu.rs`, on
  `apu_output.rand_seed`, which starts at 0. It is not `GB_random`, so turning
  the interference on does not change the console's other random numbers.
- **Signed values in unsigned arithmetic.** Where C's usual arithmetic
  conversions make a signed value unsigned and that changes the result, the port
  does the same: `band_limited_read` multiplies the `int32_t` level by the
  `uint32_t` multiplier as `u32` (so a negative level is rounded down, not toward
  zero), and an offset of cycles that C computes as `unsigned` wraps.

## The mappers' union, read through another member

The mappers' registers are one field per member of SameBoy's union, but SameBoy
reads `gb->mbc3.rtc_mapped` for every cartridge with an RTC, not only the MBC3
(`read_mbc_ram` for a TPP1, `write_mbc_ram` for a TPP1 and a HuC-3). In GCC's
little-endian bit field layout that bit is bit 3 of the union's second byte, so
`memory.rs` reads it through `mbc3_rtc_mapped()`: bit 3 of `huc3.ram_bank` on a
HuC-3, bit 11 of `tpp1.rom_bank` on a TPP1, and `mbc3.rtc_mapped` otherwise. Any
other read of one member while another mapper is in use is ported the same way:
work out the bits from the layout, and say so in a comment.

## Where SameBoy would dereference NULL

Where SameBoy reads a buffer that is NULL in a state the port can reach (no ROM
loaded, `rom_size == 0`, in `read_mbc_rom`), the port returns what the nearest
SameBoy check returns in the same state (`read_rom` gives 0xFF without a ROM),
and says so in a comment. A Rust index never panics on it.
