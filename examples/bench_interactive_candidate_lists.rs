//! Original bounded interactive focus/event list latency, no engine ticks.
//! cargo run --offline --locked --release --example bench_interactive_candidate_lists -- <installation>
use hoi4_data_engine::{
    events::Catalog,
    history::Date,
    interactive::OriginalMapSession,
    scheduler::{CivilCalendar, DateLabel, GameHour, LeapPolicy},
};
use std::{hint::black_box, path::PathBuf, time::Instant};

const TAGS: [&str; 8] = ["ARG", "FIN", "GER", "ENG", "FRA", "USA", "SOV", "CHI"];
const MISS: &str = "zz_zz_zz_no_exact_original_candidate_zz";
const ROUNDS: usize = 5;

fn median(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}
fn main() {
    let mut args = std::env::args_os().skip(1);
    let root = PathBuf::from(args.next().expect("installation"));
    assert!(args.next().is_none());
    let date = Date(1936, 1, 1);
    let calendar = CivilCalendar::new(DateLabel::new(1936, 1, 1), LeapPolicy::Gregorian).unwrap();
    let mut session = OriginalMapSession::load(&root, date, calendar).expect("map");
    let catalog = Catalog::load(&root).expect("focus/event catalog");
    println!(
        "focus IDs={} event IDs={} event call rows={}",
        catalog.focuses.len(),
        catalog.events.len(),
        catalog.event_calls.len()
    );
    let mut baseline_focus = Vec::new();
    for tag in TAGS {
        session.select_country(tag).unwrap();
        for query in ["", tag, MISS] {
            baseline_focus.push(
                session
                    .list_focus_candidates(&catalog, query, 128)
                    .expect("bounded focus list"),
            );
        }
    }
    assert!(baseline_focus.iter().any(|rows| !rows.is_empty()));
    assert!(baseline_focus.iter().skip(2).step_by(3).all(Vec::is_empty));
    let mut focus_batches = Vec::new();
    let mut focus_pages: [Vec<f64>; 3] = Default::default();
    for round in 0..ROUNDS {
        let mut batch = 0.0;
        for pos in 0..TAGS.len() {
            let i = if round % 2 == 0 {
                pos
            } else {
                TAGS.len() - 1 - pos
            };
            let tag = TAGS[i];
            session.select_country(tag).unwrap();
            for j in 0..3 {
                let query = ["", tag, MISS][j];
                let t = Instant::now();
                let rows = session
                    .list_focus_candidates(black_box(&catalog), black_box(query), 128)
                    .unwrap();
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                batch += ms;
                focus_pages[j].push(ms);
                assert_eq!(rows, baseline_focus[i * 3 + j]);
            }
        }
        focus_batches.push(batch);
        println!("focus round {} 24 queries {batch:.3}ms", round + 1);
    }
    println!(
        "focus median 24-query batch {:.3}ms, per-page prefix {:.4}ms, substring {:.4}ms, miss {:.4}ms; entries={}",
        median(&mut focus_batches),
        median(&mut focus_pages[0]),
        median(&mut focus_pages[1]),
        median(&mut focus_pages[2]),
        baseline_focus.iter().map(Vec::len).sum::<usize>()
    );
    benchmark_events(&mut session, &catalog);
}

fn benchmark_events(session: &mut OriginalMapSession, catalog: &Catalog) {
    // Match actual literal namespaces; the candidate list independently rejects
    // invalid scopes, dynamic/random delays, duplicate targets and malformed calls.
    let queries = [
        ("DEN", "denmark_resistance_event.2"),
        ("FIN", "finland"),
        ("GER", "germany"),
        ("ENG", "britain"),
        ("FRA", "france"),
        ("USA", "usa"),
        ("SOV", "soviet"),
        ("CHI", "china."),
    ];
    let mut baseline = Vec::new();
    for (tag, query) in queries {
        session.select_country(tag).unwrap();
        for q in [query, MISS] {
            baseline.push(session.list_event_candidates(catalog, q, GameHour(0), 128));
        }
    }
    let mut batches = Vec::new();
    let mut pages: [Vec<f64>; 2] = Default::default();
    for round in 0..ROUNDS {
        let mut batch = 0.0;
        for pos in 0..queries.len() {
            let i = if round % 2 == 0 {
                pos
            } else {
                queries.len() - 1 - pos
            };
            let (tag, query) = queries[i];
            session.select_country(tag).unwrap();
            for j in 0..2 {
                let q = [query, MISS][j];
                let t = Instant::now();
                let found = session.list_event_candidates(
                    black_box(catalog),
                    black_box(q),
                    GameHour(0),
                    128,
                );
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                batch += ms;
                pages[j].push(ms);
                assert_eq!(found, baseline[i * 2 + j]);
            }
        }
        println!("event round {} 16 queries {batch:.3}ms", round + 1);
        batches.push(batch);
    }
    let count = baseline
        .iter()
        .filter_map(|r| r.as_ref().ok())
        .map(|p| p.candidates.len())
        .sum::<usize>();
    assert!(
        count > 0,
        "choose a real original literal query with candidates"
    );
    let valid = baseline.iter().filter(|r| r.is_ok()).count();
    println!(
        "event median 16-query batch {:.3}ms, per-page prefix {:.4}ms, miss {:.4}ms; valid pages={valid}, candidate rows={count}",
        median(&mut batches),
        median(&mut pages[0]),
        median(&mut pages[1])
    );
    println!(
        "Exact ordered report including focus source witness, event source coordinates/bounds and invalid outcomes checked outside timing on every page. Excludes load, selections, parity, destruction, HTTP/JSON. No game speed inference."
    );
}
