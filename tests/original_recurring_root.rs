use hoi4_data_engine::{
    event_runtime::{EventScope, ExplicitEventOccurrence},
    events::{Catalog, FileKind},
    focus_rules::FocusProgress,
    history::Date,
    on_actions::{
        PulseCatalog, PulseScope, RecurringScenarioReceipt, RecurringScenarioRunError,
        RecurringScenarioRunner, RecurringScenarioSelection, RootBoundLiteralActionSelection,
        ScenarioIssue, Schedule, Selection,
    },
    runtime::RuntimeWorld,
    scheduler::{CalendarMonthSeries, CivilCalendar, ClockLabel, DateLabel, GameHour, LeapPolicy},
    script::parse,
    triggers::Truth,
};
use std::{fs, path::PathBuf};
const FLAG: &str = "DEN_is_protectorate_flag";
fn original_fixture() -> (RuntimeWorld, String) {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").unwrap());
    let text = fs::read_to_string(root.join("common/on_actions/09_aat_on_actions.txt")).unwrap();
    let lines: Vec<_> = text.lines().collect();
    assert!(lines[2422].contains("ROOT is subject"));
    assert_eq!(lines[2423].trim(), "on_subject_free = {");
    let source = lines[2466..2476].join("\n");
    let parsed = parse(&source).unwrap();
    assert_eq!(parsed.len(), 1);
    let mut world = RuntimeWorld::load(&root, Date(1936, 1, 1)).unwrap();
    // Deliberate observations, not original campaign history or on_subject_free dispatch.
    for tag in ["DEN", "FRA"] {
        world
            .countries
            .get_mut(tag)
            .unwrap()
            .triggers
            .country
            .flags
            .insert(FLAG.into(), true);
    }
    for key in ["seen_active", "seen_cleared"] {
        world
            .countries
            .get_mut("DEN")
            .unwrap()
            .variables
            .insert(key.into(), 0.0);
    }
    (world, source)
}
fn calendar() -> CivilCalendar {
    CivilCalendar::new(DateLabel::new(1936, 1, 1), LeapPolicy::Gregorian).unwrap()
}
fn country(tag: &str) -> PulseScope {
    PulseScope::Country(tag.into())
}
fn month_selection() -> RecurringScenarioSelection {
    RecurringScenarioSelection::Pulse(Selection {
        declaration: 0,
        scope: country("DEN"),
        schedule: Schedule::CalendarMonthly(
            CalendarMonthSeries::new(
                calendar(),
                ClockLabel::new(DateLabel::new(1936, 1, 1), 0),
                3,
            )
            .unwrap(),
        ),
    })
}
fn pulses() -> PulseCatalog {
    let mut p = PulseCatalog::default();
    // Small synthetic pulse observes only the canonical original flag.
    p.add_text("fixture.txt",&format!("on_actions={{on_monthly_DEN={{effect={{if={{limit={{has_country_flag={FLAG}}} add_to_variable={{seen_active=1}}}} else={{add_to_variable={{seen_cleared=1}}}}}}}}}}")).unwrap();
    p
}
fn root_action(source_text: String) -> RootBoundLiteralActionSelection {
    RootBoundLiteralActionSelection {
        current: country("FRA"),
        root: country("DEN"),
        source_text,
    }
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_den_root_row_in_lazy_monthly_queue_and_same_hour_event_order() {
    let (w, source) = original_fixture();
    let p = pulses();
    let mut e = Catalog::default();
    assert!(e.add_text("events/fixture.txt".into(),FileKind::Events,&format!("country_event={{id=fixture.1 is_triggered_only=yes option={{country_event={{id=fixture.2}}}}}} country_event={{id=fixture.2 is_triggered_only=yes hidden=yes trigger={{NOT={{has_country_flag={FLAG}}}}} immediate={{set_country_flag=after_root_event}}}}")));
    e.finish();
    let root = RecurringScenarioSelection::RootBoundLiteral {
        at: GameHour(744),
        caller_confirmed: Truth::True,
        actions: vec![
            root_action(source),
            root_action(
                "if={limit={ROOT={date>1936.1.31 date<1936.2.2}} ROOT={set_country_flag=selected_calendar_seen}}"
                    .into(),
            ),
        ],
    };
    let event = RecurringScenarioSelection::Event {
        at: GameHour(744),
        request: ExplicitEventOccurrence {
            call_index: 0,
            scope: EventScope::Country("DEN".into()),
            scheduled_at: GameHour(744),
            caller_reached: Truth::True,
            draws: None,
            option: None,
        },
        progress: FocusProgress::default(),
    };
    let mut r = RecurringScenarioRunner::new(
        w,
        &p,
        &e,
        vec![root, event, month_selection()],
        Some(calendar()),
    )
    .unwrap();
    assert_eq!(r.total_occurrences(), 5);
    assert_eq!(
        (
            r.pending_pulse_series(),
            r.pending_events(),
            r.pending_root_bound_rows()
        ),
        (1, 1, 1)
    );
    let a = r.advance_budgeted(1).unwrap();
    assert!(
        matches!(&a.receipts[0],RecurringScenarioReceipt::Pulse{selection:2,receipt} if receipt.occurrence.due==GameHour(0))
    );
    assert_eq!(r.world().countries["DEN"].variables["seen_active"], 1.0);
    let a = r.advance_budgeted(1).unwrap();
    assert!(
        matches!(&a.receipts[0],RecurringScenarioReceipt::RootBoundLiteral{selection:0,receipts} if receipts.len()==2 && receipts.iter().all(|receipt|receipt.applied==1))
    );
    assert_eq!(r.now(), GameHour(744));
    assert_eq!(r.pending_root_bound_rows(), 0);
    let query = parse(&format!("has_country_flag={FLAG}")).unwrap();
    assert_eq!(r.world().eval_country("DEN", &query), Truth::False);
    assert_eq!(r.world().eval_country("FRA", &query), Truth::True);
    assert_eq!(
        r.world().eval_country(
            "DEN",
            &parse("has_country_flag=selected_calendar_seen").unwrap()
        ),
        Truth::True
    );
    let a = r.advance_budgeted(1).unwrap();
    assert!(
        matches!(&a.receipts[0],RecurringScenarioReceipt::Event{selection:1,receipt} if receipt.due==GameHour(744))
    );
    assert_eq!(
        r.world()
            .eval_country("DEN", &parse("has_country_flag=after_root_event").unwrap()),
        Truth::True
    );
    let a = r.advance_budgeted(1).unwrap();
    assert!(
        matches!(&a.receipts[0],RecurringScenarioReceipt::Pulse{selection:2,receipt} if receipt.occurrence.due==GameHour(744))
    );
    let a = r.advance_budgeted(1).unwrap();
    assert!(
        matches!(&a.receipts[0],RecurringScenarioReceipt::Pulse{selection:2,receipt} if receipt.occurrence.due==GameHour(1440))
    );
    assert!(a.complete);
    assert_eq!(r.completed_occurrences(), 5);
    assert_eq!(r.world().countries["DEN"].variables["seen_active"], 1.0);
    assert_eq!(r.world().countries["DEN"].variables["seen_cleared"], 2.0);
    assert_eq!(
        (
            r.pending_pulse_series(),
            r.pending_events(),
            r.pending_root_bound_rows()
        ),
        (0, 0, 0)
    );
    assert!(
        r.world()
            .countries
            .values()
            .chain(r.world().states.values())
            .all(|f| f.triggers.observed_date.is_none())
    );
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_root_row_late_unsupported_action_rolls_back_and_stops_before_same_hour_monthly() {
    let (w, source) = original_fixture();
    let p = pulses();
    let e = Catalog::default();
    let root = RecurringScenarioSelection::RootBoundLiteral {
        at: GameHour(744),
        caller_confirmed: Truth::True,
        actions: vec![
            root_action(source),
            root_action("ROOT={unsupported_fixture=yes}".into()),
        ],
    };
    let mut r =
        RecurringScenarioRunner::new(w, &p, &e, vec![root, month_selection()], Some(calendar()))
            .unwrap();
    let Err(RecurringScenarioRunError::Halted { failure, receipts }) = r.advance_budgeted(10)
    else {
        panic!("expected sticky root row halt")
    };
    assert_eq!(receipts.len(), 1);
    assert_eq!(failure.selection, 0);
    assert_eq!(failure.at, GameHour(744));
    assert!(
        matches!(failure.issue,ScenarioIssue::RootBoundLiteral(e) if e.block==1 && e.path==vec![0,0])
    );
    assert_eq!(r.now(), GameHour(0));
    assert_eq!(r.completed_occurrences(), 1);
    assert_eq!(
        (r.pending_root_bound_rows(), r.pending_pulse_series()),
        (1, 1)
    );
    assert_eq!(r.world().countries["DEN"].variables["seen_active"], 1.0);
    assert_eq!(r.world().countries["DEN"].variables["seen_cleared"], 0.0);
    assert_eq!(
        r.world()
            .eval_country("DEN", &parse(&format!("has_country_flag={FLAG}")).unwrap()),
        Truth::True
    );
    assert!(
        matches!(r.advance_budgeted(1),Err(RecurringScenarioRunError::Halted{receipts,..}) if receipts.is_empty())
    );
}
