use hoi4_data_engine::{
    effects::RuntimeFacts,
    event_runtime::{EventScope, ExplicitEventOccurrence},
    events::{Catalog, EventKind, FileKind},
    focus_rules::FocusProgress,
    on_actions::{
        Period, PulseCatalog, PulseScope, RecurringScenarioReceipt, RecurringScenarioRunner,
        RecurringScenarioSelection, Schedule, Selection,
    },
    runtime::RuntimeWorld,
    scheduler::{CivilCalendar, DateLabel, GameHour, LeapPolicy},
    triggers::{Scope, Truth},
};
use std::path::{Path, PathBuf};
fn main() {
    let mut args = std::env::args_os().skip(1);
    let Some(path) = args.next() else {
        eprintln!("Usage: cargo run --release --example headless_recurring -- <installation>");
        std::process::exit(2);
    };
    if args.next().is_some() {
        std::process::exit(2);
    }
    let root = PathBuf::from(path);
    let mut pulse = PulseCatalog::default();
    let source = Path::new("common/on_actions/00_on_actions.txt");
    pulse
        .add_text(
            source,
            &std::fs::read_to_string(root.join(source)).expect("original pulse"),
        )
        .unwrap();
    let chosen: Vec<_> = pulse
        .declarations()
        .iter()
        .enumerate()
        .filter(|(_, d)| {
            d.source.wrapper == 0
                && d.source.member == 47
                && d.hook.period == Period::Daily
                && d.hook.tag.as_deref() == Some("GER")
                && d.effect_members.len() == 1
                && d.verified_shape()
        })
        .map(|(i, _)| i)
        .collect();
    assert_eq!(chosen.len(), 1);
    let mut events = Catalog::default();
    let definition = PathBuf::from("events/AAT_Finland.txt");
    assert!(events.add_text(
        definition.clone(),
        FileKind::Events,
        &std::fs::read_to_string(root.join(&definition)).unwrap()
    ));
    let call_source = PathBuf::from("common/on_actions/09_aat_on_actions.txt");
    let call = events
        .select_on_action_call_text(
            call_source.clone(),
            &std::fs::read_to_string(root.join(call_source)).unwrap(),
            &[0, 25, 2, 0, 1, 3],
            EventKind::Country,
            "AAT_finland_national_defense.01",
        )
        .unwrap();
    events.finish();
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::Country;
    f.triggers.country.tag = Some("GER".into());
    f.triggers.country.surrender_progress = Some(0.31);
    f.triggers
        .country
        .flags
        .insert("achievement_steiner_reached_surrender".into(), false);
    f.triggers
        .country
        .flags
        .insert("FIN_aware_about_weapon_caches_flag".into(), false);
    f.variables
        .insert("FIN_state_with_weapon_caches".into(), 7.);
    let mut world = RuntimeWorld::default();
    world.countries.insert("GER".into(), f);
    let rows = vec![
        // Independent, hypothesized caller-confirmed event, deliberately
        // ordered before the equal-hour pulse.
        RecurringScenarioSelection::Event {
            at: GameHour(24),
            request: ExplicitEventOccurrence {
                call_index: call,
                scope: EventScope::Country("GER".into()),
                scheduled_at: GameHour(23),
                caller_reached: Truth::True,
                draws: None,
                option: Some(0),
            },
            progress: FocusProgress::default(),
        },
        RecurringScenarioSelection::Pulse(Selection {
            declaration: chosen[0],
            scope: PulseScope::Country("GER".into()),
            schedule: Schedule::Repeat {
                first: GameHour(0),
                interval_hours: 24,
                last: GameHour(48),
            },
        }),
    ];
    let calendar = CivilCalendar::new(DateLabel::new(1941, 6, 22), LeapPolicy::Gregorian).unwrap();
    let mut runner =
        RecurringScenarioRunner::new(world, &pulse, &events, rows, Some(calendar)).unwrap();
    let mut observed = Vec::new();
    while observed.len() < 4 {
        let batch = runner
            .advance_budgeted(1)
            .expect("one exact selected occurrence");
        assert_eq!(batch.receipts.len(), 1);
        for receipt in batch.receipts {
            match receipt {
                RecurringScenarioReceipt::Pulse { selection, receipt } => {
                    observed.push((selection, receipt.occurrence.due.0, receipt.applied))
                }
                RecurringScenarioReceipt::Event { selection, receipt } => {
                    observed.push((selection, receipt.due.0, receipt.applied))
                }
                RecurringScenarioReceipt::RootBoundLiteral { .. }
                | RecurringScenarioReceipt::ExplicitHook { .. } => {
                    panic!("unexpected non-pulse/event row in pulse/event-only example")
                }
            }
        }
    }
    assert_eq!(
        observed,
        vec![(1, 0, 0), (0, 24, 2), (1, 24, 1), (1, 48, 0)]
    );
    println!(
        "Actual selected original GER daily rule and independent original Finnish event. All schedule and facts are synthetic."
    );
    for (row, hour, applied) in observed {
        println!("Caller selection {row}, hour {hour}, primitive effects {applied}");
    }
    assert!(
        runner.world().countries["GER"].triggers.country.flags["achievement_steiner_reached_surrender"]
    );
    println!(
        "No automatic recurrence, original event causality, or campaign equivalence inferred."
    );
}
