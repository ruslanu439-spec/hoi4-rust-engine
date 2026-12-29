//! Compare exact standalone vs shared immutable-source projection on all
//! explicitly selected original 1936 OOB sources that can be resolved.
//! cargo run --offline --locked --release --example bench_template_requirements -- <installation>
//! No inferred unit deployment, game tick or gameplay performance.
use hoi4_data_engine::{WorldMap, country::CountryDataset, history::Date, units::*};
use std::{
    hint::black_box,
    path::PathBuf,
    time::{Duration, Instant},
};

const ROUNDS: usize = 5;

fn main() {
    let mut args = std::env::args_os().skip(1);
    let Some(root) = args.next() else {
        eprintln!(
            "Usage: cargo run --release --example bench_template_requirements -- <installation>"
        );
        std::process::exit(2)
    };
    if args.next().is_some() {
        std::process::exit(2)
    }
    let root = PathBuf::from(root);
    let countries = CountryDataset::load(&root, Date(1936, 1, 1)).expect("country history");
    let units = UnitsDataset::load(&root).expect("unit definitions");
    let map = WorldMap::load(&root).expect("world map");
    let mut placements = Vec::new();
    let (mut selected, mut resolved, mut unresolved_placements) = (0usize, 0usize, 0usize);
    for (tag, snapshot) in &countries.snapshots {
        for command in OobCommand::ALL {
            let Some(key) = snapshot.explicit.get(command.key()) else {
                continue;
            };
            selected += 1;
            let OobResolution::Projected(oob) =
                units.project_country_oob(&countries, tag, command, key)
            else {
                continue;
            };
            resolved += 1;
            let projection = oob.project_division_placements(map.provinces.keys().copied());
            unresolved_placements += projection.unresolved().len();
            placements.extend(projection.placements().iter().copied());
        }
    }
    assert!(!placements.is_empty());
    // Setup and initial full projection parity intentionally outside measurement.
    let expected: Vec<_> = placements
        .iter()
        .map(|p| units.project_template_requirements(p))
        .collect();
    let mut shared = units.template_requirement_projector();
    let initial: Vec<_> = placements.iter().map(|p| shared.project(p)).collect();
    assert_eq!(expected, initial);
    let tokens = shared.cached_definition_count();
    drop(initial);
    drop(shared);
    let mut fresh_times = Vec::new();
    let mut cached_times = Vec::new();
    for iteration in 0..ROUNDS {
        let fresh = || {
            let start = Instant::now();
            let projected: Vec<_> = black_box(&placements)
                .iter()
                .map(|p| units.project_template_requirements(p))
                .collect();
            let elapsed = start.elapsed();
            assert_eq!(projected, expected);
            elapsed
        };
        let cached = || {
            let start = Instant::now();
            let mut projector = units.template_requirement_projector();
            let projected: Vec<_> = black_box(&placements)
                .iter()
                .map(|p| projector.project(p))
                .collect();
            let elapsed = start.elapsed();
            assert_eq!(projector.cached_definition_count(), tokens);
            assert_eq!(projected, expected);
            elapsed
        };
        let (a, b) = if iteration % 2 == 0 {
            let a = fresh();
            let b = cached();
            (a, b)
        } else {
            let b = cached();
            let a = fresh();
            (a, b)
        };
        println!(
            "round {} standalone={:.3} ms shared={:.3} ms",
            iteration + 1,
            millis(a),
            millis(b)
        );
        fresh_times.push(a);
        cached_times.push(b);
    }
    fresh_times.sort_unstable();
    cached_times.sort_unstable();
    let fresh = millis(fresh_times[ROUNDS / 2]);
    let shared = millis(cached_times[ROUNDS / 2]);
    let projected = expected.iter().filter(|x| x.is_ok()).count();
    let complete = expected
        .iter()
        .filter(|x| {
            x.as_ref()
                .is_ok_and(|p| p.declared_manpower.is_some() && p.declared_need.is_some())
        })
        .count();
    println!(
        "original 1936 explicit OOB choices={selected}, resolved sources={resolved}, unresolved direct placements={unresolved_placements}"
    );
    println!(
        "projection attempts={} success={projected} complete totals={complete} distinct subunit tokens={tokens}",
        placements.len()
    );
    println!(
        "exact full Result/slot/diagnostic/source parity across {} comparisons (outside measurement)",
        placements.len() * (ROUNDS * 2 + 1)
    );
    println!(
        "median standalone={fresh:.3} ms shared={shared:.3} ms speedup={:.3}x",
        fresh / shared
    );
    println!(
        "Projection only, including result materialization; source discovery, file loading, comparison and destruction excluded. No gameplay speed claim."
    );
}
fn millis(x: Duration) -> f64 {
    x.as_secs_f64() * 1000.0
}
