//! Exact original catalog lookup microbenchmark. No game speed claim.
//! cargo run --offline --locked --release --example bench_catalog_lookup -- <installation>
use hoi4_data_engine::production::{Catalog, CostField as F, CostLookup as C, Definition, Kind};
use std::{
    collections::BTreeSet,
    hint::black_box,
    path::PathBuf,
    time::{Duration, Instant},
};
const ROUNDS: usize = 5;
const PASSES: usize = 20;

fn same_candidates(a: &[&Definition], b: &[&Definition]) {
    assert_eq!(a.len(), b.len());
    assert!(a.iter().zip(b).all(|(a, b)| std::ptr::eq(*a, *b)));
}
fn same_cost(a: &C<'_>, b: &C<'_>) {
    match (a, b) {
        (C::MissingDefinition, C::MissingDefinition)
        | (C::InvalidSource, C::InvalidSource)
        | (C::MissingField, C::MissingField) => {}
        (C::AmbiguousDefinition { count: a }, C::AmbiguousDefinition { count: b })
        | (C::AmbiguousField { count: a }, C::AmbiguousField { count: b }) => assert_eq!(a, b),
        (C::NonLiteralField { raw: a }, C::NonLiteralField { raw: b }) => assert_eq!(a, b),
        (C::UnrepresentableLiteral { raw: a }, C::UnrepresentableLiteral { raw: b }) => {
            assert_eq!(a, b)
        }
        (C::Literal(a), C::Literal(b)) => {
            assert!(std::ptr::eq(a.definition, b.definition));
            assert_eq!(
                (
                    a.field,
                    a.source_path,
                    a.raw,
                    a.milli_units,
                    a.catalog_errors
                ),
                (
                    b.field,
                    b.source_path,
                    b.raw,
                    b.milli_units,
                    b.catalog_errors
                )
            );
        }
        (a, b) => panic!("different observations: {a:?} versus {b:?}"),
    }
}
fn ms(t: Duration) -> f64 {
    t.as_secs_f64() * 1000.0
}
fn median(mut times: Vec<Duration>) -> f64 {
    times.sort_unstable();
    ms(times[times.len() / 2])
}

fn main() {
    let mut args = std::env::args_os().skip(1);
    let Some(root) = args.next() else {
        eprintln!("Usage: cargo run --release --example bench_catalog_lookup -- <installation>");
        std::process::exit(2)
    };
    if args.next().is_some() {
        std::process::exit(2)
    }
    let c = Catalog::load(&PathBuf::from(root)).expect("original declarations");
    let keys: BTreeSet<_> = c
        .definitions
        .iter()
        .filter(|d| matches!(d.kind, Kind::Equipment | Kind::Building))
        .map(|d| (d.kind, d.id.as_str()))
        .collect();
    assert!(!keys.is_empty());
    let find_once: Vec<_> = keys.iter().copied().collect();
    let cost_once: Vec<_> = keys
        .iter()
        .flat_map(|&(kind, id)| match kind {
            Kind::Building => vec![(F::BuildingBase, id), (F::BuildingPerLevelExtra, id)],
            Kind::Equipment => vec![(F::EquipmentIc, id)],
            _ => unreachable!(),
        })
        .collect();
    let find_queries: Vec<_> = (0..PASSES)
        .flat_map(|_| find_once.iter().copied())
        .collect();
    let cost_queries: Vec<_> = (0..PASSES)
        .flat_map(|_| cost_once.iter().copied())
        .collect();
    // All setup, warmup and reference parity outside timings.
    let expected_find: Vec<_> = find_once
        .iter()
        .map(|&(kind, id)| c.find(kind, id))
        .collect();
    let expected_cost: Vec<_> = cost_once
        .iter()
        .map(|&(field, id)| c.declared_cost(field, id))
        .collect();
    let initial = c.lookup_index();
    for (&(kind, id), a) in find_once.iter().zip(&expected_find) {
        same_candidates(a, &initial.find(kind, id));
    }
    for (&(field, id), a) in cost_once.iter().zip(&expected_cost) {
        same_cost(a, &initial.declared_cost(field, id));
    }
    drop(initial);
    let (mut build, mut raw_find, mut index_find, mut raw_cost, mut index_cost) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for r in 0..ROUNDS {
        let start = Instant::now();
        let index = c.lookup_index();
        let b = start.elapsed();
        let measure_find = |indexed: bool| {
            let start = Instant::now();
            let result: Vec<_> = black_box(&find_queries)
                .iter()
                .map(|&(kind, id)| {
                    if indexed {
                        index.find(kind, id)
                    } else {
                        c.find(kind, id)
                    }
                })
                .collect();
            let elapsed = start.elapsed();
            assert_eq!(result.len(), find_queries.len());
            for (i, row) in result.iter().enumerate() {
                same_candidates(&expected_find[i % find_once.len()], row);
            }
            elapsed
        };
        let measure_cost = |indexed: bool| {
            let start = Instant::now();
            let result: Vec<_> = black_box(&cost_queries)
                .iter()
                .map(|&(field, id)| {
                    if indexed {
                        index.declared_cost(field, id)
                    } else {
                        c.declared_cost(field, id)
                    }
                })
                .collect();
            let elapsed = start.elapsed();
            assert_eq!(result.len(), cost_queries.len());
            for (i, row) in result.iter().enumerate() {
                same_cost(&expected_cost[i % cost_once.len()], row);
            }
            elapsed
        };
        let (f, i, k, j) = if r % 2 == 0 {
            let f = measure_find(false);
            let i = measure_find(true);
            let k = measure_cost(false);
            let j = measure_cost(true);
            (f, i, k, j)
        } else {
            let j = measure_cost(true);
            let k = measure_cost(false);
            let i = measure_find(true);
            let f = measure_find(false);
            (f, i, k, j)
        };
        println!(
            "round {} build={:.3} ms find raw/indexed={:.3}/{:.3} ms cost raw/indexed={:.3}/{:.3} ms",
            r + 1,
            ms(b),
            ms(f),
            ms(i),
            ms(k),
            ms(j)
        );
        build.push(b);
        raw_find.push(f);
        index_find.push(i);
        raw_cost.push(k);
        index_cost.push(j);
    }
    let (build, f, i, k, j) = (
        median(build),
        median(raw_find),
        median(index_find),
        median(raw_cost),
        median(index_cost),
    );
    println!(
        "catalog definitions={} diagnostics={} actual unique equipment/building IDs={} cost fields={} per pass",
        c.definitions.len(),
        c.errors.len(),
        find_once.len(),
        cost_once.len()
    );
    println!(
        "{} passes per round: {} find queries and {} raw-cost queries; {} full parity comparisons",
        PASSES,
        find_queries.len(),
        cost_queries.len(),
        find_once.len() + cost_once.len() + 2 * ROUNDS * (find_queries.len() + cost_queries.len())
    );
    println!(
        "median build={build:.3} ms; find {f:.3}->{i:.3} ms = {:.3}x; raw cost {k:.3}->{j:.3} ms = {:.3}x",
        f / i,
        k / j
    );
    println!(
        "Includes materialized same-shape lookup results and unchanged raw AST check. Excludes catalog load, query setup, parity comparisons, destruction, and index build from individual query timings. No actual gameplay performance inference."
    );
}
