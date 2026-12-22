use std::hint::black_box;
use std::time::{Duration, Instant};

use termux_core::emulator::{BufferedOutput, NoopClient, TerminalEmulator};

const MIB: usize = 1024 * 1024;
const COLUMNS: usize = 120;
const ROWS: usize = 40;

struct Config {
    ascii_bytes: usize,
    sgr_bytes: usize,
    utf8_bytes: usize,
    redraw_frames: usize,
    iterations: usize,
}

impl Config {
    fn from_process() -> Self {
        let quick = std::env::args().any(|arg| arg == "--quick")
            || std::env::var_os("BENCH_QUICK").is_some_and(|value| value == "1");

        if quick {
            Self {
                ascii_bytes: MIB / 4,
                sgr_bytes: MIB / 8,
                utf8_bytes: MIB / 16,
                redraw_frames: 50,
                iterations: 1,
            }
        } else {
            Self {
                ascii_bytes: 16 * MIB,
                sgr_bytes: 8 * MIB,
                utf8_bytes: 4 * MIB,
                redraw_frames: 2_000,
                iterations: 3,
            }
        }
    }
}

enum Amount {
    Bytes(usize),
    Frames(usize),
}

struct Measurement {
    name: &'static str,
    amount: Amount,
    elapsed: Duration,
}

fn terminal() -> TerminalEmulator {
    TerminalEmulator::new(
        Box::new(BufferedOutput::default()),
        120,
        40,
        10,
        20,
        Some(2_000),
        Box::new(NoopClient),
    )
}

fn measure_bytes(name: &'static str, workload: &[u8], iterations: usize) -> Measurement {
    warm_up(workload);

    let mut elapsed = Duration::ZERO;
    for _ in 0..iterations {
        let mut emulator = terminal();
        let started = Instant::now();
        emulator.append(black_box(workload));
        elapsed += started.elapsed();
        black_box(emulator);
    }

    Measurement {
        name,
        amount: Amount::Bytes(workload.len() * iterations),
        elapsed,
    }
}

fn measure_frames(
    name: &'static str,
    workload: &[u8],
    frames: usize,
    iterations: usize,
) -> Measurement {
    warm_up(workload);

    let mut elapsed = Duration::ZERO;
    for _ in 0..iterations {
        let mut emulator = terminal();
        let started = Instant::now();
        emulator.append(black_box(workload));
        elapsed += started.elapsed();
        black_box(emulator);
    }

    Measurement {
        name,
        amount: Amount::Frames(frames * iterations),
        elapsed,
    }
}

fn warm_up(workload: &[u8]) {
    let mut emulator = terminal();
    emulator.append(black_box(workload));
    black_box(emulator);
}

fn repeated_to_size(pattern: &[u8], minimum_size: usize) -> Vec<u8> {
    let repetitions = minimum_size.div_ceil(pattern.len());
    let mut workload = Vec::with_capacity(repetitions * pattern.len());
    for _ in 0..repetitions {
        workload.extend_from_slice(pattern);
    }
    workload
}

fn ascii_workload(minimum_size: usize) -> Vec<u8> {
    const LINE: &[u8] =
        b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ-_=+[]{}<>/?abcdefghijklmnopqrstuvwxyz\r\n";
    debug_assert_eq!(LINE.len(), 102);
    repeated_to_size(LINE, minimum_size)
}

fn sgr_workload(minimum_size: usize) -> Vec<u8> {
    const SCREEN_FRAGMENT: &[u8] = concat!(
        "\x1b[1;1H\x1b[1;3;38;2;255;176;32mCPU  37.4%\x1b[0m  ",
        "\x1b[2;1H\x1b[38;2;80;200;120mMEM  2.1G/8.0G\x1b[0m  ",
        "\x1b[4;5H\x1b[1;38;2;86;156;214m/path/to/src/main.rs:128:42\x1b[0m  ",
        "\x1b[2C\x1b[3;38;2;198;120;221mTODO optimize redraw loop\x1b[0m\r\n"
    )
    .as_bytes();
    repeated_to_size(SCREEN_FRAGMENT, minimum_size)
}

fn utf8_workload(minimum_size: usize) -> Vec<u8> {
    const MIXED_LINE: &[u8] = concat!(
        "مَرْحَبًا بِكُمْ في Termux-RS — نتيجة البحث: ",
        "/home/user/المشاريع/طرفية/src/main.rs:42 ",
        "https://example.com/docs?q=لغة+عربية 🚀🧪✅\r\n"
    )
    .as_bytes();
    repeated_to_size(MIXED_LINE, minimum_size)
}

fn alternate_screen_workload(frames: usize) -> Vec<u8> {
    let row_size = 24 + COLUMNS;
    let mut workload = Vec::with_capacity(frames * ROWS * row_size);
    workload.extend_from_slice(b"\x1b[?1049h");

    for frame in 0..frames {
        workload.extend_from_slice(b"\x1b[H");
        for row in 0..ROWS {
            let red = (frame * 17 + row * 11) % 256;
            let green = (frame * 7 + row * 23) % 256;
            let blue = (frame * 29 + row * 3) % 256;
            workload.extend_from_slice(
                format!("\x1b[{};1H\x1b[38;2;{red};{green};{blue}m", row + 1).as_bytes(),
            );
            workload.extend(std::iter::repeat_n(b'A' + (row % 26) as u8, COLUMNS));
        }
    }

    workload.extend_from_slice(b"\x1b[0m\x1b[?1049l");
    workload
}

fn print_summary(measurements: &[Measurement]) {
    println!(
        "{:<22} {:>14} {:>8} {:>14} {:>16}",
        "workload", "total", "unit", "elapsed ms", "throughput"
    );
    println!("{}", "-".repeat(80));

    for measurement in measurements {
        let elapsed_seconds = measurement.elapsed.as_secs_f64();
        let elapsed_ms = elapsed_seconds * 1_000.0;
        match measurement.amount {
            Amount::Bytes(bytes) => {
                let mib_per_second = bytes as f64 / MIB as f64 / elapsed_seconds;
                println!(
                    "{:<22} {:>14} {:>8} {:>14.3} {:>12.2} MB/s",
                    measurement.name, bytes, "bytes", elapsed_ms, mib_per_second
                );
            }
            Amount::Frames(frames) => {
                let frames_per_second = frames as f64 / elapsed_seconds;
                println!(
                    "{:<22} {:>14} {:>8} {:>14.3} {:>8.2} frames/s",
                    measurement.name, frames, "frames", elapsed_ms, frames_per_second
                );
            }
        }
    }
}

fn main() {
    let config = Config::from_process();
    let ascii = ascii_workload(config.ascii_bytes);
    let sgr = sgr_workload(config.sgr_bytes);
    let utf8 = utf8_workload(config.utf8_bytes);
    let redraws = alternate_screen_workload(config.redraw_frames);

    let measurements = [
        measure_bytes("ascii_16mb", &ascii, config.iterations),
        measure_bytes("sgr_truecolor_8mb", &sgr, config.iterations),
        measure_bytes("utf8_arabic_4mb", &utf8, config.iterations),
        measure_frames(
            "alt_screen_redraws",
            &redraws,
            config.redraw_frames,
            config.iterations,
        ),
    ];

    print_summary(&measurements);
}
