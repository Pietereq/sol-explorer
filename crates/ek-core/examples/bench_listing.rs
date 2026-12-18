//! Listing benchmark: creates N empty files in a temp folder and times `list_dir`.
//!
//! cargo run --release -p ek-core --example bench_listing [N] [batch]
//!
//! N defaults to 100 000, batch to 4096. Targets: first batch < 100 ms, full list < 1000 ms.

use std::fs::File;
use std::time::{Duration, Instant};

use ek_core::{list_dir, CancelToken, ListEvent};

const FIRST_TARGET: Duration = Duration::from_millis(100);
const TOTAL_TARGET: Duration = Duration::from_millis(1000);

fn main() {
    let mut args = std::env::args().skip(1);
    let n: usize = args.next().map(|a| a.parse().expect("N must be a number")).unwrap_or(100_000);
    let batch: usize = args.next().map(|a| a.parse().expect("batch must be a number")).unwrap_or(4096);

    let dir = tempfile::tempdir().expect("temp dir");
    println!("Tworzenie {n} plików w {} ...", dir.path().display());
    let t = Instant::now();
    for i in 0..n {
        File::create(dir.path().join(format!("plik_{i:07}.txt"))).expect("create file");
    }
    println!("utworzono w {} ms", t.elapsed().as_millis());

    let cancel = CancelToken::new();
    let mut first: Option<Duration> = None;
    let mut total: Option<(Duration, usize)> = None;
    let mut seen = 0usize;
    let start = Instant::now();
    list_dir(dir.path(), batch, &cancel, &mut |ev| match ev {
        ListEvent::Batch(entries) => {
            first.get_or_insert_with(|| start.elapsed());
            seen += entries.len();
        }
        ListEvent::Done { total: t } => total = Some((start.elapsed(), t)),
        ListEvent::Error(e) => panic!("list_dir error: {e}"),
        ListEvent::Notes(_) | ListEvent::Status(_) => {}
    });

    let (total_time, count) = total.expect("no Done event");
    let first = first.unwrap_or(total_time);
    assert_eq!(count, n, "Done.total");
    assert_eq!(seen, n, "entries in batches");

    let verdict = |d: Duration, target: Duration| if d <= target { "OK" } else { "ZA WOLNO" };
    println!(
        "pierwsza porcja: {:>8.2} ms  (cel < {} ms)  {}",
        first.as_secs_f64() * 1000.0,
        FIRST_TARGET.as_millis(),
        verdict(first, FIRST_TARGET)
    );
    println!(
        "cała lista:      {:>8.2} ms  (cel < {} ms)  {}  [{count} pozycji]",
        total_time.as_secs_f64() * 1000.0,
        TOTAL_TARGET.as_millis(),
        verdict(total_time, TOTAL_TARGET)
    );
    println!("usuwanie folderu tymczasowego ...");
}
