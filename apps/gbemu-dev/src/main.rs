//! Runs the core without a window, for developers: to see its pictures, to time it, and to compare
//! two builds frame by frame (forge's `tools/builds.py`). It only reads games
//! (`docs/development.md`).
#![forbid(unsafe_code)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use gbemu_core::{GameBoy, Model, SCREEN_HEIGHT, SCREEN_WIDTH, boot};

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

  --frames N   how many frames (600, or those of --random)
  --random N   N frames with buttons that look random, and are the same each time: Start for
               the first 900 frames, now and then, and then any buttons
  --headless   accepted for builds.py; the core has no such mode yet
  --at N,N     for shot: after which frames (the last frame)
  --out PATH   for shot: where, without -N.ppm (shot)
  --model M    dmg, mgb, cgb or agb; by default, the Color when the header says the game is for
               it, and the DMG otherwise
  --press F:B  hold buttons B (a, b, start, select, up, down, left, right, joined with +) from
               frame F for 10 frames; can be given more than once";

struct Options {
    frames: u32,
    random: bool,
    at: Vec<u32>,
    out: PathBuf,
    model: Option<Model>,
    presses: Vec<(u32, u8)>,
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

fn run(command: &str, game: &Path, options: &Options) -> Result<(), String> {
    let rom = forge_app::files::read_game(game, &["gb", "gbc", "zip"])?;
    let model = options.model.unwrap_or_else(|| model_for(&rom));
    let new = || {
        let mut gb = GameBoy::new(model, boot::for_model(model), 0).map_err(|e| e.to_string())?;
        gb.load_rom(&rom).map_err(|e| format!("refused: {e}"))?;
        gb.set_sample_rate(48_000);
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
    let (Some(command), Some(game)) = (args.first(), args.get(1)) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    if !matches!(command.as_str(), "run" | "verify" | "core" | "shot" | "reload") {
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
