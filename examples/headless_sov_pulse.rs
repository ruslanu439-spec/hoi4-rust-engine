use hoi4_data_engine::{
    effects::RuntimeFacts,
    on_actions::{Period, PulseCatalog, PulseRunner, PulseScope, Schedule, Selection},
    runtime::RuntimeWorld,
    scheduler::{CivilCalendar, DateLabel, GameHour, LeapPolicy},
    scripted_effects::{ExpansionLimits, ScriptedEffectCatalog},
    scripted_triggers::ScriptedTriggerCatalog,
    triggers::{CountryFlagAgeObservation, Scope},
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};
fn main() {
    let mut args = std::env::args_os().skip(1);
    let Some(path) = args.next() else {
        eprintln!("Usage: cargo run --release --example headless_sov_pulse -- <installation>");
        std::process::exit(2);
    };
    if args.next().is_some() {
        std::process::exit(2);
    }
    let root = PathBuf::from(path);
    let source = Path::new("common/on_actions/07_nsb_on_actions.txt");
    let mut p = PulseCatalog::default();
    p.add_text(
        source,
        &std::fs::read_to_string(root.join(source)).expect("original selected source"),
    )
    .expect("parse");
    let rows: Vec<_> = p
        .declarations()
        .iter()
        .enumerate()
        .filter(|(_, d)| d.hook.period == Period::Daily && d.hook.tag.as_deref() == Some("SOV"))
        .map(|(i, _)| i)
        .collect();
    assert_eq!(rows.len(), 1);
    let id = rows[0];
    let mut world = RuntimeWorld::default();
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::Country;
    f.triggers.country.tag = Some("SOV".into());
    f.triggers.country.original_tag = Some("SOV".into());
    f.triggers.country.ai_controlled = Some(true);
    f.triggers
        .country
        .flags
        .insert("SOV_last_purge_flag".into(), true);
    f.triggers
        .country
        .flags
        .insert("SOV_civil_war_triggered_flag".into(), false);
    f.triggers.country.flag_ages.insert(
        "SOV_last_purge_flag".into(),
        CountryFlagAgeObservation {
            as_of: DateLabel::new(1936, 1, 2),
            days_since_set: 16,
        },
    );
    for (name, value) in [
        ("SOV_paranoia", 50.),
        ("SOV_paranoia_lower_threshold", 25.),
        ("SOV_paranoia_higher_threshold", 75.),
        ("SOV_paranoia_weekly_bucket", 10.),
        ("SOV_medium_paranoia_days", 2.),
        ("SOV_high_paranoia_days", 7.),
    ] {
        f.variables.insert(name.into(), value);
    }
    world.countries.insert("SOV".into(), f);
    world
        .global_flags
        .insert("SOV_soviet_civil_war".into(), false);
    world
        .global_flags
        .insert("SOV_soviet_civil_war_over".into(), false);
    let effects = ScriptedEffectCatalog::load_original(&root).expect("effect catalog");
    let triggers = ScriptedTriggerCatalog::load_original(&root).expect("trigger catalog");
    let selected: BTreeMap<_, _> = [
        "SOV_paranoia_is_medium_level",
        "SOV_paranoia_is_high_level",
        "SOV_is_opposition",
        "SOV_soviet_civil_war_not_started",
        "SOV_is_left_opposition",
        "SOV_is_right_opposition",
        "SOV_is_exiles",
    ]
    .into_iter()
    .map(|name| {
        (
            name.to_owned(),
            PathBuf::from("common/scripted_triggers/SOV_scripted_triggers.txt"),
        )
    })
    .collect();
    let cal = CivilCalendar::new(DateLabel::new(1936, 1, 1), LeapPolicy::Gregorian).unwrap();
    let mut runner = PulseRunner::new_with_calendar(
        world,
        &p,
        vec![Selection {
            declaration: id,
            scope: PulseScope::Country("SOV".into()),
            schedule: Schedule::Once(GameHour(24)),
        }],
        cal,
    )
    .expect("explicit selected occurrence");
    runner
        .prepare_scripted_effects_and_triggers(
            &effects,
            &BTreeMap::new(),
            &triggers,
            &selected,
            ExpansionLimits::default(),
        )
        .expect("explicit selected bindings");
    let result = runner
        .advance_budgeted(GameHour(24), 1)
        .expect("isolated original SOV pulse");
    assert_eq!(result.receipts.len(), 1);
    assert_eq!(result.receipts[0].applied, 2);
    let f = &runner.world().countries["SOV"];
    assert_eq!(f.variables["SOV_paranoia_weekly_bucket"], 60.);
    assert_eq!(f.variables["SOV_medium_paranoia_days"], 3.);
    assert_eq!(f.variables["SOV_high_paranoia_days"], 7.);
    assert!(f.triggers.observed_date.is_none());
    println!(
        "Actual selected stock on_daily_SOV, synthetic explicit observations: date Jan2 1936 with flag age16."
    );
    println!(
        "Two primitive effects: bucket10→60; medium2→3; high7 remains. No random branch was selected."
    );
    println!(
        "No automatic flag aging/expiration, AI decision, original hook dispatch, or campaign equivalence inferred."
    );
}
