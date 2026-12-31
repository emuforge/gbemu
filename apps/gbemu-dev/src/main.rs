//! Runs the core without a window, for developers: to see its pictures, to time it, and to compare
//! two builds frame by frame (forge's `tools/builds.py`). It only reads games
//! (`docs/development.md`).
#![forbid(unsafe_code)]

#[cfg(feature = "firmware")]
mod firmware;
mod handoff;

use std::io::Write;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use gbemu_core::{GameBoy, Memory, Model, SCREEN_HEIGHT, SCREEN_WIDTH, boot};

const USAGE: &str = "\
usage: gbemu-dev COMMAND GAME [options]

  run      runs the frames, and ends with a line of JSON: \"us\", the CPU time of a frame in
           microseconds, and \"ram\", a hash of the memory at the end
  verify   hashes of each frame's memory, picture, sound and state, 8 bytes each, to --out
  core     a hash of each frame's memory and state, 8 bytes, to --out (--headless changes nothing yet)
  shot     pictures after the frames --at (with commas), to --out-N.ppm
  reload   saves states along the run and loads each, into a console that has run on and drawn
           something else or into a new one, then compares every frame after it with the run
           that never stopped; fails at the first that differs
  handoff  runs to the boot program's hand-off (its write to $FF50) and prints the state there
           as a line of JSON: the registers, the I/O registers, the palettes, which bytes of
           memory it wrote or are not 0 (never what they hold), the timers and the screen
  compare  the hand-off of the original (--firmware) and of ours, field by field

  --frames N   how many frames (600, or those of --random)
  --random N   N frames with buttons that look random, and are the same each time: Start for
               the first 900 frames, now and then, and then any buttons
  --headless   accepted for builds.py; the core has no such mode yet
  --at N,N     for shot: after which frames (the last frame)
  --out PATH   for shot: where, without -N.ppm (shot)
  --model M    dmg, mgb, cgb or agb; by default, the Color when the header says the game is for
               it, and the DMG otherwise
  --press F:B  hold buttons B (a, b, start, select, up, down, left, right, joined with +) from
               frame F for 10 frames; can be given more than once
  --hold B     hold buttons B from power on until the hand-off
  --colours C  on the Color, a game for the monochrome models in one of the colour sets that a
               player can choose, by its name (Grey, Inverted...), in place of its own
  --from-handoff  count the frames from the hand-off, not from power on
  --follow N   for compare: the original's state at the hand-off with our high memory (all of it,
               $FF80-$FFEF, $FFF0-$FFFE), work or video memory, or all of them, against the
               original's own for N frames: the first frame after which the game went on otherwise
               in memory, and in its picture
  --writes PATH   for handoff: the boot program's writes to the I/O registers, to PATH: the time
               in 8 MHz units since power on, the register and the value, one a line
  --firmware PATH  only in a build with the firmware feature: a dump of your own console's boot
               ROM, in place of ours (docs/development.md); handoff and compare default to the
               Color for a dump of 2,304 bytes and the Game Boy for one of 256";

struct Options {
    frames: u32,
    random: bool,
    at: Vec<u32>,
    out: PathBuf,
    model: Option<Model>,
    presses: Vec<(u32, u8)>,
    hold: u8,
    colours: Option<&'static gbemu_core::Colours>,
    follow: u32,
    from_handoff: bool,
    writes: Option<PathBuf>,
    firmware: Option<PathBuf>,
}

fn buttons(names: &str) -> Result<u8, String> {
    use gbemu_core::button::*;
    names.split('+').try_fold(0, |all, name| {
        Ok(all
            | match name {
                "a" => A,
                "b" => B,
                "start" => START,
                "select" => SELECT,
                "up" => UP,
                "down" => DOWN,
                "left" => LEFT,
                "right" => RIGHT,
                _ => return Err(format!("no button {name}")),
            })
    })
}

