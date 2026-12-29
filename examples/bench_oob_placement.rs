//! Original-data OOB placement projection: old province-set materialization
//! versus membership in the already-loaded map. Run:
//! cargo run --release --offline --locked --example bench_oob_placement -- <installation>
//! Reads only explicitly selected stock OOB sources. Not a gameplay benchmark.
use hoi4_data_engine::{WorldMap, country::CountryDataset, history::Date, units::*};
use std::{
    hint::black_box,
    path::PathBuf,
    time::{Duration, Instant},
};

const ROUNDS: usize = 5;
fn millis(value: Duration) -> f64 {
    value.as_secs_f64() * 1000.0
}

fn main() {
    let mut args = std::env::args_os().skip(1);
    let Some(root) = args.next() else {
        eprintln!("Usage: cargo run --release --example bench_oob_placement -- <installation>");
        std::process::exit(2);
    };
    if args.next().is_some() {
        std::process::exit(2);
    }
    let root = PathBuf::from(root);
    let countries = CountryDataset::load(&root, Date(1936, 1, 1)).expect("country history");
    let units = UnitsDataset::load(&root).expect("unit source dataset");
    let map = WorldMap::load(&root).expect("world map");
    let mut oobs = Vec::new();
    let mut selected = 0;
    for (tag, snapshot) in &countries.snapshots {
        for command in OobCommand::ALL {
            let Some(key) = snapshot.explicit.get(command.key()) else {
                continue;
            };
            selected += 1;
            if let OobResolution::Projected(oob) =
                units.project_country_oob(&countries, tag, command, key)
            {
                oobs.push(oob);
            }
        }
    }
    assert!(!oobs.is_empty());
    let reference: Vec<_> = oobs
        .iter()
        .map(|oob| oob.project_division_placements(map.provinces.keys().copied()))
        .collect();
    fn exact(actual: &[DivisionPlacementIndex<'_>], expected: &[DivisionPlacementIndex<'_>]) {
        assert_eq!(actual, expected);
        for (a, b) in actual.iter().zip(expected) {
            for (p, q) in a.placements().iter().zip(b.placements()) {
                assert!(std::ptr::eq(p.declaration(), q.declaration()));
                assert!(std::ptr::eq(p.template(), q.template()));
            }
            for (p, q) in a.unresolved().iter().zip(b.unresolved()) {
                assert!(std::ptr::eq(p.declaration, q.declaration));
            }
        }
    }
    let initial: Vec<_> = oobs
        .iter()
        .map(|oob| oob.project_division_placements_on_map(&map))
        .collect();
    exact(&initial, &reference);
    drop(initial);
    let (mut legacy_times, mut direct_times) = (Vec::new(), Vec::new());
    for round in 0..ROUNDS {
        let legacy = || {
            let start = Instant::now();
            let result: Vec<_> = black_box(&oobs)
                .iter()
                .map(|oob| {
                    oob.project_division_placements(black_box(&map).provinces.keys().copied())
                })
                .collect();
            let elapsed = start.elapsed();
            exact(&result, &reference);
            elapsed
        };
        let direct = || {
            let start = Instant::now();
            let result: Vec<_> = black_box(&oobs)
                .iter()
                .map(|oob| oob.project_division_placements_on_map(black_box(&map)))
                .collect();
            let elapsed = start.elapsed();
            exact(&result, &reference);
            elapsed
        };
        let (a, b) = if round % 2 == 0 {
            (legacy(), direct())
        } else {
            let b = direct();
            (legacy(), b)
        };
        println!(
            "round {} rebuilt province set={:.3} ms map-backed={:.3} ms",
            round + 1,
            millis(a),
            millis(b)
        );
        legacy_times.push(a);
        direct_times.push(b);
    }
    legacy_times.sort_unstable();
    direct_times.sort_unstable();
    let old = millis(legacy_times[ROUNDS / 2]);
    let new = millis(direct_times[ROUNDS / 2]);
    let placements: usize = reference.iter().map(|index| index.placements().len()).sum();
    let unresolved: usize = reference.iter().map(|index| index.unresolved().len()).sum();
    println!(
        "explicit choices={selected}, resolved sources={}, province keys={}, direct placements={placements}, unresolved records={unresolved}",
        oobs.len(),
        map.provinces.len()
    );
    println!(
        "exact whole index (source, placements, unresolved issues, by-province) and identity pointer parity across {} source comparisons",
        oobs.len() * (ROUNDS * 2 + 1)
    );
    println!(
        "median rebuilt-set={old:.3} ms, map-backed={new:.3} ms, speedup={:.3}x",
        old / new
    );
    println!(
        "Projection including membership setup/result materialization only; source loading/discovery, parity and result destruction excluded. No gameplay speed claim."
    );
}
