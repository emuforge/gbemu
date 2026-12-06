//! Runs the core without a window, for developers: to see its pictures and to time it. It only
//! reads games (`docs/development.md`).
#![forbid(unsafe_code)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use gbemu_core::{GameBoy, Model, SCREEN_HEIGHT, SCREEN_WIDTH, boot};

const USAGE: &str = "\
usage: gbemu-dev COMMAND GAME [options]

  run      runs the frames, and says how long they took and the last picture's hash
  shot     pictures after the frames --at (with commas), to --out-N.ppm

  --frames N   how many frames (600)
  --at N,N     for shot: after which frames (the last frame)
  --out PATH   for shot: where, without -N.ppm (shot)
  --model M    dmg, mgb, cgb or agb; by default, the Color when the header says the game is for
               it, and the DMG otherwise
  --press F:B  hold buttons B (a, b, start, select, up, down, left, right, joined with +) from
               frame F for 10 frames; can be given more than once";

struct Options {
    frames: u32,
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

fn held(options: &Options, frame: u32) -> u8 {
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

/// FNV-1a over the picture, to tell two runs apart.
fn hash(frame: &[u32]) -> u64 {
    frame.iter().flat_map(|pixel| pixel.to_le_bytes()).fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn run(command: &str, game: &Path, options: &Options) -> Result<(), String> {
    let rom = forge_app::files::read_game(game, &["gb", "gbc", "zip"])?;
    let model = options.model.unwrap_or_else(|| model_for(&rom));
    let mut gb = GameBoy::new(model, boot::for_model(model), 0).map_err(|e| e.to_string())?;
    gb.load_rom(&rom).map_err(|e| e.to_string())?;
    let start = Instant::now();
    for frame in 1..=options.frames {
        gb.run_frame(held(options, frame));
        if command == "shot"
            && (options.at.contains(&frame) || (options.at.is_empty() && frame == options.frames))
        {
            let path = PathBuf::from(format!("{}-{frame}.ppm", options.out.display()));
            write_ppm(&path, gb.frame()).map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }
    let took = start.elapsed();
    println!(
        "{model:?} {} frames in {:.3} s ({:.1} us a frame), picture {:016x}",
        options.frames,
        took.as_secs_f64(),
        took.as_secs_f64() * 1e6 / f64::from(options.frames.max(1)),
        hash(gb.frame())
    );
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(command), Some(game)) = (args.first(), args.get(1)) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    if command != "run" && command != "shot" {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    match options(&args[2..]).and_then(|options| run(command, Path::new(game), &options)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("gbemu-dev: {error}");
            ExitCode::FAILURE
        }
    }
}