fn options(args: &[String]) -> Result<Options, String> {
    let mut options = Options {
        frames: 600,
        random: false,
        at: Vec::new(),
        out: "shot".into(),
        model: None,
        presses: Vec::new(),
        hold: 0,
        colours: None,
        follow: 0,
        from_handoff: false,
        writes: None,
        firmware: None,
    };
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--frames" => {
                options.frames = value()?.parse().map_err(|e| format!("--frames: {e}"))?
            }
            "--at" => {
                options.at = value()?
                    .split(',')
                    .map(|n| n.parse().map_err(|e| format!("--at: {e}")))
                    .collect::<Result<_, _>>()?
            }
            "--out" => options.out = value()?.into(),
            "--random" => {
                options.frames = value()?.parse().map_err(|e| format!("--random: {e}"))?;
                options.random = true;
            }
            "--headless" => {}
            "--model" => {
                options.model = Some(match value()?.as_str() {
                    "dmg" => Model::DmgB,
                    "mgb" => Model::Mgb,
                    "cgb" => Model::CgbE,
                    "agb" => Model::AgbA,
                    other => return Err(format!("no model {other}")),
                })
            }
            "--press" => {
                let press = value()?;
                let (frame, names) = press.split_once(':').ok_or("--press is FRAME:BUTTONS")?;
                options
                    .presses
                    .push((frame.parse().map_err(|e| format!("--press: {e}"))?, buttons(names)?));
            }
            "--hold" => options.hold = buttons(value()?)?,
            "--colours" => {
                let name = value()?;
                let found = gbemu_core::CHOICES.iter().find(|c| c.name.eq_ignore_ascii_case(name));
                options.colours = Some(found.ok_or(format!("no colours {name}"))?);
            }
            "--from-handoff" => options.from_handoff = true,
            "--follow" => {
                options.follow = value()?.parse().map_err(|e| format!("--follow: {e}"))?
            }
            "--writes" => options.writes = Some(value()?.into()),
            "--firmware" => options.firmware = Some(value()?.into()),
            other => return Err(format!("unknown option {other}")),
        }
    }
    Ok(options)
}

/// The model a game is made for: the Color when its header's byte at $0143 has bit 7.
fn model_for(rom: &[u8]) -> Model {
    if rom.get(0x143).is_some_and(|flag| flag & 0x80 != 0) { Model::CgbE } else { Model::DmgB }
}

/// Buttons that look random and are the same each time: Start for 4 frames of each second until
/// frame 900, so that games get past their title, then buttons that change every 8 frames.
fn random(frame: u32) -> u8 {
    if frame < 900 {
        return if frame % 60 < 4 { gbemu_core::button::START } else { 0 };
    }
    let h = hash(7, &u64::from(frame / 8).to_le_bytes());
    if h & 3 == 0 { 0 } else { (h >> 8 & h >> 16) as u8 }
}

/// A quick hash. It only tells whether something is the same.
fn hash(mut h: u64, data: &[u8]) -> u64 {
    let (words, rest) = data.as_chunks::<8>();
    for word in words {
        h = (h ^ u64::from_le_bytes(*word)).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29);
    }
    rest.iter().fold(h, |h, &byte| (h ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3))
}

/// Seconds that this thread ran for, without the time when others had the CPU. Where the system
/// does not say that, it is the time that passed.
fn cpu(start: Instant) -> f64 {
    let ran = std::fs::read_to_string("/proc/thread-self/schedstat").ok();
    let ran = ran.and_then(|text| text.split(' ').next()?.parse::<f64>().ok());
    ran.map_or_else(|| start.elapsed().as_secs_f64(), |ns| ns / 1e9)
}

fn held(options: &Options, frame: u32) -> u8 {
    if options.random {
        return random(frame);
    }
    options
        .presses
        .iter()
        .filter(|(from, _)| (*from..from + 10).contains(&frame))
        .fold(0, |all, (_, buttons)| all | buttons)
}

fn write_ppm(path: &Path, frame: &[u32]) -> std::io::Result<()> {
    let mut out = Vec::with_capacity(20 + frame.len() * 3);
    write!(out, "P6\n{SCREEN_WIDTH} {SCREEN_HEIGHT}\n255\n")?;
    for pixel in frame {
        out.extend_from_slice(&pixel.to_le_bytes()[..3]);
    }
    std::fs::write(path, out)
}

