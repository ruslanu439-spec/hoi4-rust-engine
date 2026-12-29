use hoi4_data_engine::{
    effects::{ExplicitIntegerVariableDraw, RuntimeFacts},
    event_runtime::{EventScope, ExplicitEventOccurrence},
    events::{Catalog, FileKind},
    focus_rules::FocusProgress,
    on_actions::{
        IntegerDrawPrepareError, PlanError, PulseCatalog, PulseIntegerDrawSelection, PulsePlan,
        PulseRunner, PulseScope, RecurringScenarioBuildError, RecurringScenarioReceipt,
        RecurringScenarioRunner, RecurringScenarioSelection, Schedule, Selection,
    },
    runtime::RuntimeWorld,
    scheduler::{CalendarMonthSeries, CivilCalendar, ClockLabel, DateLabel, GameHour, LeapPolicy},
    triggers::{Scope, Truth},
};
fn cal(policy: LeapPolicy) -> CivilCalendar {
    CivilCalendar::new(DateLabel::new(1936, 1, 1), policy).unwrap()
}
fn series(count: u64) -> CalendarMonthSeries {
    CalendarMonthSeries::new(
        cal(LeapPolicy::Gregorian),
        ClockLabel::new(DateLabel::new(1936, 1, 1), 0),
        count,
    )
    .unwrap()
}
fn fixture() -> (RuntimeWorld, PulseCatalog, Catalog) {
    let mut p = PulseCatalog::default();
    p.add_text("pulse.txt","on_actions={on_monthly_GER={effect={add_to_variable={x=1}}} on_daily_GER={effect={add_to_variable={x=10}}}}").unwrap();
    let mut e = Catalog::default();
    assert!(e.add_text("events/fixture.txt".into(),FileKind::Events,"country_event={id=fixture.1 is_triggered_only=yes option={country_event={id=fixture.2}}} country_event={id=fixture.2 is_triggered_only=yes hidden=yes trigger={check_variable={x=1}} immediate={set_country_flag=event_done}}"));
    e.finish();
    let mut w = RuntimeWorld::default();
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::Country;
    f.triggers.country.tag = Some("GER".into());
    f.variables.insert("x".into(), 0.);
    w.countries.insert("GER".into(), f);
    (w, p, e)
}
fn monthly(declaration: usize, count: u64) -> Selection {
    Selection {
        declaration,
        scope: PulseScope::Country("GER".into()),
        schedule: Schedule::CalendarMonthly(series(count)),
    }
}
#[test]
fn exact_monthly_plan_lazy_membership_and_calendar_validation() {
    let (w, p, _) = fixture();
    assert!(matches!(
        PulsePlan::new(&p, vec![monthly(0, 3)]),
        Err(PlanError::CalendarMonthlyNeedsCalendar)
    ));
    assert!(matches!(
        PulseRunner::new(w, &p, vec![monthly(0, 3)]),
        Err(PlanError::CalendarMonthlyNeedsCalendar)
    ));
    let (w, p, _) = fixture();
    assert!(matches!(
        PulseRunner::new_with_calendar(w, &p, vec![monthly(0, 3)], cal(LeapPolicy::NoLeap)),
        Err(PlanError::CalendarMonthlyCalendarMismatch)
    ));
    assert!(matches!(
        PulsePlan::new_with_calendar(&p, vec![monthly(1, 3)], cal(LeapPolicy::Gregorian)),
        Err(PlanError::UnverifiedRecurrence)
    ));
    let mut plan =
        PulsePlan::new_with_calendar(&p, vec![monthly(0, 3)], cal(LeapPolicy::Gregorian)).unwrap();
    for due in [0, 744, 1440] {
        assert_eq!(plan.pending_series(), 1);
        assert_eq!(plan.next_due_at(), Some(GameHour(due)));
        assert_eq!(plan.pop_due(GameHour(due)).unwrap().due, GameHour(due));
    }
    assert_eq!(plan.pending_series(), 0);
}
#[test]
fn monthly_series_merge_explicit_event_ties_and_global_cap() {
    let (w, p, e) = fixture();
    let event = RecurringScenarioSelection::Event {
        at: GameHour(744),
        request: ExplicitEventOccurrence {
            call_index: 0,
            scope: EventScope::Country("GER".into()),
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
        vec![event, RecurringScenarioSelection::Pulse(monthly(0, 3))],
        Some(cal(LeapPolicy::Gregorian)),
    )
    .unwrap();
    assert_eq!(r.total_occurrences(), 4);
    assert_eq!(r.pending_pulse_series(), 1);
    let a = r.advance_budgeted(2).unwrap();
    assert!(
        matches!(&a.receipts[0],RecurringScenarioReceipt::Pulse{selection:1,receipt} if receipt.occurrence.due==GameHour(0))
    );
    assert!(
        matches!(&a.receipts[1],RecurringScenarioReceipt::Event{selection:0,receipt} if receipt.due==GameHour(744))
    );
    let b = r.advance_budgeted(2).unwrap();
    assert!(b.complete);
    assert_eq!(r.world().countries["GER"].variables["x"], 3.);
    assert_eq!(r.now(), GameHour(1440));
    assert_eq!(r.pending_pulse_series(), 0);
    let (w, p, e) = fixture();
    assert!(matches!(
        RecurringScenarioRunner::new(
            w,
            &p,
            &e,
            vec![RecurringScenarioSelection::Pulse(monthly(0, 1_000_001))],
            Some(cal(LeapPolicy::Gregorian))
        ),
        Err(RecurringScenarioBuildError::TooManyOccurrences)
    ));
    let (w, p, _) = fixture();
    assert!(matches!(
        PulseRunner::new_with_calendar(
            w,
            &p,
            vec![monthly(0, 1_000_001)],
            cal(LeapPolicy::Gregorian)
        ),
        Err(PlanError::CalendarMonthlyOccurrenceLimit)
    ));
}
#[test]
#[ignore = "requires installed original HOI4_DIR"]
fn original_monthly_ins_three_exact_caller_labels_and_independent_draw_witnesses() {
    use hoi4_data_engine::on_actions::Period;
    use std::path::PathBuf;
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let path = root.join("common/on_actions/16_taog_on_actions.txt");
    let mut p = PulseCatalog::default();
    p.add_text(&path, &std::fs::read_to_string(&path).unwrap())
        .unwrap();
    let found: Vec<_> = p
        .declarations()
        .iter()
        .enumerate()
        .filter(|(_, d)| d.hook.period == Period::Monthly && d.hook.tag.as_deref() == Some("INS"))
        .collect();
    assert_eq!(found.len(), 1);
    let (id, d) = found[0];
    let source = d.source.clone();
    let mut w = RuntimeWorld::load(&root, hoi4_data_engine::history::Date(1936, 1, 1)).unwrap();
    let f = w.countries.get_mut("INS").unwrap();
    let variable = "INS_the_three_year_plan_modifier_production_speed_buildings_factor";
    assert_eq!(f.variables[variable], -0.1);
    f.triggers
        .country
        .completed_focuses
        .insert("INS_the_three_year_plan".into(), true);
    f.triggers
        .country
        .flags
        .insert("INS_three_year_plan_capped".into(), false);
    let scope = PulseScope::Country("INS".into());
    let mut r = PulseRunner::new_with_calendar(
        w,
        &p,
        vec![Selection {
            declaration: id,
            scope: scope.clone(),
            schedule: Schedule::CalendarMonthly(series(3)),
        }],
        cal(LeapPolicy::Gregorian),
    )
    .unwrap();
    let witness = |due| PulseIntegerDrawSelection {
        selection: 0,
        due: GameHour(due),
        declaration: id,
        source: source.clone(),
        scope: scope.clone(),
        draws: vec![ExplicitIntegerVariableDraw {
            block: 0,
            entry: 0,
            variable: "INS_random_seed".into(),
            min: 1,
            max: 100,
            value: 42,
        }],
    };
    assert!(matches!(
        r.prepare_integer_draws(vec![witness(720)]),
        Err(IntegerDrawPrepareError::OutsideSchedule { .. })
    ));
    r.prepare_integer_draws([0, 744, 1440].into_iter().map(witness).collect())
        .unwrap();
    for (due, expected, pending) in [(0, -0.09, 2), (744, -0.08, 1), (1440, -0.07, 0)] {
        let a = r.advance_budgeted(GameHour(due), 1).unwrap();
        assert_eq!(a.receipts.len(), 1);
        assert_eq!(a.receipts[0].applied, 2);
        assert_eq!(a.receipts[0].occurrence.due, GameHour(due));
        assert_eq!(r.world().countries["INS"].variables[variable], expected);
        assert_eq!(r.pending_integer_draw_occurrences(), pending);
        assert_eq!(
            r.committed_integer_draws(0, GameHour(due)).unwrap()[0].value,
            42
        );
        assert!(r.world().countries["INS"].triggers.observed_date.is_none());
    }
    assert_eq!(r.pending_series(), 0);
}
