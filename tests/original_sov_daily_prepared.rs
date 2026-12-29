//! Read-only original selected SOV daily declaration. Only explicitly supplied
//! synthetic observations and a one-shot calendar occurrence; no RNG, age
//! progression, cross-scope routing, campaign continuation or auto dispatch.
use hoi4_data_engine::{
    effects::{HaltReason, RuntimeFacts},
    on_actions::{
        Period, PulseCatalog, PulseRunError, PulseRunIssue, PulseRunner, PulseScope, Schedule,
        Selection,
    },
    runtime::RuntimeWorld,
    scheduler::{CivilCalendar, DateLabel, GameHour, LeapPolicy},
    script,
    scripted_effects::{ExpansionLimits, ScriptedEffectCatalog},
    scripted_triggers::ScriptedTriggerCatalog,
    triggers::{CountryFlagAgeObservation, Scope},
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

const SOURCE: &str = "common/on_actions/07_nsb_on_actions.txt";
const TRIGGERS: &str = "common/scripted_triggers/SOV_scripted_triggers.txt";
const DECLARATION: usize = 18;
const FLAG: &str = "SOV_last_purge_flag";
const BUCKET: &str = "SOV_paranoia_weekly_bucket";
const MEDIUM: &str = "SOV_medium_paranoia_days";
const HIGH: &str = "SOV_high_paranoia_days";
fn assigned_block<'a>(entry: &'a script::Entry, expected_key: &str) -> &'a [script::Entry] {
    match entry {
        script::Entry::Assign {
            key,
            op,
            value: script::Value::Block(body),
        } if key == expected_key && op == "=" => body,
        _ => panic!("expected exact ordinary block: {expected_key}"),
    }
}

fn world(age: Option<u32>, paranoia: f64) -> RuntimeWorld {
    let mut world = RuntimeWorld::default();
    let mut facts = RuntimeFacts::default();
    facts.triggers.scope = Scope::Country;
    facts.triggers.country.tag = Some("SOV".into());
    facts.triggers.country.original_tag = Some("SOV".into());
    facts.triggers.country.ai_controlled = Some(true);
    facts.triggers.country.flags.insert(FLAG.into(), true);
    facts
        .triggers
        .country
        .flags
        .insert("SOV_civil_war_triggered_flag".into(), false);
    if let Some(days_since_set) = age {
        facts.triggers.country.flag_ages.insert(
            FLAG.into(),
            CountryFlagAgeObservation {
                as_of: DateLabel::new(1936, 1, 2),
                days_since_set,
            },
        );
    }
    for (key, value) in [
        ("SOV_paranoia", paranoia),
        ("SOV_paranoia_lower_threshold", 25.0),
        ("SOV_paranoia_higher_threshold", 75.0),
        (BUCKET, 10.0),
        (MEDIUM, 2.0),
        (HIGH, 7.0),
    ] {
        facts.variables.insert(key.into(), value);
    }
    world.countries.insert("SOV".into(), facts);
    for key in ["SOV_soviet_civil_war", "SOV_soviet_civil_war_over"] {
        world.global_flags.insert(key.into(), false);
    }
    world
}

