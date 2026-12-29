//! Warm original-data unit-source loading benchmark, no game ticks.
//! cargo run --offline --locked --release --example bench_units_loading -- <installation>
use hoi4_data_engine::units::UnitsDataset;
use std::{hint::black_box, path::PathBuf, time::Instant};

fn main() {
    let mut args = std::env::args_os().skip(1);
    let root = PathBuf::from(args.next().expect("installation"));
    assert!(args.next().is_none());
    let reference = UnitsDataset::load(&root).expect("warm serial");
    let variants = [1, 2, 4, 6];
    let mut times = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    for round in 0..5 {
        for pos in 0..variants.len() {
            let i = if round % 2 == 0 {
                pos
            } else {
                variants.len() - 1 - pos
            };
            let worker = variants[i];
            let start = Instant::now();
            let loaded = if worker == 1 {
                UnitsDataset::load(black_box(&root))
            } else {
                UnitsDataset::load_with_workers(black_box(&root), worker)
            }
            .unwrap();
            let ms = start.elapsed().as_secs_f64() * 1000.0;
            assert_eq!(loaded, reference);
            println!("round {} workers={worker}: {ms:.3}ms", round + 1);
            times[i].push(ms);
        }
    }
    println!(
        "history={} definition={} diagnostics={}",
        reference.history_attempted,
        reference.definitions_attempted,
        reference.diagnostics.len()
    );
    for t in &mut times {
        t.sort_by(f64::total_cmp);
    }
    let baseline = times[0][2];
    for (workers, t) in variants.into_iter().zip(times) {
        println!(
            "median workers={workers} {:.3} ms, ratio {:.3}x",
            t[2],
            baseline / t[2]
        );
    }
    println!(
        "Full AST, declarations, source paths, and ordered diagnostic equality; timed discovery/read/parse/merge only. Warm local files. No gameplay speed inference."
    );
}
