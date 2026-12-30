//! Original 1936 OOB marker request projection including source resolution,
//! marker report materialization and hit-pixel lookup. No HTTP/JSON or gameplay.
//! cargo run --offline --locked --release --example bench_static_oob_markers -- <installation>
use hoi4_data_engine::{
    country::CountryDataset,
    history::Date,
    interactive::OriginalMapSession,
    interactive_units::{StaticOobMarkerError, StaticOobMarkers, project_static_oob_markers},
    scheduler::{CivilCalendar, DateLabel, LeapPolicy},
    units::*,
};
use std::{hint::black_box, path::PathBuf, time::Instant};
type Query<'a> = (&'a str, OobCommand, &'a str);
type Report<'a> =
    Result<(StaticOobMarkers<'a>, Vec<Option<(usize, usize)>>), StaticOobMarkerError<'a>>;

fn batch<'a>(
    units: &'a UnitsDataset,
    countries: &'a CountryDataset,
    session: &OriginalMapSession,
    queries: &[Query<'_>],
    direct: bool,
) -> Vec<Report<'a>> {
    black_box(queries)
        .iter()
        .map(|(tag, command, key)| {
            let report = project_static_oob_markers(
                units,
                countries,
                session.map(),
                tag,
                *command,
                key,
                4096,
            )?;
            let points = report
                .rows
                .iter()
                .map(|row| {
                    if direct {
                        session.province_hit_pixel(row.province)
                    } else {
                        session.inspect_province(row.province).map(|p| p.hit_pixel)
                    }
                })
                .collect::<Result<Vec<_>, _>>()
                .expect("verified source province");
            Ok((report, points))
        })
        .collect()
}
fn main() {
    let mut args = std::env::args_os().skip(1);
    let root = PathBuf::from(args.next().expect("installation"));
    assert!(args.next().is_none());
    let date = Date(1936, 1, 1);
    let calendar = CivilCalendar::new(DateLabel::new(1936, 1, 1), LeapPolicy::Gregorian).unwrap();
    let session = OriginalMapSession::load(&root, date, calendar).expect("map session");
    let units = UnitsDataset::load_with_workers(&root, 6).unwrap();
    let countries = CountryDataset::load(&root, date).unwrap();
    let mut queries = Vec::new();
    for (tag, snapshot) in &countries.snapshots {
        for command in OobCommand::ALL {
            if let Some(key) = snapshot.explicit.get(command.key()) {
                queries.push((tag.as_str(), command, key.as_str()));
            }
        }
    }
    let reference = batch(&units, &countries, &session, &queries, false);
    let mut resolved = 0;
    let mut rows = 0;
    let mut pixel_count = 0;
    for (report, points) in reference.iter().filter_map(|r| r.as_ref().ok()) {
        resolved += 1;
        rows += report.rows.len();
        for (row, point) in report.rows.iter().zip(points) {
            if let Some((x, y)) = point {
                assert_eq!(session.inspect_pixel(*x, *y).unwrap().id, row.province);
                pixel_count += 1;
            }
        }
    }
    assert_eq!((queries.len(), resolved, rows), (101, 89, 640));
    assert_eq!(
        session.province_hit_pixel(u32::MAX),
        session.inspect_province(u32::MAX).map(|p| p.hit_pixel)
    );
    // Also cover every original province including rasterless definitions,
    // outside timing. The direct accessor must preserve None precisely.
    let mut rasterless = 0;
    for &id in session.map().provinces.keys() {
        let expected = session.inspect_province(id).unwrap().hit_pixel;
        assert_eq!(session.province_hit_pixel(id).unwrap(), expected);
        if expected.is_none() {
            rasterless += 1;
        }
    }
    println!(
        "full province coordinate parity: {} definitions, {rasterless} rasterless",
        session.map().provinces.len()
    );
    let (mut old, mut new) = (Vec::new(), Vec::new());
    for round in 0..5 {
        for direct in if round % 2 == 0 {
            [false, true]
        } else {
            [true, false]
        } {
            let start = Instant::now();
            let found = batch(&units, &countries, &session, &queries, direct);
            let ms = start.elapsed().as_secs_f64() * 1000.0;
            assert_eq!(found, reference);
            for (a, b) in found.iter().zip(&reference) {
                if let (Ok((a, _)), Ok((b, _))) = (a, b) {
                    for (r, s) in a.rows.iter().zip(&b.rows) {
                        assert!(
                            std::ptr::eq(r.declaration, s.declaration)
                                && std::ptr::eq(r.template, s.template)
                        );
                    }
                }
            }
            println!("round {} direct={direct}: {ms:.3}ms", round + 1);
            if direct { new.push(ms) } else { old.push(ms) }
        }
    }
    old.sort_by(f64::total_cmp);
    new.sort_by(f64::total_cmp);
    println!(
        "choices={} resolved={resolved} rows={rows} exact RGB clickbacks={pixel_count}",
        queries.len()
    );
    println!(
        "median full projection + coordinates: inspect={:.3}ms direct={:.3}ms ratio={:.3}x",
        old[2],
        new[2],
        old[2] / new[2]
    );
    println!(
        "Includes source resolution and report materialization on all choices; excludes load, query setup, parity, destruction, HTTP and JSON. No gameplay speed claim."
    );
}
