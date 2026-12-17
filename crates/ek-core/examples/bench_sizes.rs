//! Folder-size benchmark: computes the size of PATH with `SizeEngine` and times it.
//!
//! cargo run --release -p ek-core --example bench_sizes -- <PATH> [threads]
//!
//! threads defaults to the number of logical CPUs.

use std::path::PathBuf;
use std::time::Instant;

use ek_core::{Priority, SizeEngine, SizeState};

fn main() {
    let mut args = std::env::args_os().skip(1);
    let Some(path) = args.next().map(PathBuf::from) else {
        eprintln!("użycie: bench_sizes <ŚCIEŻKA> [wątki]");
        std::process::exit(2);
    };
    let threads: usize = args
        .next()
        .and_then(|a| a.to_str().and_then(|s| s.parse().ok()))
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(4, |n| n.get()));
    // The engine keys results by the exact path it was given.
    // `absolute` (not `canonicalize`) so Windows paths stay without the `\\?\` prefix.
    let path = std::path::absolute(&path).unwrap_or(path);
    if !path.is_dir() {
        eprintln!("to nie jest folder: {}", path.display());
        std::process::exit(2);
    }

    let engine = SizeEngine::new(threads);
    let rx = engine.subscribe();
    let start = Instant::now();
    engine.request(vec![path.clone()], Priority::Visible);

    let (bytes, partial) = loop {
        let (p, state) = rx.recv().expect("size engine stopped");
        if p != path {
            continue;
        }
        match state {
            SizeState::Done(b) => break (b, false),
            SizeState::Partial(b) => break (b, true),
            _ => {}
        }
    };
    let elapsed = start.elapsed();

    println!("ścieżka: {}", path.display());
    println!(
        "rozmiar: {}{} B ({:.2} GiB){}",
        if partial { "≥ " } else { "" },
        bytes,
        bytes as f64 / (1u64 << 30) as f64,
        if partial { "  [częściowy: brak dostępu do niektórych folderów]" } else { "" }
    );
    println!("czas:    {:.2} ms ({threads} wątków)", elapsed.as_secs_f64() * 1000.0);
}
