//! Compare explicit eager actions with lazy periodic actions over installed country facts.
use hoi4_data_engine::{
    history::Date, runtime::RuntimeWorld, scheduler::GameHour, timeline::Timeline,
};
use std::{fmt::Write, path::PathBuf, time::Instant};

fn main() -> Result<(), String> {
    let root = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or("provide installation directory")?,
    );
    let days = std::env::args()
        .nth(2)
        .map(|s| s.parse::<u32>())
        .transpose()
        .map_err(|_| "invalid days")?
        .unwrap_or(365);
    if !(1..=3650).contains(&days) {
        return Err("days must be 1..3650".into());
    }
    let worlds = [
        RuntimeWorld::load(&root, Date(1936, 1, 1))?,
        RuntimeWorld::load(&root, Date(1936, 1, 1))?,
    ];
    let tags: Vec<_> = worlds[0].countries.keys().cloned().collect();
    let mut eager = String::new();
    let mut periodic = String::new();
    for tag in &tags {
        writeln!(eager, "0 {tag} set_variable={{rust_bench=0}}").unwrap();
        writeln!(periodic, "0 {tag} set_variable={{rust_bench=0}}").unwrap();
        writeln!(
            periodic,
            "every 24 24 {} {tag} add_to_variable={{rust_bench=1}}",
            days * 24
        )
        .unwrap();
    }
    for day in 1..=days {
        for tag in &tags {
            writeln!(eager, "{} {tag} add_to_variable={{rust_bench=1}}", day * 24).unwrap();
        }
    }
    let mut outcomes = Vec::new();
    for ((label, source), world) in [("eager", eager), ("periodic", periodic)]
        .into_iter()
        .zip(worlds)
    {
        let start = Instant::now();
        let mut t = Timeline::from_world(world, &source)?;
        let queued = t.pending();
        let parse_time = start.elapsed();
        let start = Instant::now();
        let applied = t.advance_to(GameHour(u64::from(days) * 24))?.len();
        let run_time = start.elapsed();
        if t.pending() != 0 {
            return Err("pending actions after end".into());
        }
        let result: Vec<_> = tags
            .iter()
            .map(|tag| {
                t.world().countries[tag]
                    .variables
                    .get("rust_bench")
                    .copied()
            })
            .collect();
        if result.iter().any(|x| *x != Some(f64::from(days))) {
            return Err("unexpected final variable".into());
        }
        println!(
            "{label}: countries={}, days={days}, initially_queued={queued}, applied={applied}, parse_ms={:.3}, run_ms={:.3}",
            tags.len(),
            parse_time.as_secs_f64() * 1000.0,
            run_time.as_secs_f64() * 1000.0
        );
        outcomes.push((applied, result));
    }
    if outcomes[0] != outcomes[1] {
        return Err("eager/periodic parity failed".into());
    }
    println!(
        "Exact parity of action totals and explicit per-country counter values; not gameplay tick performance."
    );
    Ok(())
}