/// The dump that `--firmware` names, and the model that runs it.
#[cfg(feature = "firmware")]
fn firmware_image(path: &Path, model: Option<Model>) -> Result<(Vec<u8>, Model), String> {
    firmware::load(path, model)
}

#[cfg(not(feature = "firmware"))]
fn firmware_image(_: &Path, _: Option<Model>) -> Result<(Vec<u8>, Model), String> {
    Err("--firmware needs a build with the firmware feature (docs/development.md)".into())
}

/// A console with this boot program and the game in it, turned on.
fn console(model: Model, boot_image: &[u8], rom: &[u8]) -> Result<GameBoy, String> {
    let mut gb = GameBoy::new(model, boot_image, 0).map_err(|e| e.to_string())?;
    gb.load_rom(rom).map_err(|e| format!("refused: {e}"))?;
    gb.set_sample_rate(48_000);
    Ok(gb)
}

/// The longest that a boot program may take: ten seconds.
const BOOT_LIMIT: u64 = 10 * 8_388_608;

/// `handoff` and `compare`.
fn handoff(command: &str, game: &Path, rom: &[u8], options: &Options) -> Result<(), String> {
    let original = match &options.firmware {
        Some(path) => Some(firmware_image(path, options.model)?),
        None if command == "compare" => return Err("compare needs --firmware".into()),
        None => None,
    };
    let model = handoff::model(options.model.or(original.as_ref().map(|(_, model)| *model)));
    let mut our_console = console(model, boot::for_model(model), rom)?;
    let ours = handoff::run(&mut our_console, options.hold, BOOT_LIMIT)?;
    let name = game.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let print = |boot: &str, run: &handoff::Handoff| {
        let line = serde_json::json!({
            "game": name, "boot": boot, "model": format!("{model:?}"), "held": options.hold,
            "header": handoff::header(rom), "fields": handoff::fields(run),
        });
        println!("{line}");
    };
    let Some((image, _)) = original else {
        print("ours", &ours);
        return write_io(options, &ours);
    };
    let mut their_console = console(model, &image, rom)?;
    let theirs = handoff::run(&mut their_console, options.hold, BOOT_LIMIT)?;
    if command == "handoff" {
        print("original", &theirs);
        return write_io(options, &theirs);
    }
    let (a, b) = (handoff::fields(&theirs), handoff::fields(&ours));
    // The original's hand-off too, for tools that read the reports of many games.
    print("original", &theirs);
    let mut differ = Vec::new();
    for (field, value) in &a {
        if handoff::NOT_COMPARED.contains(&field.as_str()) || b.get(field) == Some(value) {
            continue;
        }
        let ours = b.get(field).unwrap_or(&serde_json::Value::Null);
        println!("differs {field}: original {value} ours {ours}");
        differ.push(field.clone());
    }
    // What the memories that differ do to the game: frames until it goes on otherwise.
    let mut followed = serde_json::Map::new();
    if options.follow > 0 {
        // High memory in two parts: $FF80-$FFEF, and the stack's $FFF0-$FFFE.
        let parts: [Part; 6] = [
            ("high", &[(Memory::High, 0..0x7F)]),
            ("high_ff80", &[(Memory::High, 0..0x70)]),
            ("high_fff0", &[(Memory::High, 0x70..0x7F)]),
            ("work", &[(Memory::Work, 0..usize::MAX)]),
            ("video", &[(Memory::Video, 0..usize::MAX)]),
            (
                "all",
                &[
                    (Memory::High, 0..0x7F),
                    (Memory::Work, 0..usize::MAX),
                    (Memory::Video, 0..usize::MAX),
                    (Memory::Object, 0..usize::MAX),
                ],
            ),
        ];
        for (name, memories) in parts {
            let mut with_ours = their_console.clone();
            for (memory, offsets) in memories {
                with_ours.copy_bytes(*memory, &our_console, offsets.clone());
            }
            let (memory, picture) = follow(&their_console, &with_ours, options.follow);
            let said =
                |f: Option<u32>| f.map_or_else(|| "same".to_string(), |f| format!("from {f}"));
            let frames = options.follow;
            println!(
                "follow {name}: memory {}, picture {} of {frames}",
                said(memory),
                said(picture)
            );
            followed
                .insert(name.into(), serde_json::json!({ "memory": memory, "picture": picture }));
        }
    }
    let summary = serde_json::json!({ "compare": {
        "game": name, "held": options.hold, "fields": a.len() - handoff::NOT_COMPARED.len(),
        "differ": differ, "follow": followed,
    }});
    println!("{summary}");
    Ok(())
}

