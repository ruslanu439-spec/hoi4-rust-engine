use hoi4_data_engine::{
    effects::{ExplicitIntegerVariableDraw, HaltReason, IntegerDrawPreviewError, RuntimeFacts},
    event_runtime::{EventScope, ExplicitEventOccurrence},
    events::{Catalog, FileKind},
    focus_rules::FocusProgress,
    on_actions::{
        IntegerDrawPrepareError, IntegerDrawPulsePreviewError, PreviewError, PulseCatalog,
        PulseIntegerDrawSelection, PulseRunError, PulseRunIssue, PulseRunner, PulseScope,
        RecurringScenarioReceipt, RecurringScenarioRunner, RecurringScenarioSelection, Schedule,
        Selection,
    },
    runtime::RuntimeWorld,
    scheduler::{CivilCalendar, DateLabel, GameHour, LeapPolicy},
    triggers::{Scope, Truth},
};
fn fixture() -> (RuntimeWorld, PulseCatalog) {
    let mut p = PulseCatalog::default();
    p.add_text("pulse.txt","on_actions={on_daily_GER={effect={set_variable_to_random={var=r min=1 max=100 integer=yes} if={limit={check_variable={r>50}} unsupported=yes} add_to_variable={x=1}}}}").unwrap();
    let mut w = RuntimeWorld::default();
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::Country;
    f.triggers.country.tag = Some("GER".into());
    f.variables.insert("x".into(), 0.);
    w.countries.insert("GER".into(), f);
    (w, p)
}
fn sel() -> Selection {
    Selection {
        declaration: 0,
        scope: PulseScope::Country("GER".into()),
        schedule: Schedule::Repeat {
            first: GameHour(0),
            interval_hours: 24,
            last: GameHour(48),
        },
    }
}
fn witness(p: &PulseCatalog, due: u64, value: i64) -> PulseIntegerDrawSelection {
    PulseIntegerDrawSelection {
        selection: 0,
        due: GameHour(due),
        declaration: 0,
        source: p.declarations()[0].source.clone(),
        scope: PulseScope::Country("GER".into()),
        draws: vec![ExplicitIntegerVariableDraw {
            block: 0,
            entry: 0,
            variable: "r".into(),
            min: 1,
            max: 100,
            value,
        }],
    }
}
#[test]
fn committed_witnesses_consumed_only_success_and_failure_sticky() {
    let (w, p) = fixture();
    let mut r = PulseRunner::new(w, &p, vec![sel()]).unwrap();
    r.prepare_integer_draws(vec![witness(&p, 0, 42), witness(&p, 24, 80)])
        .unwrap();
    assert_eq!(r.pending_integer_draw_occurrences(), 2);
    assert!(r.committed_integer_draws(0, GameHour(0)).is_none());
    let a = r.advance_budgeted(GameHour(0), 1).unwrap();
    assert_eq!(a.receipts[0].applied, 2);
    assert_eq!(r.pending_integer_draw_occurrences(), 1);
    assert_eq!(
        r.committed_integer_draws(0, GameHour(0)).unwrap()[0].value,
        42
    );
    assert!(
        matches!(r.advance_budgeted(GameHour(48),4),Err(PulseRunError::Halted{failure,receipts}) if receipts.is_empty()&&failure.occurrence.due==GameHour(24)&&matches!(failure.issue,PulseRunIssue::IntegerDraw{error:IntegerDrawPulsePreviewError::Draw{error:IntegerDrawPreviewError::Halt{reason:HaltReason::UnsupportedEffect,..},..},..}))
    );
    assert_eq!(r.world().countries["GER"].variables["r"], 42.);
    assert_eq!(r.world().countries["GER"].variables["x"], 1.);
    assert_eq!(r.pending_integer_draw_occurrences(), 1);
    assert!(r.committed_integer_draws(0, GameHour(24)).is_none());
    assert!(
        matches!(r.advance_budgeted(GameHour(48),4),Err(PulseRunError::Halted{receipts,..}) if receipts.is_empty())
    );
}
#[test]
fn exact_occurrence_and_source_preflight_is_atomic_and_missing_later_default_unsupported() {
    let (w, p) = fixture();
    let mut r = PulseRunner::new(w, &p, vec![sel()]).unwrap();
    let mut wrong = witness(&p, 24, 42);
    wrong.source.member += 1;
    assert!(matches!(
        r.prepare_integer_draws(vec![witness(&p, 0, 42), wrong]),
        Err(IntegerDrawPrepareError::WitnessMismatch {
            selection: 0,
            due: GameHour(24)
        })
    ));
    assert_eq!(r.pending_integer_draw_occurrences(), 0);
    assert!(matches!(
        r.prepare_integer_draws(vec![witness(&p, 1, 42)]),
        Err(IntegerDrawPrepareError::OutsideSchedule { .. })
    ));
    assert!(matches!(
        r.prepare_integer_draws(vec![witness(&p, 0, 100)]),
        Err(IntegerDrawPrepareError::InvalidDraw { .. })
    ));
    assert!(matches!(
        r.prepare_integer_draws(vec![witness(&p, 0, 42), witness(&p, 0, 43)]),
        Err(IntegerDrawPrepareError::DuplicateOccurrence { .. })
    ));
    r.prepare_integer_draws(vec![witness(&p, 0, 42)]).unwrap();
    assert!(matches!(
        r.prepare_integer_draws(vec![witness(&p, 24, 43)]),
        Err(IntegerDrawPrepareError::AlreadyPrepared)
    ));
    let a = r.advance_budgeted(GameHour(48), 4).unwrap_err();
    assert!(
        matches!(a,PulseRunError::Halted{failure,receipts} if receipts.len()==1&&matches!(failure.issue,PulseRunIssue::Preview(PreviewError::Halt{reason:HaltReason::UnsupportedEffect,..})))
    );
    assert_eq!(r.pending_integer_draw_occurrences(), 0);
    assert_eq!(r.world().countries["GER"].variables["r"], 42.);
}
#[test]
fn explicit_draw_mode_cannot_silently_mix_scope_or_script_expansion() {
    use hoi4_data_engine::scripted_effects::{ExpansionLimits, ScriptedEffectCatalog};
    use std::collections::BTreeMap;
    let (w, p) = fixture();
    let mut r = PulseRunner::new(w, &p, vec![sel()])
        .unwrap()
        .with_literal_scope_blocks();
    assert!(matches!(
        r.prepare_integer_draws(vec![witness(&p, 0, 42)]),
        Err(IntegerDrawPrepareError::ConflictingMode)
    ));
    let (w, p) = fixture();
    let mut r = PulseRunner::new(w, &p, vec![sel()]).unwrap();
    r.prepare_integer_draws(vec![witness(&p, 0, 42)]).unwrap();
    assert!(
        r.prepare_scripted_effects(
            &ScriptedEffectCatalog::default(),
            &BTreeMap::new(),
            ExpansionLimits::default()
        )
        .is_err()
    );
    let mut r = r.with_literal_scope_blocks();
    assert!(
        matches!(r.advance_budgeted(GameHour(0),1),Err(PulseRunError::Halted{failure,receipts}) if receipts.is_empty()&&matches!(failure.issue,PulseRunIssue::IntegerDrawModeConflict))
    );
    assert_eq!(r.pending_integer_draw_occurrences(), 1);
    assert_eq!(r.world().countries["GER"].variables["x"], 0.);
}
#[test]
#[ignore = "requires original installed HOI4_DIR"]
fn original_monthly_ins_history_and_explicit_draw_committed_in_recurring_scenario() {
    use hoi4_data_engine::on_actions::Period;
    use std::path::PathBuf;
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let path = root.join("common/on_actions/16_taog_on_actions.txt");
    let mut p = PulseCatalog::default();
    p.add_text(&path, &std::fs::read_to_string(&path).unwrap())
        .unwrap();
    let matches: Vec<_> = p
        .declarations()
        .iter()
        .enumerate()
        .filter(|(_, d)| d.hook.period == Period::Monthly && d.hook.tag.as_deref() == Some("INS"))
        .collect();
    assert_eq!(matches.len(), 1);
    let (id, d) = matches[0];
    let source = d.source.clone();
    let mut w = RuntimeWorld::load(&root, hoi4_data_engine::history::Date(1936, 1, 1)).unwrap();
    let f = w.countries.get_mut("INS").unwrap();
    let v = "INS_the_three_year_plan_modifier_production_speed_buildings_factor";
    assert_eq!(f.variables[v], -0.1);
    f.triggers
        .country
        .completed_focuses
        .insert("INS_the_three_year_plan".into(), true);
    f.triggers
        .country
        .flags
        .insert("INS_three_year_plan_capped".into(), false);
    let mut events = Catalog::default();
    assert!(events.add_text("events/synthetic_fixture.txt".into(),FileKind::Events,"country_event={id=fixture.1 is_triggered_only=yes option={country_event={id=fixture.2}}} country_event={id=fixture.2 is_triggered_only=yes hidden=yes immediate={set_country_flag=independent_event}}"));
    events.finish();
    let scope = PulseScope::Country("INS".into());
    let rows = vec![
        RecurringScenarioSelection::Event {
            at: GameHour(0),
            request: ExplicitEventOccurrence {
                call_index: 0,
                scope: EventScope::Country("INS".into()),
                scheduled_at: GameHour(0),
                caller_reached: Truth::True,
                draws: None,
                option: None,
            },
            progress: FocusProgress::default(),
        },
        RecurringScenarioSelection::Pulse(Selection {
            declaration: id,
            scope: scope.clone(),
            schedule: Schedule::Once(GameHour(24)),
        }),
    ];
    let cal = Some(CivilCalendar::new(DateLabel::new(1936, 1, 1), LeapPolicy::Gregorian).unwrap());
    let mut r = RecurringScenarioRunner::new(w, &p, &events, rows, cal).unwrap();
    let mut draw = PulseIntegerDrawSelection {
        selection: 1,
        due: GameHour(24),
        declaration: id,
        source,
        scope,
        draws: vec![ExplicitIntegerVariableDraw {
            block: 0,
            entry: 0,
            variable: "INS_random_seed".into(),
            min: 1,
            max: 100,
            value: 42,
        }],
    };
    let correct = draw.clone();
    draw.selection = 0;
    assert!(matches!(
        r.prepare_integer_draws(vec![draw]),
        Err(IntegerDrawPrepareError::MissingSelection { selection: 0 })
    ));
    r.prepare_integer_draws(vec![correct]).unwrap();
    let a = r.advance_budgeted(1).unwrap();
    assert!(matches!(
        &a.receipts[0],
        RecurringScenarioReceipt::Event { selection: 0, .. }
    ));
    assert_eq!(r.pending_integer_draw_occurrences(), 1);
    let a = r.advance_budgeted(1).unwrap();
    assert!(a.complete);
    assert!(
        matches!(&a.receipts[0],RecurringScenarioReceipt::Pulse{selection:1,receipt} if receipt.applied==2)
    );
    let f = &r.world().countries["INS"];
    assert_eq!(f.variables[v], -0.09);
    assert_eq!(f.variables["INS_random_seed"], 42.);
    assert!(f.triggers.observed_date.is_none());
    assert_eq!(r.pending_integer_draw_occurrences(), 0);
    assert_eq!(
        r.committed_integer_draws(1, GameHour(24)).unwrap()[0].value,
        42
    );
}
