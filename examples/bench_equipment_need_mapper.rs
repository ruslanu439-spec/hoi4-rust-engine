//! Repeated exact-equipment mapping on eligible original 1936 OOB templates.
//! cargo run --offline --locked --release --example bench_equipment_need_mapper -- <installation>
//! A fixed, illustrative caller choice divides each eligible declared infantry
//! category need between two explicitly named variants. No availability, game
//! choice, deployment, stockpile, producer selection or rate is inferred.
use hoi4_data_engine::{
    WorldMap, country::CountryDataset, history::Date, production::Catalog, units::*,
};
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
            "Usage: cargo run --release --example bench_equipment_need_mapper -- <installation>"
        );
        std::process::exit(2)
    };
    if args.next().is_some() {
        std::process::exit(2)
    }
    let root = PathBuf::from(root);
    let countries = CountryDataset::load(&root, Date(1936, 1, 1)).expect("country history");
    let units = UnitsDataset::load(&root).expect("unit declarations");
    let map = WorldMap::load(&root).expect("world map");
    let catalog = Catalog::load(&root).expect("equipment catalog");
    let mut placements = Vec::new();
    let (mut selected, mut resolved, mut unresolved) = (0usize, 0usize, 0usize);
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
            let projection = oob.project_division_placements_on_map(&map);
            unresolved += projection.unresolved().len();
            placements.extend(projection.placements().iter().copied());
        }
    }
    let mut projector = units.template_requirement_projector();
    let (mut projection_error, mut incomplete, mut other_needs, mut insufficient) =
        (0usize, 0usize, 0usize, 0usize);
    let mut jobs = Vec::new();
    for placement in &placements {
        let Ok(requirements) = projector.project(placement) else {
            projection_error += 1;
            continue;
        };
        let (Some(_), Some(needs)) = (
            requirements.declared_manpower,
            requirements.declared_need.as_ref(),
        ) else {
            incomplete += 1;
            continue;
        };
        let Some(&n) = needs.get("infantry_equipment").filter(|_| needs.len() == 1) else {
            other_needs += 1;
            continue;
        };
        // Illustrative caller-selected exact variant mix; never a gameplay
        // distribution or automatic equipment selection. Both rows positive.
        if n < 2 {
            insufficient += 1;
            continue;
        }
        let rows = [
            EquipmentNeedSelection {
                need_key: "infantry_equipment",
                equipment_id: "infantry_equipment_0",
                quantity: n / 2,
            },
            EquipmentNeedSelection {
                need_key: "infantry_equipment",
                equipment_id: "infantry_equipment_1",
                quantity: n - n / 2,
            },
        ];
        jobs.push((requirements, rows));
    }
    assert!(!jobs.is_empty());
    assert_eq!(
        placements.len(),
        jobs.len() + projection_error + incomplete + other_needs + insufficient
    );
    // Warmup and full witness parity outside timings. Keep all Result values,
    // including any mapping error, rather than silently dropping failures.
    let expected: Vec<_> = jobs
        .iter()
        .map(|(req, rows)| req.map_exact_equipment_needs(&catalog, rows))
        .collect();
    let mut mapper = EquipmentNeedMapper::new(&catalog);
    let initial: Vec<_> = jobs
        .iter()
        .map(|(req, rows)| mapper.map(req, rows))
        .collect();
    assert_eq!(expected, initial);
    let source_count = mapper.cached_source_count();
    drop(initial);
    drop(mapper);
    let mut standalone = Vec::new();
    let mut shared = Vec::new();
    for r in 0..ROUNDS {
        let fresh = || {
            let start = Instant::now();
            let observed: Vec<_> = black_box(&jobs)
                .iter()
                .map(|(req, rows)| req.map_exact_equipment_needs(&catalog, rows))
                .collect();
            let elapsed = start.elapsed();
            assert_eq!(observed, expected);
            elapsed
        };
        let cached = || {
            let start = Instant::now();
            // Include the complete fresh shared mapper/index setup in the
            // timed path; no cache is reused across rounds.
            let mut mapper = EquipmentNeedMapper::new(&catalog);
            let observed: Vec<_> = black_box(&jobs)
                .iter()
                .map(|(req, rows)| mapper.map(req, rows))
                .collect();
            let elapsed = start.elapsed();
            assert_eq!(mapper.cached_source_count(), source_count);
            assert_eq!(observed, expected);
            elapsed
        };
        let (a, b) = if r % 2 == 0 {
            let a = fresh();
            let b = cached();
            (a, b)
        } else {
            let b = cached();
            let a = fresh();
            (a, b)
        };
        println!(
            "round {} standalone={:.3} ms shared incl setup={:.3} ms",
            r + 1,
            ms(a),
            ms(b)
        );
        standalone.push(a);
        shared.push(b);
    }
    standalone.sort_unstable();
    shared.sort_unstable();
    let a = ms(standalone[ROUNDS / 2]);
    let b = ms(shared[ROUNDS / 2]);
    let accepted = expected.iter().filter(|x| x.is_ok()).count();
    let mapped_quantity: u64 = expected
        .iter()
        .filter_map(|x| x.as_ref().ok())
        .flat_map(|x| x.exact_need().values())
        .copied()
        .sum();
    println!(
        "original 1936 explicit OOB choices={selected} resolved sources={resolved} unresolved direct placements={unresolved}"
    );
    println!(
        "eligible={} excluded={} of {} resolved placements: projection errors={projection_error}, incomplete totals={incomplete}, other/empty needs={other_needs}, quantity below two={insufficient}",
        jobs.len(),
        placements.len() - jobs.len(),
        placements.len()
    );
    println!(
        "fixed synthetic caller split variant0=floor(n/2), variant1=remainder; accepted={accepted}, errors={}, sum of mapped quantities across benchmark reports (not stock)={mapped_quantity}, shared cached source results={source_count}",
        jobs.len() - accepted
    );
    println!(
        "full result/quantity/source row/error parity: {} comparisons (outside timing)",
        jobs.len() * (ROUNDS * 2 + 1)
    );
    println!(
        "median standalone={a:.3} ms shared incl setup={b:.3} ms speedup={:.3}x",
        a / b
    );
    println!(
        "Includes mapper/index setup and result materialization; excludes discovery, loading, template projection, caller choices, parity checks and destruction. No game speed or availability claim."
    );
}
fn ms(t: Duration) -> f64 {
    t.as_secs_f64() * 1000.0
}