/// What `--follow` puts into the original's state: a name, and offsets of memories.
type Part = (&'static str, &'static [(Memory, Range<usize>)]);

/// Runs two consoles for `frames` frames without buttons, and gives the first frame (from 1) after
/// which the game has gone on otherwise in memory (a byte differs that was the same at the start),
/// and the first after which its picture differs. Bytes that differed at the start and still do
/// are what the game has not read or written.
fn follow(a: &GameBoy, b: &GameBoy, frames: u32) -> (Option<u32>, Option<u32>) {
    const MEMORIES: [Memory; 4] = [Memory::Video, Memory::Object, Memory::Work, Memory::High];
    let (mut a, mut b) = (a.clone(), b.clone());
    // For each memory, a mask of the bytes that differed at the start.
    let differed: Vec<Vec<u8>> = MEMORIES
        .iter()
        .map(|&m| a.memory(m).iter().zip(b.memory(m)).map(|(x, y)| x ^ y).collect())
        .collect();
    // Whether a byte differs now that was the same at the start, 8 bytes at a time.
    let went_on = |a: &GameBoy, b: &GameBoy| {
        MEMORIES.iter().zip(&differed).any(|(&m, before)| {
            let (x, y) = (a.memory(m), b.memory(m));
            x != y
                && x.chunks(8).zip(y.chunks(8)).zip(before.chunks(8)).any(|((x, y), was)| {
                    x != y && x.iter().zip(y).zip(was).any(|((p, q), &w)| p != q && w == 0)
                })
        })
    };
    let (mut memory, mut picture) = (None, None);
    for frame in 1..=frames {
        a.run_frame(0);
        b.run_frame(0);
        if picture.is_none() && a.frame() != b.frame() {
            picture = Some(frame);
        }
        if memory.is_none() && went_on(&a, &b) {
            memory = Some(frame);
        }
        if memory.is_some() && picture.is_some() {
            break;
        }
    }
    (memory, picture)
}

fn write_io(options: &Options, run: &handoff::Handoff) -> Result<(), String> {
    match &options.writes {
        Some(path) => std::fs::write(path, handoff::io_writes(run))
            .map_err(|e| format!("{}: {e}", path.display())),
        None => Ok(()),
    }
}

