use hoi4_data_engine::{
    effects::RuntimeFacts,
    events::Catalog,
    on_actions::{
        GovernanceBuildError, IntegerDrawPrepareError, PulseCatalog, PulseIntegerDrawSelection,
        PulseScope, RecurringScenarioBuildError, RecurringScenarioReceipt,
        RecurringScenarioRunError, RecurringScenarioRunner, RecurringScenarioSelection,
        RootBoundLiteralActionSelection, ScenarioIssue, Schedule, Selection,
    },
    runtime::RuntimeWorld,
    scheduler::{CivilCalendar, DateLabel, GameHour, LeapPolicy},
    triggers::{Scope, Truth},
};
fn fixture() -> (RuntimeWorld, PulseCatalog, Catalog) {
    let mut w = RuntimeWorld::default();
    for tag in ["GER", "FRA"] {
        let mut f = RuntimeFacts::default();
        f.triggers.scope = Scope::Country;
        f.triggers.country.tag = Some(tag.into());
        f.triggers.country.flags.insert("ready".into(), false);
        f.variables.insert("x".into(), 0.);
        w.countries.insert(tag.into(), f);
    }
    let mut p = PulseCatalog::default();
    p.add_text("pulse.txt","on_actions={on_daily_GER={effect={if={limit={has_country_flag=ready} add_to_variable={x=1}}}}}").unwrap();
    (w, p, Catalog::default())
}
fn pulse() -> RecurringScenarioSelection {
    RecurringScenarioSelection::Pulse(Selection {
        declaration: 0,
        scope: PulseScope::Country("GER".into()),
        schedule: Schedule::Repeat {
            first: GameHour(0),
            interval_hours: 24,
            last: GameHour(48),
        },
    })
}
fn root(at: u64, proof: Truth, text: &str) -> RecurringScenarioSelection {
    RecurringScenarioSelection::RootBoundLiteral {
        at: GameHour(at),
        caller_confirmed: proof,
        actions: vec![RootBoundLiteralActionSelection {
            current: PulseScope::Country("FRA".into()),
            root: PulseScope::Country("GER".into()),
            source_text: text.into(),
        }],
    }
}
#[test]
fn root_rows_calendar_ties_bounded_and_failed_row_sticky() {
    let (w, p, e) = fixture();
    let cal = CivilCalendar::new(DateLabel::new(1936, 1, 1), LeapPolicy::Gregorian).unwrap();
    let mut r = RecurringScenarioRunner::new(
        w,
        &p,
        &e,
        vec![
            root(
                24,
                Truth::True,
                "if={limit={date>1936.01.01} ROOT={set_country_flag=ready}}",
            ),
            pulse(),
            root(
                48,
                Truth::True,
                "ROOT={clr_country_flag=ready} unsupported=yes",
            ),
        ],
        Some(cal),
    )
    .unwrap();
    assert_eq!(r.pending_root_bound_rows(), 2);
    assert_eq!(r.total_occurrences(), 5);
    assert!(matches!(
        r.prepare_integer_draws(vec![PulseIntegerDrawSelection {
            selection: 0,
            due: GameHour(24),
            declaration: 0,
            source: p.declarations()[0].source.clone(),
            scope: PulseScope::Country("GER".into()),
            draws: vec![]
        }]),
        Err(IntegerDrawPrepareError::MissingSelection { selection: 0 })
    ));
    let a = r.advance_budgeted(3).unwrap();
    assert!(matches!(
        &a.receipts[0],
        RecurringScenarioReceipt::Pulse { selection: 1, .. }
    ));
    assert!(matches!(
        &a.receipts[1],
        RecurringScenarioReceipt::RootBoundLiteral { selection: 0, .. }
    ));
    assert!(matches!(
        &a.receipts[2],
        RecurringScenarioReceipt::Pulse { selection: 1, .. }
    ));
    assert_eq!(r.world().countries["GER"].variables["x"], 1.);
    assert_eq!(r.now(), GameHour(24));
    assert!(
        matches!(r.advance_budgeted(2),Err(RecurringScenarioRunError::Halted{failure,receipts}) if receipts.len()==1&&failure.selection==2&&matches!(failure.issue,ScenarioIssue::RootBoundLiteral(_)))
    );
    assert_eq!(r.world().countries["GER"].variables["x"], 2.);
    assert!(r.world().countries["GER"].triggers.country.flags["ready"]);
    assert!(r.world().countries["GER"].triggers.observed_date.is_none());
    assert_eq!(r.pending_root_bound_rows(), 1);
    assert!(
        matches!(r.advance_budgeted(1),Err(RecurringScenarioRunError::Halted{receipts,..}) if receipts.is_empty())
    );
}
#[test]
fn root_preflight_unconfirmed_and_malformed_are_not_executed() {
    let (w, p, e) = fixture();
    assert!(matches!(
        RecurringScenarioRunner::new(
            w,
            &p,
            &e,
            vec![
                pulse(),
                root(24, Truth::Unknown, "ROOT={set_country_flag=ready}")
            ],
            None
        ),
        Err(RecurringScenarioBuildError::RootBound {
            selection: 1,
            issue: GovernanceBuildError::RootBoundUnconfirmed { index: 1, .. }
        })
    ));
    let (w, p, e) = fixture();
    assert!(matches!(
        RecurringScenarioRunner::new(w, &p, &e, vec![root(0, Truth::True, "ROOT={")], None),
        Err(RecurringScenarioBuildError::RootBound {
            selection: 0,
            issue: GovernanceBuildError::RootBoundParse { .. }
        })
    ));
}
