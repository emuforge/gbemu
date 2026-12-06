//! `handoff` and `compare`: the state in which a boot program hands over to the game, at its write
//! to `$FF50`, and the differences between two such states (`docs/hw/boot.md`).
//!
//! With ours this is for every build. With the `firmware` feature, `--firmware` runs a dump of the
//! developer's own console's boot ROM in place of ours, watched only where it meets the game and
//! the hardware (the harness's `guides/firmware.md`; `docs/development.md`, "Watching the
//! original"): what it leaves at the hand-off, and the writes it makes to the I/O registers, with
//! their time. Nothing inside it is logged: no instruction, no address that it runs at, and none of
//! its reads of itself. Of what it writes to memory only where it goes and how much is said, never
//! what: its logo and its variables are its own.

use std::collections::BTreeMap;

use gbemu_core::{GameBoy, Model, Snapshot};
use serde_json::{Value, json};

/// A run up to the hand-off.
pub struct Handoff {
    /// The state at the hand-off.
    pub state: Snapshot,
    /// The I/O registers that the boot program wrote (`$FF00-$FF7F` and `$FFFF`): when, where
    /// and what.
    pub io_writes: Vec<(u64, u16, u8)>,
    /// The bytes of memory that it wrote, by their addresses: not what it wrote.
    pub memory_written: Vec<u16>,
}

/// Runs the console from power on until the boot program writes to `$FF50`, with these buttons
/// held all the time, and at most `limit` of [`Snapshot::clock`]'s units.
pub fn run(gb: &mut GameBoy, held: u8, limit: u64) -> Result<Handoff, String> {
    gb.note_boot_writes();
    while gb.boot_rom_mapped() {
        gb.step(held);
        if gb.clock() > limit {
            gb.take_boot_writes();
            return Err("the boot program did not hand over".into());
        }
    }
    let writes = gb.take_boot_writes();
    let io = |address: u16| address >= 0xFF00 && !(0xFF80..0xFFFF).contains(&address);
    let io_writes = writes.iter().copied().filter(|&(_, address, _)| io(address)).collect();
    let mut memory_written: Vec<u16> =
        writes.iter().map(|&(_, address, _)| address).filter(|&address| !io(address)).collect();
    memory_written.sort_unstable();
    memory_written.dedup();
    Ok(Handoff { state: gb.snapshot(), io_writes, memory_written })
}