fn run(command: &str, game: &Path, options: &Options) -> Result<(), String> {
    let rom = forge_app::files::read_game(game, &["gb", "gbc", "zip"])?;
    if matches!(command, "handoff" | "compare") {
        return handoff(command, game, &rom, options);
    }
    let (boot_image, model) = match &options.firmware {
        Some(path) => firmware_image(path, options.model.or(Some(model_for(&rom))))?,
        None => {
            let model = options.model.unwrap_or_else(|| model_for(&rom));
            (boot::for_model(model).to_vec(), model)
        }
    };
    let new = || {
        let mut gb = console(model, &boot_image, &rom)?;
        gb.set_monochrome_colours(options.colours);
        while (options.hold != 0 || options.from_handoff) && gb.boot_rom_mapped() {
            gb.step(options.hold);
            if gb.clock() > BOOT_LIMIT {
                return Err("the boot program did not hand over".to_string());
            }
        }
        Ok::<_, String>(gb)
    };
    let out = || -> Result<std::io::BufWriter<std::fs::File>, String> {
        let file = std::fs::File::create(&options.out)
            .map_err(|e| format!("{}: {e}", options.out.display()))?;
        Ok(std::io::BufWriter::new(file))
    };
    let mut gb = new()?;
    match command {
        "run" => {
            let start = Instant::now();
            let before = cpu(start);
            for frame in 0..options.frames {
                gb.run_frame(held(options, frame));
            }
            let us = (cpu(start) - before) * 1e6 / f64::from(options.frames.max(1));
            let (frames, ram) = (options.frames, gb.memory_hash());
            println!("{{\"frames\":{frames},\"us\":{us:.2},\"ram\":\"{ram:016x}\"}}");
        }
        "verify" | "core" => {
            let mut file = out()?;
            for frame in 0..options.frames {
                gb.run_frame(held(options, frame));
                let hashes = if command == "core" {
                    vec![gb.memory_hash() ^ gb.state_hash().rotate_left(1)]
                } else {
                    let picture: Vec<u8> =
                        gb.frame().iter().flat_map(|dot| dot.to_le_bytes()).collect();
                    let sound: Vec<u8> =
                        gb.samples().flatten().flat_map(i16::to_le_bytes).collect();
                    vec![gb.memory_hash(), hash(1, &picture), hash(1, &sound), gb.state_hash()]
                };
                for h in hashes {
                    file.write_all(&h.to_le_bytes()).map_err(|e| e.to_string())?;
                }
            }
            file.flush().map_err(|e| e.to_string())?;
            println!("{} frames", options.frames);
        }
        "reload" => {
            let checked = reload(options, &new)?;
            println!("{checked} frames after loading were the same");
        }
        _ => {
            for frame in 0..options.frames {
                gb.run_frame(held(options, frame));
                if options.at.contains(&(frame + 1))
                    || (options.at.is_empty() && frame + 1 == options.frames)
                {
                    let path =
                        PathBuf::from(format!("{}-{}.ppm", options.out.display(), frame + 1));
                    write_ppm(&path, gb.frame()).map_err(|e| format!("{}: {e}", path.display()))?;
                }
            }
        }
    }
    Ok(())
}

/// Saves a state every `period` frames (a quarter of the run, at most 500), loads it into a
/// console that ran 90 frames on from there, or into a new one, and compares the 60 frames after
/// it with the console that saved it: the picture, the sound, the memory and the whole state.
/// Says how many frames were compared.
fn reload(options: &Options, new: &dyn Fn() -> Result<GameBoy, String>) -> Result<u32, String> {
    let period = (options.frames / 4).clamp(1, 500);
    let (mut old, mut other) = (new()?, new()?);
    let (mut frame, mut checked, mut point) = (0, 0, 0);
    while frame < options.frames {
        old.run_frame(held(options, frame));
        frame += 1;
        if frame % period != 0 || frame == options.frames {
            continue;
        }
        let state = old.save_state();
        point += 1;
        let mut loaded = if point % 2 == 0 {
            (frame..(frame + 90).min(options.frames))
                .for_each(|f| other.run_frame(held(options, f)));
            other
        } else {
            new()?
        };
        loaded.load_state(&state).map_err(|e| format!("the state of frame {frame}: {e}"))?;
        if loaded.save_state() != state {
            return Err(format!("the state of frame {frame} is not the same after loading"));
        }
        for f in frame..(frame + 60).min(options.frames) {
            old.run_frame(held(options, f));
            loaded.run_frame(held(options, f));
            let same = old.frame() == loaded.frame()
                && old.samples().eq(loaded.samples())
                && old.memory_hash() == loaded.memory_hash()
                && old.state_hash() == loaded.state_hash();
            if !same {
                return Err(format!("frame {f} differs, after the state of frame {frame}"));
            }
            checked += 1;
        }
        frame = (frame + 60).min(options.frames);
        if old.save_state() != loaded.save_state() {
            return Err(format!("the whole state differs at frame {frame}"));
        }
        other = loaded;
    }
    Ok(checked)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if matches!(args.first().map(String::as_str), Some("-h" | "--help" | "help")) {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let (Some(command), Some(game)) = (args.first(), args.get(1)) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    if !matches!(
        command.as_str(),
        "run" | "verify" | "core" | "shot" | "reload" | "handoff" | "compare"
    ) {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    match options(&args[2..]).and_then(|options| run(command, Path::new(game), &options)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("gbemu-dev: {error}");
            // builds.py: status 3 when the core refuses the game.
            if error.starts_with("refused") { ExitCode::from(3) } else { ExitCode::FAILURE }
        }
    }
}