#[test]
#[ignore = "requires installed original HOI4 (HOI4_DIR); explicitly synthetic observations only"]
fn complete_original_sov_daily_pulse_with_prepared_tooltips_and_explicit_flag_age() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let before_source = std::fs::read(root.join(SOURCE)).unwrap();
    let before_definitions = std::fs::read(root.join(TRIGGERS)).unwrap();
    let mut paths: Vec<_> = std::fs::read_dir(root.join("common/on_actions"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("txt")))
        .collect();
    paths.sort();
    let mut pulse = PulseCatalog::default();
    for path in paths {
        pulse
            .add_text(
                path.strip_prefix(&root).unwrap(),
                &std::fs::read_to_string(&path).unwrap(),
            )
            .unwrap();
    }
    assert_eq!(pulse.declarations().len(), 63);
    let declaration = &pulse.declarations()[DECLARATION];
    assert_eq!(declaration.source.path, Path::new(SOURCE));
    assert_eq!(declaration.source.wrapper, 0);
    assert_eq!(declaration.source.member, 10);
    assert_eq!(declaration.hook.period, Period::Daily);
    assert_eq!(declaration.hook.tag.as_deref(), Some("SOV"));
    assert_eq!(declaration.effect_members, vec![0]);
    assert!(declaration.verified_shape());
    // Independently parse the caller's installed file; do not copy stock
    // script text into the repository. Cross-check exact AST coordinates.
    let parsed = script::parse(std::str::from_utf8(&before_source).unwrap()).unwrap();
    let wrapper = assigned_block(&parsed[0], "on_actions");
    let hook = assigned_block(&wrapper[10], "on_daily_SOV");
    assert_eq!(hook.len(), 1);
    let expected = assigned_block(&hook[0], "effect");
    assert_eq!(pulse.effect_entries(DECLARATION, 0), Some(expected));
    assert_eq!(expected.len(), 3);
    let first = assigned_block(&expected[0], "if");
    assert_eq!(first.len(), 4);
    assert_eq!(assigned_block(&first[0], "limit").len(), 1);
    assert_eq!(assigned_block(&first[1], "add_to_variable").len(), 1);
    assert_eq!(assigned_block(&first[2], "if").len(), 2);
    assert_eq!(assigned_block(&first[3], "else_if").len(), 2);
    assert!(assigned_block(&expected[1], "else").is_empty());
    let random_branch = assigned_block(&expected[2], "IF");
    assert_eq!(random_branch.len(), 2);
    assert_eq!(assigned_block(&random_branch[0], "limit").len(), 4);
    assert_eq!(assigned_block(&random_branch[1], "random_list").len(), 2);

    let effects = ScriptedEffectCatalog::load_original(&root).unwrap();
    let triggers = ScriptedTriggerCatalog::load_original(&root).unwrap();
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
    .map(|name| (name.to_owned(), PathBuf::from(TRIGGERS)))
    .collect();
    let calendar = CivilCalendar::new(DateLabel::new(1936, 1, 1), LeapPolicy::Gregorian).unwrap();
    for (age, paranoia, expected_result) in [
        (Some(16), 50.0, Some((2, 60.0, 3.0, 7.0))),
        (Some(16), 80.0, Some((2, 90.0, 2.0, 8.0))),
        (Some(15), 50.0, Some((0, 10.0, 2.0, 7.0))),
        (None, 50.0, None),
    ] {
        let starting = world(age, paranoia);
        let before = starting.countries["SOV"].clone();
        let global_flags = starting.global_flags.clone();
        let mut runner = PulseRunner::new_with_calendar(
            starting,
            &pulse,
            vec![Selection {
                declaration: DECLARATION,
                scope: PulseScope::Country("SOV".into()),
                schedule: Schedule::Once(GameHour(24)),
            }],
            calendar.clone(),
        )
        .unwrap();
        runner
            .prepare_scripted_effects_and_triggers(
                &effects,
                &BTreeMap::new(),
                &triggers,
                &selected,
                ExpansionLimits::default(),
            )
            .unwrap();
        assert_eq!(runner.scripted_effect_usage().unwrap().calls, 7);
        let limits = runner.prepared_scripted_limits(DECLARATION, 0).unwrap();
        assert_eq!(limits.len(), 4);
        assert_eq!(
            limits
                .iter()
                .map(|p| p.invocations.len())
                .collect::<Vec<_>>(),
            vec![0, 1, 1, 5]
        );
        assert!(
            limits
                .iter()
                .flat_map(|p| &p.invocations)
                .all(|invocation| invocation.definition.path == Path::new(TRIGGERS))
        );
        // Three nested opposition calls were explicitly selected; the scopes
        // remain opaque and must not route to another country.
        let projected = runner.prepared_scripted_effect(DECLARATION, 0).unwrap();
        assert!(projected.invocations.is_empty());
        let result = runner.advance_budgeted(GameHour(24), 1);
        match expected_result {
            Some((applied, bucket, medium, high)) => {
                let batch = result.unwrap();
                assert_eq!(batch.receipts.len(), 1);
                assert_eq!(batch.receipts[0].occurrence.due, GameHour(24));
                assert_eq!(batch.receipts[0].applied, applied);
                assert_eq!(runner.pending_series(), 0);
                let facts = &runner.world().countries["SOV"];
                assert_eq!(
                    (
                        facts.variables[BUCKET],
                        facts.variables[MEDIUM],
                        facts.variables[HIGH]
                    ),
                    (bucket, medium, high)
                );
            }
            None => {
                let PulseRunError::Halted { failure, receipts } = result.unwrap_err() else {
                    panic!("expected halt");
                };
                assert!(receipts.is_empty());
                assert!(
                    matches!(failure.issue,PulseRunIssue::ScriptedHalt{reason:HaltReason::UnknownCondition,ref expanded_path,..} if expanded_path == &[0])
                );
                assert_eq!(runner.world().countries["SOV"].variables, before.variables);
                // A failed one-shot is removed from the pending queue but
                // retained as an explicit sticky failure, never replayed.
                let pending = runner.pending_series();
                assert_eq!(runner.failure(), Some(&failure));
                assert_eq!(
                    runner.advance_budgeted(GameHour(48), 1).unwrap_err(),
                    PulseRunError::Halted {
                        failure,
                        receipts: Vec::new()
                    }
                );
                assert_eq!(runner.pending_series(), pending);
            }
        }
        let after = &runner.world().countries["SOV"];
        assert_eq!(after.triggers.country.flags, before.triggers.country.flags);
        assert_eq!(
            after.triggers.country.flag_ages,
            before.triggers.country.flag_ages
        );
        assert_eq!(after.triggers.observed_date, None);
        assert_eq!(runner.world().global_flags, global_flags);
    }
    assert_eq!(std::fs::read(root.join(SOURCE)).unwrap(), before_source);
    assert_eq!(
        std::fs::read(root.join(TRIGGERS)).unwrap(),
        before_definitions
    );
}