/// The header's fields that a boot program can look at.
pub fn header(rom: &[u8]) -> Value {
    let byte = |at: usize| rom.get(at).copied().unwrap_or(0);
    let title: Vec<u8> = (0x134..0x144).map(byte).collect();
    let sum = title.iter().fold(0u8, |sum, &b| sum.wrapping_add(b));
    json!({
        "title": hex(&title),
        "title_sum": sum,
        "cgb": byte(0x143),
        "new_licensee": hex(&[byte(0x144), byte(0x145)]),
        "sgb": byte(0x146),
        "type": byte(0x147),
        "old_licensee": byte(0x14B),
        "version": byte(0x14C),
        "checksum": byte(0x14D),
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

/// Spans of addresses, as `"8000-8FFF,9904"`.
fn spans(addresses: impl IntoIterator<Item = u32>) -> String {
    let mut out: Vec<(u32, u32)> = Vec::new();
    for at in addresses {
        match out.last_mut() {
            Some((_, end)) if *end + 1 == at => *end = at,
            _ => out.push((at, at)),
        }
    }
    let text: Vec<String> = out
        .iter()
        .map(|&(a, b)| if a == b { format!("{a:04X}") } else { format!("{a:04X}-{b:04X}") })
        .collect();
    text.join(",")
}

/// Where video memory holds something: the 16-byte blocks (a tile, or 16 places of a map) with a
/// byte that is not 0, as spans of their addresses. Never which bytes: that would draw them.
fn blocks(bytes: &[u8], base: u32) -> String {
    let full = bytes.chunks(16).enumerate().filter(|(_, block)| block.iter().any(|&b| b != 0));
    spans(full.flat_map(|(at, _)| {
        let start = base + 16 * at as u32;
        start..start + 16
    }))
}

/// How many bytes are not 0.
fn nonzero(bytes: &[u8]) -> usize {
    bytes.iter().filter(|&&b| b != 0).count()
}

/// The written addresses within `range`, and how many of them now hold a byte that is not 0.
fn written(
    handoff: &Handoff,
    range: std::ops::RangeInclusive<u16>,
    read: impl Fn(u16) -> u8,
) -> Value {
    let at: Vec<u16> =
        handoff.memory_written.iter().copied().filter(|a| range.contains(a)).collect();
    let full = at.iter().filter(|&&a| read(a) != 0).count();
    json!({ "at": spans(at.iter().map(|&a| u32::from(a))), "nonzero": full })
}

/// The fields of a hand-off, by name, each as a value that two runs can compare.
pub fn fields(handoff: &Handoff) -> BTreeMap<String, Value> {
    let s = &handoff.state;
    let mut out = BTreeMap::new();
    let mut put = |name: &str, value: Value| {
        out.insert(name.to_string(), value);
    };
    for (name, value) in ["a", "f", "b", "c", "d", "e", "h", "l"].iter().zip(s.registers) {
        put(name, json!(format!("{value:02X}")));
    }
    put("sp", json!(format!("{:04X}", s.sp)));
    put("pc", json!(format!("{:04X}", s.pc)));
    put("ime", json!(s.ime));
    put("ie", json!(format!("{:02X}", s.ie)));
    put("cgb_mode", json!(s.cgb_mode));
    put("double_speed", json!(s.double_speed));
    put("key0", json!(format!("{:02X}", s.io_kept[0x4C])));
    // Each I/O register as the CPU reads it, but wave memory, which is a field of its own.
    for at in (0..0x80).filter(|at| !(0x30..0x40).contains(at)) {
        put(&format!("io_ff{at:02x}"), json!(format!("{:02X}", s.io[at])));
    }
    put("wave", json!(hex(&s.io_kept[0x30..0x40])));
    put("bg_palettes", json!(hex(&s.background_palettes)));
    put("obj_palettes", json!(hex(&s.object_palettes)));
    let (bank0, bank1) = s.vram.split_at(s.vram.len().min(0x2000));
    put("vram0_blocks", json!(blocks(bank0, 0x8000)));
    put("vram1_blocks", json!(blocks(bank1, 0x8000)));
    put("vram_nonzero", json!(nonzero(&s.vram)));
    put("oam_nonzero", json!(nonzero(&s.oam)));
    // Which bank of work memory is at $D000 is the boot program's: what it wrote there is counted
    // in the bank that SVBK selects at the hand-off.
    let bank = usize::from(s.io_kept[0x70] & 7).max(1) * 0x1000;
    let wram = |a: u16| {
        let offset = usize::from(a - 0xC000) & 0x1FFF;
        let offset = if offset < 0x1000 { offset } else { bank + offset - 0x1000 };
        s.wram.get(offset).copied().unwrap_or(0)
    };
    // In either bank: vram_nonzero counts what video memory holds.
    put("vram_written", written(handoff, 0x8000..=0x9FFF, |_| 0)["at"].clone());
    put("oam_written", written(handoff, 0xFE00..=0xFE9F, |a| s.oam[usize::from(a - 0xFE00)]));
    put("wram_written", written(handoff, 0xC000..=0xFDFF, wram));
    put("hram_written", written(handoff, 0xFF80..=0xFFFE, |a| s.hram[usize::from(a - 0xFF80)]));
    put("div_counter", json!(s.div_counter));
    put("line", json!(s.line));
    put("line_cycles", json!(s.line_cycles));
    put("display_state", json!(s.display_state));
    put("display_cycles", json!(s.display_cycles));
    // The step of the sound's frame sequencer: the sound uses only its low three bits (apu.rs).
    put("sound_step", json!(s.sound_sequencer & 7));
    put("sound_active", json!(s.sound_active));
    put("square_volume", json!(s.square_volume));
    // The time is the boot program's own: ours is shorter by design (docs/hw/boot.md).
    put("clock", json!(s.clock));
    out
}

/// The fields that are not compared: the time since power on, which is ours to choose (no logo and
/// no animation). What the divider, the screen and the sound have counted is compared.
pub const NOT_COMPARED: [&str; 1] = ["clock"];

/// The I/O writes as text, one a line: the time in the units of [`Snapshot::clock`], the register
/// and the value.
pub fn io_writes(handoff: &Handoff) -> String {
    handoff
        .io_writes
        .iter()
        .map(|(time, at, value)| format!("{time} {at:04X} {value:02X}\n"))
        .collect()
}

/// The model that runs a game: the Color, unless `model` says otherwise.
pub fn model(model: Option<Model>) -> Model {
    model.unwrap_or(Model::CgbE)
}
