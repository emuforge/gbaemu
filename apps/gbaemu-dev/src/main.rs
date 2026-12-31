//! Runs the GBA core without a window, for developers: timing, frame-by-frame hash verification
//! (compatible with forge's `tools/builds.py`), screenshots, and savestate reload checks.
#![forbid(unsafe_code)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use gbaemu_core::{Gba, SCREEN_HEIGHT, SCREEN_WIDTH};

const USAGE: &str = "\
usage: gbaemu-dev COMMAND GAME [options]

  run      runs the frames, and ends with a line of JSON: \"us\", the CPU time of a frame in
           microseconds, and \"ram\", a hash of the memory at the end
  verify   hashes of each frame's memory, picture, sound and state, 8 bytes each, to --out
  core     a hash of each frame's memory and state, 8 bytes, to --out
  shot     pictures after the frames --at (with commas), to --out-N.ppm
  reload   saves states along the run and loads each into a running or fresh console, checking
           every frame after it against the continuous run

  --frames N   how many frames (600, or those of --random)
  --random N   N frames with deterministic pseudo-random buttons
  --headless   skip pixel rendering and audio resampling
  --at N,N     for shot: after which frames (default: last frame)
  --out PATH   output file path (or prefix for shot)
  --press F:B  hold buttons B (a, b, l, r, start, select, up, down, left, right, joined with +)
               from frame F for 10 frames; repeatable";

struct Options {
    frames: u32,
    random: bool,
    headless: bool,
    at: Vec<u32>,
    out: PathBuf,
    presses: Vec<(u32, u16)>,
}

