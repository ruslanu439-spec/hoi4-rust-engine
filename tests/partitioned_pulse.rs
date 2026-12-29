use hoi4_data_engine::{
    effects::{ExplicitIntegerVariableDraw, RuntimeFacts},
    event_runtime::{EventScope, ExplicitEventOccurrence},
    events::{Catalog, FileKind},
    focus_rules::FocusProgress,
    on_actions::{
        PartitionedPulsePrepareError, PulseCatalog, PulseIntegerDrawSelection, PulseScope,
        RecurringScenarioReceipt, RecurringScenarioRunner, RecurringScenarioSelection, Schedule,
        Selection,
    },
    runtime::RuntimeWorld,
    scheduler::GameHour,
    scripted_effects::{ExpansionLimits, ScriptedEffectCatalog},
    scripted_triggers::ScriptedTriggerCatalog,
    triggers::{Scope, Truth},
};
use std::collections::BTreeMap;
#[test]
fn partition_preflight_atomic_and_missing_witness_halts_after_committed_rows() {
    let mut p = PulseCatalog::default();
    p.add_text("test.txt","on_actions={on_daily_GER={effect={macro=yes}} on_daily_ENG={effect={set_variable_to_random={var=r min=1 max=100 integer=yes}}} on_daily_FRA={effect={set_variable={x=9}}}}").unwrap();
    let mut w = RuntimeWorld::default();
    for tag in ["GER", "ENG", "FRA"] {
        let mut f = RuntimeFacts::default();
        f.triggers.scope = Scope::Country;
        f.triggers.country.tag = Some(tag.into());
        w.countries.insert(tag.into(), f);
    }
    let selection = |id, tag: &str, schedule| {
        RecurringScenarioSelection::Pulse(Selection {
            declaration: id,
            scope: PulseScope::Country(tag.into()),
            schedule,
        })
    };
    let mut e = Catalog::default();
    assert!(e.add_text("events/fixture.txt".into(),FileKind::Events,"country_event={id=fixture.1 is_triggered_only=yes option={country_event={id=fixture.2}}} country_event={id=fixture.2 is_triggered_only=yes hidden=yes}"));
    e.finish();
    let mut r = RecurringScenarioRunner::new(
        w,
        &p,
        &e,
        vec![
            RecurringScenarioSelection::Event {
                at: GameHour(0),
                request: ExplicitEventOccurrence {
                    call_index: 0,
                    scope: EventScope::Country("GER".into()),
                    scheduled_at: GameHour(0),
                    caller_reached: Truth::True,
                    draws: None,
                    option: None,
                },
                progress: FocusProgress::default(),
            },
            selection(0, "GER", Schedule::Once(GameHour(0))),
            selection(
                1,
                "ENG",
                Schedule::Repeat {
                    first: GameHour(0),
                    interval_hours: 24,
                    last: GameHour(24),
                },
            ),
            selection(2, "FRA", Schedule::Once(GameHour(0))),
            selection(1, "ENG", Schedule::Once(GameHour(48))),
        ],
        None,
    )
    .unwrap();
    let mut effects = ScriptedEffectCatalog::default();
    effects
        .add_text(
            std::path::Path::new("common/scripted_effects/macro.txt"),
            "macro={set_variable={x=7}}",
        )
        .unwrap();
    let mappings = BTreeMap::from([("macro".into(), "common/scripted_effects/macro.txt".into())]);
    let t = ScriptedTriggerCatalog::default();
    let tm = BTreeMap::new();
    let draw = PulseIntegerDrawSelection {
        selection: 2,
        due: GameHour(0),
        declaration: 1,
        source: p.declarations()[1].source.clone(),
        scope: PulseScope::Country("ENG".into()),
        draws: vec![ExplicitIntegerVariableDraw {
            block: 0,
            entry: 0,
            variable: "r".into(),
            min: 1,
            max: 100,
            value: 42,
        }],
    };
    assert!(matches!(
        r.prepare_partitioned_scripted_and_draws(
            vec![1, 4],
            &effects,
            &mappings,
            &t,
            &tm,
            ExpansionLimits::default(),
            vec![draw.clone()]
        ),
        Err(PartitionedPulsePrepareError::Overlap {
            scripted_selection: 4,
            draw_selection: 2
        })
    ));
    let mut bad = draw.clone();
    bad.draws[0].value = 101;
    assert!(matches!(
        r.prepare_partitioned_scripted_and_draws(
            vec![1],
            &effects,
            &mappings,
            &t,
            &tm,
            ExpansionLimits::default(),
            vec![bad]
        ),
        Err(PartitionedPulsePrepareError::Draw(_))
    ));
    assert!(r.scripted_effect_usage().is_none());
    assert_eq!(r.pending_integer_draw_occurrences(), 0);
    r.prepare_partitioned_scripted_and_draws(
        vec![1],
        &effects,
        &mappings,
        &t,
        &tm,
        ExpansionLimits::default(),
        vec![draw],
    )
    .unwrap();
    let a = r.advance_budgeted(4).unwrap();
    assert!(!a.complete);
    let ordinals: Vec<_> = a
        .receipts
        .iter()
        .map(|x| match x {
            RecurringScenarioReceipt::Pulse { selection, .. } => *selection,
            RecurringScenarioReceipt::Event { selection, .. }
            | RecurringScenarioReceipt::RootBoundLiteral { selection, .. }
            | RecurringScenarioReceipt::ExplicitHook { selection, .. } => *selection,
        })
        .collect();
    assert_eq!(ordinals, vec![0, 1, 2, 3]);
    assert_eq!(r.world().countries["GER"].variables["x"], 7.);
    assert_eq!(r.world().countries["ENG"].variables["r"], 42.);
    assert_eq!(r.world().countries["FRA"].variables["x"], 9.);
    assert_eq!(r.pending_integer_draw_occurrences(), 0);
    assert!(r.advance_budgeted(1).is_err());
    assert_eq!(r.world().countries["ENG"].variables["r"], 42.);
    assert!(r.advance_budgeted(1).is_err());
}
