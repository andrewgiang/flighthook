//! Runs a recording of a putting mat through the tracker and prints what it
//! saw: the bench for tuning the tracker on real pictures.
//!
//! ```sh
//! cargo run --release -p flighthook-putting --example replay -- putts.avi --fps 60
//! ```
//!
//! The recording is any file that holds the camera's JPEG frames one after
//! another: an MJPEG AVI (a flighthook replay clip, or
//! `ffmpeg -f v4l2 -input_format mjpeg -framerate 60 -i /dev/video0 -c copy putts.avi`)
//! or a raw `.mjpeg` stream. The frames are dated by `--fps`.

use std::process::ExitCode;

use flighthook_putting::{Aim, Event, Frame, Misread, Settings, Tracker};
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;

const USAGE: &str = "usage: replay <file> [--fps <n>] [--aim right|left|up|down] [--mirrored] \
     [--mm-per-px <n>] [--verbose]";
const MPH: f64 = 0.447_04;

struct Args {
    file: String,
    fps: f64,
    settings: Settings,
    verbose: bool,
}

fn args() -> Result<Args, String> {
    let mut args = Args {
        file: String::new(),
        fps: 30.0,
        settings: Settings::default(),
        verbose: false,
    };
    let mut words = std::env::args().skip(1);
    while let Some(word) = words.next() {
        let mut value = || words.next().ok_or(format!("{word} needs a value"));
        match word.as_str() {
            "--fps" => args.fps = value()?.parse().map_err(|e| format!("--fps: {e}"))?,
            "--mm-per-px" => {
                args.settings.mm_per_px =
                    Some(value()?.parse().map_err(|e| format!("--mm-per-px: {e}"))?);
            }
            "--aim" => {
                args.settings.aim = match value()?.as_str() {
                    "right" => Aim::RIGHT,
                    "left" => Aim::LEFT,
                    "up" => Aim::UP,
                    "down" => Aim::DOWN,
                    other => return Err(format!("--aim: {other}: right, left, up or down")),
                };
            }
            "--mirrored" => args.settings.mirrored = true,
            "--verbose" => args.verbose = true,
            flag if flag.starts_with("--") => return Err(format!("unknown option {flag}")),
            _ if args.file.is_empty() => args.file = word,
            _ => return Err("one file at a time".into()),
        }
    }
    if args.file.is_empty() || args.fps.is_nan() || args.fps <= 0.0 {
        return Err("a file and a frame rate above 0 are needed".into());
    }
    Ok(args)
}

/// The JPEG pictures in `bytes`, in order: each from its start marker to
/// the next end marker.
fn jpegs(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let start = at
            + bytes[at..]
                .windows(3)
                .position(|w| w == [0xFF, 0xD8, 0xFF])?;
        let end = start + bytes[start..].windows(2).position(|w| w == [0xFF, 0xD9])? + 2;
        at = end;
        Some(&bytes[start..end])
    })
}

fn main() -> ExitCode {
    let args = match args() {
        Ok(args) => args,
        Err(error) => {
            eprintln!("{error}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let bytes = match std::fs::read(&args.file) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("{}: {error}", args.file);
            return ExitCode::FAILURE;
        }
    };
    let mut tracker = Tracker::new(args.settings);
    let (mut frames, mut bad, mut seen, mut putts, mut misreads) = (0u64, 0u64, 0u64, 0u32, 0u32);
    for jpeg in jpegs(&bytes) {
        let mut decoder = JpegDecoder::new(ZCursor::new(jpeg));
        let (Ok(rgb), Some(info)) = (decoder.decode(), decoder.info()) else {
            bad += 1;
            continue;
        };
        let seconds = frames as f64 / args.fps;
        frames += 1;
        let (width, height) = (u32::from(info.width), u32::from(info.height));
        let Some(frame) = Frame::new((seconds * 1e9) as u64 + 1, width, height, &rgb) else {
            bad += 1;
            continue;
        };
        let event = tracker.step(&frame);
        let ball = tracker.ball();
        seen += u64::from(ball.is_some());
        if args.verbose {
            match ball {
                Some(b) => println!(
                    "{seconds:8.3}s  frame {frames:5}  ball ({:.1}, {:.1}) r {:.1}",
                    b.x, b.y, b.radius
                ),
                None => println!("{seconds:8.3}s  frame {frames:5}  no ball"),
            }
        }
        match event {
            None => {}
            Some(Event::Armed { ball, contrast }) => println!(
                "{seconds:8.3}s  armed     ball at ({:.0}, {:.0}), radius {:.1} px, contrast {contrast:.1}",
                ball.x, ball.y, ball.radius
            ),
            Some(Event::Disarmed) => println!("{seconds:8.3}s  disarmed"),
            Some(Event::Putt(putt)) => {
                putts += 1;
                println!(
                    "{seconds:8.3}s  PUTT      {:.2} mph, {:+.1} deg, struck at {:.3}s, {} frames, \
                     {:.2} mm/px, blur {:.2}",
                    putt.speed_mps / MPH,
                    putt.direction_deg,
                    putt.t_ns as f64 / 1e9,
                    putt.frames,
                    putt.mm_per_px,
                    putt.blur
                );
            }
            Some(Event::Misread(misread)) => {
                misreads += 1;
                let why = match misread {
                    Misread::TooFewFrames => "seen moving in fewer than two frames".to_owned(),
                    Misread::TooSlow(mps) => format!("too slow, {:.2} mph", mps / MPH),
                    Misread::TooFast(mps) => format!("too fast, {:.1} mph", mps / MPH),
                    Misread::OffLine(deg) => format!("off line, {deg:+.0} deg"),
                };
                println!("{seconds:8.3}s  misread   {why}");
            }
        }
    }
    println!(
        "{frames} frames at {} fps ({bad} unreadable), a ball in {seen}; {putts} putts, {misreads} misreads",
        args.fps
    );
    if frames == 0 {
        eprintln!("{}: no JPEG frames found", args.file);
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
