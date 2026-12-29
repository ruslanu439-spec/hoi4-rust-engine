//! Compare stage16 token-only projection against complete immutable physical
//! template-layout cache on exact original 1936 explicitly selected OOBs.
//! cargo run --offline --locked --release --example bench_template_layout -- <installation>
//! No campaign, game tick, deployment or inferred equipment behavior.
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
type Report<'a> = Result<DivisionTemplateRequirements<'a>, TemplateProjectionError>;
fn exact(actual: &[Report<'_>], expected: &[Report<'_>]) {
    assert_eq!(actual, expected);
    for (a, b) in actual.iter().zip(expected) {
        if let (Ok(a), Ok(b)) = (a, b) {
            assert!(std::ptr::eq(a.template_path, b.template_path));
            for (slot, baseline) in a.slots.iter().zip(&b.slots) {
                if let (Some(x), Some(y)) = (slot.definition, baseline.definition) {
                    assert!(std::ptr::eq(x.file_path, y.file_path));
                    assert!(std::ptr::eq(x.declaration_path, y.declaration_path));
                }
            }
        }
    }
}

fn main() {
    let mut args = std::env::args_os().skip(1);
    let Some(root) = args.next() else {
        eprintln!("Usage: cargo run --release --example bench_template_layout -- <installation>");
        std::process::exit(2);
    };
    if args.next().is_some() {
        std::process::exit(2);
    }
    let root = PathBuf::from(root);
    let countries = CountryDataset::load(&root, Date(1936, 1, 1)).expect("country history");
    let units = UnitsDataset::load(&root).expect("unit dataset");
    let map = WorldMap::load(&root).expect("world map");
    let mut placements = Vec::new();
    let (mut selected, mut resolved, mut unresolved) = (0, 0, 0);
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
    assert!(!placements.is_empty());
    let expected: Vec<_> = placements
        .iter()
        .map(|p| units.project_template_requirements(p))
        .collect();
    let mut initial = units.template_requirement_projector();
    let initial_reports: Vec<_> = placements.iter().map(|p| initial.project(p)).collect();
    exact(&initial_reports, &expected);
    let tokens = initial.cached_definition_count();
    let layouts = initial.cached_layout_count();
    drop(initial_reports);
    drop(initial);
    let (mut token_times, mut layout_times) = (Vec::new(), Vec::new());
    for round in 0..ROUNDS {
        let token = || {
            let start = Instant::now();
            let mut projector = TemplateRequirementProjector::token_only(&units);
            let result: Vec<_> = black_box(&placements)
                .iter()
                .map(|p| projector.project(p))
                .collect();
            let elapsed = start.elapsed();
            exact(&result, &expected);
            assert_eq!(projector.cached_definition_count(), tokens);
            assert_eq!(projector.cached_layout_count(), 0);
            elapsed
        };
        let cached = || {
            let start = Instant::now();
            let mut projector = units.template_requirement_projector();
            let result: Vec<_> = black_box(&placements)
                .iter()
                .map(|p| projector.project(p))
                .collect();
            let elapsed = start.elapsed();
            exact(&result, &expected);
            assert_eq!(projector.cached_definition_count(), tokens);
            assert_eq!(projector.cached_layout_count(), layouts);
            elapsed
        };
        let (a, b) = if round % 2 == 0 {
            (token(), cached())
        } else {
            let b = cached();
            (token(), b)
        };
        println!(
            "round {} token-only={:.3} ms layout-cache={:.3} ms",
            round + 1,
            millis(a),
            millis(b)
        );
        token_times.push(a);
        layout_times.push(b);
    }
    token_times.sort_unstable();
    layout_times.sort_unstable();
    let old = millis(token_times[ROUNDS / 2]);
    let new = millis(layout_times[ROUNDS / 2]);
    let complete = expected
        .iter()
        .filter(|r| {
            r.as_ref()
                .is_ok_and(|r| r.declared_manpower.is_some() && r.declared_need.is_some())
        })
        .count();
    println!(
        "original explicit choices={selected}, resolved sources={resolved}, placements={}, unresolved placement records={unresolved}, complete totals={complete}, distinct tokens={tokens}, distinct cached physical templates={layouts}",
        placements.len()
    );
    println!(
        "exact full report and provenance pointer parity across {} comparisons",
        placements.len() * (ROUNDS * 2 + 1)
    );
    println!(
        "median token-only={old:.3} ms, layout-cache={new:.3} ms, speedup={:.3}x",
        old / new
    );
    println!(
        "Projection only incl cold cache setup and result materialization; loading/discovery/placement projection, parity and destruction excluded. No gameplay speed claim."
    );
}