fn buttons(names: &str) -> Result<u16, String> {
    use gbaemu_core::button::*;
    names.split('+').try_fold(0, |all, name| {
        Ok(all
            | match name {
                "a" => A,
                "b" => B,
                "l" => L,
                "r" => R,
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
    let mut opts = Options {
        frames: 600,
        random: false,
        headless: false,
        at: Vec::new(),
        out: "shot".into(),
        presses: Vec::new(),
    };
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let mut value = || iter.next().ok_or_else(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "--frames" => opts.frames = value()?.parse().map_err(|e| format!("--frames: {e}"))?,
            "--random" => {
                opts.frames = value()?.parse().map_err(|e| format!("--random: {e}"))?;
                opts.random = true;
            }
            "--headless" => opts.headless = true,
            "--at" => {
                opts.at = value()?
                    .split(',')
                    .map(|n| n.parse().map_err(|e| format!("--at: {e}")))
                    .collect::<Result<_, _>>()?;
            }
            "--out" => opts.out = value()?.into(),
            "--press" => {
                let spec = value()?;
                let (frame, names) = spec.split_once(':').ok_or("--press is FRAME:BUTTONS")?;
                opts.presses
                    .push((frame.parse().map_err(|e| format!("--press: {e}"))?, buttons(names)?));
            }
            other => return Err(format!("unknown option {other}")),
        }
    }
    Ok(opts)
}

fn hash(mut h: u64, data: &[u8]) -> u64 {
    let (words, rest) = data.as_chunks::<8>();
    for word in words {
        h = (h ^ u64::from_le_bytes(*word)).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(29);
    }
    rest.iter().fold(h, |h, &byte| (h ^ u64::from(byte)).wrapping_mul(0x0100_0000_01B3))
}

fn memory_hash(gba: &Gba) -> u64 {
    let mut h = hash(1, gba.ewram());
    h = hash(h, gba.iwram());
    h = hash(h, gba.vram());
    let mut pal = [0u8; 1024];
    for (i, &p) in gba.palette().iter().enumerate() {
        pal[i * 2..i * 2 + 2].copy_from_slice(&p.to_le_bytes());
    }
    h = hash(h, &pal);
    let mut oam = [0u8; 1024];
    for (i, &o) in gba.oam().iter().enumerate() {
        oam[i * 2..i * 2 + 2].copy_from_slice(&o.to_le_bytes());
    }
    hash(h, &oam)
}

fn state_hash(gba: &mut Gba) -> u64 {
    let bytes = gba.save_state();
    hash(1, &bytes)
}

fn random_buttons(frame: u32) -> u16 {
    if frame < 900 {
        return if frame % 60 < 4 { gbaemu_core::button::START } else { 0 };
    }
    let h = hash(7, &u64::from(frame / 8).to_le_bytes());
    if h & 3 == 0 { 0 } else { ((h >> 8) & (h >> 16) & 0x03FF) as u16 }
}

fn held(opts: &Options, frame: u32) -> u16 {
    if opts.random {
        return random_buttons(frame);
    }
    opts.presses
        .iter()
        .filter(|(from, _)| (*from..from + 10).contains(&frame))
        .fold(0, |all, (_, b)| all | b)
}

fn cpu_seconds(start: Instant) -> f64 {
    let ran = std::fs::read_to_string("/proc/thread-self/schedstat").ok();
    let ran = ran.and_then(|text| text.split(' ').next()?.parse::<f64>().ok());
    ran.map_or_else(|| start.elapsed().as_secs_f64(), |ns| ns / 1e9)
}

fn write_ppm(path: &Path, frame: &[u32]) -> std::io::Result<()> {
    let mut out = Vec::with_capacity(24 + frame.len() * 3);
    write!(out, "P6\n{SCREEN_WIDTH} {SCREEN_HEIGHT}\n255\n")?;
    for &pixel in frame {
        out.extend_from_slice(&pixel.to_le_bytes()[..3]);
    }
    std::fs::write(path, out)
}

fn run(command: &str, game: &Path, opts: &Options) -> Result<(), String> {
    let rom = forge_app::files::read_game(game, &["gba", "zip"])?;
    if rom.len() < 0xC0 {
        return Err("refused: file is too small to be a GBA ROM".into());
    }
    let make = || {
        let mut gba = Gba::new();
        gba.set_sample_rate(48_000);
        gba.set_headless(opts.headless);
        gba.load_rom(&rom);
        gba
    };

    let mut gba = make();
    match command {
        "run" => {
            let start = Instant::now();
            let before = cpu_seconds(start);
            for frame in 0..opts.frames {
                gba.run_frame(held(opts, frame));
            }
            let us = (cpu_seconds(start) - before) * 1e6 / f64::from(opts.frames.max(1));
            let ram = memory_hash(&gba);
            println!("{{\"frames\":{},\"us\":{us:.2},\"ram\":\"{ram:016x}\"}}", opts.frames);
        }
        "verify" | "core" => {
            let file = std::fs::File::create(&opts.out)
                .map_err(|e| format!("{}: {e}", opts.out.display()))?;
            let mut writer = std::io::BufWriter::new(file);
            for frame in 0..opts.frames {
                gba.run_frame(held(opts, frame));
                let hashes = if command == "core" {
                    vec![memory_hash(&gba) ^ state_hash(&mut gba).rotate_left(1)]
                } else {
                    let picture = gba.frame_rgba_bytes();
                    let sound: Vec<u8> =
                        gba.samples().iter().flat_map(|s| s.to_le_bytes()).collect();
                    vec![
                        memory_hash(&gba),
                        hash(1, &picture),
                        hash(1, &sound),
                        state_hash(&mut gba),
                    ]
                };
                for h in hashes {
                    writer.write_all(&h.to_le_bytes()).map_err(|e| e.to_string())?;
                }
            }
            writer.flush().map_err(|e| e.to_string())?;
            println!("{} frames", opts.frames);
        }
        "reload" => {
            let checked = reload(opts, &make)?;
            println!("{checked} frames after loading were the same");
        }
        _ => {
            for frame in 0..opts.frames {
                gba.run_frame(held(opts, frame));
                if opts.at.contains(&(frame + 1))
                    || (opts.at.is_empty() && frame + 1 == opts.frames)
                {
                    let path = PathBuf::from(format!("{}-{}.ppm", opts.out.display(), frame + 1));
                    write_ppm(&path, gba.frame())
                        .map_err(|e| format!("{}: {e}", path.display()))?;
                }
            }
        }
    }
    Ok(())
}

fn reload(opts: &Options, make: &dyn Fn() -> Gba) -> Result<u32, String> {
    let period = (opts.frames / 4).clamp(1, 500);
    let (mut old, mut other) = (make(), make());
    let (mut frame, mut checked, mut point) = (0, 0, 0);
    while frame < opts.frames {
        old.run_frame(held(opts, frame));
        frame += 1;
        if frame % period != 0 || frame == opts.frames {
            continue;
        }
        let state = old.save_state();
        point += 1;
        let mut loaded = if point % 2 == 0 {
            for f in frame..(frame + 90).min(opts.frames) {
                other.run_frame(held(opts, f));
            }
            other
        } else {
            make()
        };
        loaded.load_state(&state).map_err(|e| format!("state at frame {frame}: {e}"))?;
        if loaded.save_state() != state {
            return Err(format!("state at frame {frame} changed after reload"));
        }
        for f in frame..(frame + 60).min(opts.frames) {
            old.run_frame(held(opts, f));
            loaded.run_frame(held(opts, f));
            let same_frame = old.frame() == loaded.frame();
            let same_samples = old.samples() == loaded.samples();
            let same_mem = memory_hash(&old) == memory_hash(&loaded);
            let same_state = state_hash(&mut old) == state_hash(&mut loaded);
            if !(same_frame && same_samples && same_mem && same_state) {
                return Err(format!(
                    "frame {f} differs after loading state from frame {frame} (frame={same_frame}, samples={same_samples}, mem={same_mem}, state={same_state})"
                ));
            }
            checked += 1;
        }
        frame = (frame + 60).min(opts.frames);
        if old.save_state() != loaded.save_state() {
            return Err(format!("whole state differs at frame {frame}"));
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
    if !matches!(command.as_str(), "run" | "verify" | "core" | "shot" | "reload") {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    match options(&args[2..]).and_then(|opts| run(command, Path::new(game), &opts)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("gbaemu-dev: {error}");
            if error.starts_with("refused") { ExitCode::from(3) } else { ExitCode::FAILURE }
        }
    }
}
