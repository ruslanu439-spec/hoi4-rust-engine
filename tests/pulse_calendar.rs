use hoi4_data_engine::{
    effects::{HaltReason, RuntimeFacts},
    on_actions::*,
    runtime::RuntimeWorld,
    scheduler::{CivilCalendar, DateLabel, GameHour, LeapPolicy, TimingError},
    script,
    triggers::{Scope, Truth},
};
use std::path::PathBuf;

const FLAG: &str = "achievement_steiner_reached_surrender";
const RULE: &str = "if={limit={date > 1941.06.22 surrender_progress > 0.30 NOT={has_country_flag=achievement_steiner_reached_surrender}} set_country_flag=achievement_steiner_reached_surrender}";
fn calendar() -> CivilCalendar {
    CivilCalendar::new(DateLabel::new(1941, 6, 22), LeapPolicy::Gregorian).unwrap()
}
fn world() -> RuntimeWorld {
    let mut w = RuntimeWorld::default();
    for tag in ["GER", "FRA"] {
        let mut f = RuntimeFacts::default();
        f.triggers.scope = Scope::Country;
        f.triggers.country.tag = Some(tag.into());
        w.countries.insert(tag.into(), f);
    }
    // Deliberate synthetic observations, not inferred history or campaign facts.
    let facts = &mut w.countries.get_mut("GER").unwrap().triggers.country;
    facts.surrender_progress = Some(0.31);
    facts.flags.insert(FLAG.into(), false);
    w
}
fn sel(declaration: usize, schedule: Schedule) -> Selection {
    Selection {
        declaration,
        scope: PulseScope::Country("GER".into()),
        schedule,
    }
}
fn sample() -> PulseCatalog {
    let mut c = PulseCatalog::default();
    let source = [
        "on_actions={on_daily_GER={effect={",
        RULE,
        "}} on_daily_GER={effect={if={limit={date > 1941.06.22 has_country_flag=",
        FLAG,
        "} set_country_flag=tie}}}}",
    ]
    .concat();
    c.add_text("fixture.txt", &source).unwrap();
    c
}
fn no_date(w: &RuntimeWorld) {
    assert!(
        w.countries
            .values()
            .chain(w.states.values())
            .all(|f| f.triggers.observed_date.is_none())
    );
    assert_eq!(
        w.eval_country("GER", &script::parse("date > 1941.06.22").unwrap()),
        Truth::Unknown
    );
}

#[test]
fn fixed_calendar_uses_occurrence_dates_not_advance_endpoint_and_leaks_no_dates() {
    let c = sample();
    let mut r = PulseRunner::new_with_calendar(
        world(),
        &c,
        vec![
            sel(
                0,
                Schedule::Repeat {
                    first: GameHour(0),
                    interval_hours: 24,
                    last: GameHour(48),
                },
            ),
            sel(1, Schedule::Once(GameHour(24))),
        ],
        calendar(),
    )
    .unwrap();
    assert_eq!(
        r.advance_budgeted(GameHour(48), 0),
        Err(PulseRunError::ZeroBudget)
    );
    let first = r.advance_budgeted(GameHour(48), 1).unwrap();
    assert_eq!(first.receipts[0].occurrence.due, GameHour(0));
    assert_eq!(first.receipts[0].applied, 0);
    assert!(!first.reached_end);
    assert_eq!(r.now(), GameHour(0));
    assert_eq!(
        r.world().countries["GER"].triggers.country.flags.get(FLAG),
        Some(&false)
    );
    no_date(r.world());

    let second = r.advance_budgeted(GameHour(48), 1).unwrap();
    assert_eq!(second.receipts[0].occurrence.due, GameHour(24));
    assert_eq!(second.receipts[0].occurrence.selection, 0);
    assert_eq!(second.receipts[0].applied, 1);
    assert!(!second.reached_end);
    assert_eq!(
        r.world().countries["GER"].triggers.country.flags.get(FLAG),
        Some(&true)
    );
    assert_eq!(r.now(), GameHour(24));
    assert_eq!(
        r.advance_budgeted(GameHour(23), 1),
        Err(PulseRunError::Backwards {
            now: GameHour(24),
            end: GameHour(23)
        })
    );
    no_date(r.world());

    let tied = r.advance_budgeted(GameHour(48), 1).unwrap();
    assert_eq!(tied.receipts[0].occurrence.selection, 1);
    assert_eq!(tied.receipts[0].occurrence.due, GameHour(24));
    assert_eq!(tied.receipts[0].applied, 1);
    assert!(r.world().countries["GER"].triggers.country.flags["tie"]);
    no_date(r.world());
    let last = r.advance_budgeted(GameHour(100), 1).unwrap();
    assert!(last.reached_end);
    assert_eq!(
        (last.receipts[0].occurrence.due, last.receipts[0].applied),
        (GameHour(48), 0)
    );
    assert_eq!(r.now(), GameHour(100));
    assert!(
        r.advance_budgeted(GameHour(200), 1)
            .unwrap()
            .receipts
            .is_empty()
    );
    no_date(r.world());
    assert!(r.world().countries["FRA"].triggers.country.flags.is_empty());
}

#[test]
fn no_calendar_preserves_caller_observations_and_rejects_unknown_date_normally() {
    let c = sample();
    let mut r = PulseRunner::new(world(), &c, vec![sel(0, Schedule::Once(GameHour(24)))]).unwrap();
    assert!(matches!(
        r.advance_budgeted(GameHour(24), 1),
        Err(PulseRunError::Halted {
            failure: PulseFailure {
                issue: PulseRunIssue::Preview(PreviewError::Halt {
                    reason: HaltReason::UnknownCondition,
                    ..
                }),
                ..
            },
            ..
        })
    ));
    let mut w = world();
    w.countries.get_mut("GER").unwrap().triggers.observed_date = Some(DateLabel::new(1941, 6, 23));
    let mut r = PulseRunner::new(w, &c, vec![sel(0, Schedule::Once(GameHour(0)))]).unwrap();
    assert_eq!(
        r.advance_budgeted(GameHour(0), 1).unwrap().receipts[0].applied,
        1
    );
    assert_eq!(
        r.world().countries["GER"].triggers.observed_date,
        Some(DateLabel::new(1941, 6, 23))
    );

    let mut w = world();
    w.countries.get_mut("FRA").unwrap().triggers.observed_date = Some(DateLabel::new(1940, 1, 1));
    assert!(matches!(
        PulseRunner::new_with_calendar(
            w,
            &c,
            vec![sel(0, Schedule::Once(GameHour(0)))],
            calendar()
        ),
        Err(PlanError::ConflictingDateObservation)
    ));
    let mut w = world();
    let mut state = RuntimeFacts::default();
    state.triggers.scope = Scope::State;
    state.triggers.state.id = Some(7);
    state.triggers.observed_date = Some(DateLabel::new(1940, 1, 1));
    w.states.insert(7, state);
    assert!(matches!(
        PulseRunner::new_with_calendar(w, &c, vec![], calendar()),
        Err(PlanError::ConflictingDateObservation)
    ));
}

#[test]
fn failed_calendar_preview_keeps_prior_commits_and_never_leaks_date() {
    let mut c = PulseCatalog::default();
    c.add_text("failure.txt","on_actions={on_startup={effect={set_country_flag=first}} on_daily_GER={effect={if={limit={date>1941.06.22} set_country_flag=rollback}} effect={unsupported=yes}}}").unwrap();
    let mut r = PulseRunner::new_with_calendar(
        world(),
        &c,
        vec![
            sel(0, Schedule::Once(GameHour(0))),
            sel(
                1,
                Schedule::Repeat {
                    first: GameHour(24),
                    interval_hours: 24,
                    last: GameHour(48),
                },
            ),
        ],
        calendar(),
    )
    .unwrap();
    let PulseRunError::Halted { failure, receipts } =
        r.advance_budgeted(GameHour(48), 4).unwrap_err()
    else {
        panic!("expected halt")
    };
    assert_eq!(receipts.len(), 1);
    assert_eq!(failure.occurrence.due, GameHour(24));
    assert!(matches!(
        failure.issue,
        PulseRunIssue::Preview(PreviewError::Halt {
            effect: 1,
            reason: HaltReason::UnsupportedEffect,
            ..
        })
    ));
    assert_eq!(r.now(), GameHour(24));
    assert!(r.world().countries["GER"].triggers.country.flags["first"]);
    assert!(
        !r.world().countries["GER"]
            .triggers
            .country
            .flags
            .contains_key("rollback")
    );
    no_date(r.world());
    let pending = r.pending_series();
    assert_eq!(
        r.advance_budgeted(GameHour(100), 4),
        Err(PulseRunError::Halted {
            failure,
            receipts: Vec::new()
        })
    );
    assert_eq!(r.pending_series(), pending);
}

#[test]
fn unrepresentable_due_calendar_date_becomes_sticky_halt_without_preview() {
    let mut c = PulseCatalog::default();
    c.add_text(
        "calendar_limit.txt",
        "on_actions={on_startup={effect={set_country_flag=limit}}}",
    )
    .unwrap();
    let bounded = CivilCalendar::new(DateLabel::new(u32::MAX, 12, 31), LeapPolicy::NoLeap).unwrap();
    let mut r = PulseRunner::new_with_calendar(
        world(),
        &c,
        vec![sel(0, Schedule::Once(GameHour(24)))],
        bounded,
    )
    .unwrap();
    assert!(
        r.advance_budgeted(GameHour(23), 1)
            .unwrap()
            .receipts
            .is_empty()
    );
    no_date(r.world());
    let PulseRunError::Halted { failure, receipts } =
        r.advance_budgeted(GameHour(24), 1).unwrap_err()
    else {
        panic!("expected calendar halt")
    };
    assert_eq!(failure.occurrence.due, GameHour(24));
    assert_eq!(
        failure.issue,
        PulseRunIssue::Calendar(TimingError::CalendarDateUnavailable)
    );
    assert!(receipts.is_empty());
    assert!(
        !r.world().countries["GER"]
            .triggers
            .country
            .flags
            .contains_key("limit")
    );
    no_date(r.world());
    assert_eq!(
        r.advance_budgeted(GameHour(100), 2),
        Err(PulseRunError::Halted {
            failure,
            receipts: Vec::new()
        })
    );
}

#[test]
#[ignore = "requires installed original HOI4; read-only rule with deliberately synthetic observations"]
fn exact_original_ger_daily_rule_projects_one_mutation_at_explicit_date() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let path = root.join("common/on_actions/00_on_actions.txt");
    let mut c = PulseCatalog::default();
    c.add_text(&path, &std::fs::read_to_string(&path).unwrap())
        .unwrap();
    let expected = script::parse(RULE).unwrap();
    let matches: Vec<_> = c
        .declarations()
        .iter()
        .enumerate()
        .filter(|(id, d)| {
            d.hook.period == Period::Daily
                && d.hook.tag.as_deref() == Some("GER")
                && d.verified_shape()
                && d.effect_members.len() == 1
                && c.effect_entries(*id, 0) == Some(expected.as_slice())
        })
        .collect();
    assert_eq!(
        matches.len(),
        1,
        "exact on_daily_GER rule not uniquely found"
    );
    let (id, declaration) = matches[0];
    let mut r = PulseRunner::new_with_calendar(
        world(),
        &c,
        vec![sel(
            id,
            Schedule::Repeat {
                first: GameHour(0),
                interval_hours: 24,
                last: GameHour(48),
            },
        )],
        calendar(),
    )
    .unwrap();
    let mut results = Vec::new();
    for (hour, flag) in [(0, false), (24, true), (48, true)] {
        let b = r.advance_budgeted(GameHour(hour), 1).unwrap();
        assert_eq!(b.receipts.len(), 1);
        assert_eq!(b.receipts[0].occurrence.due, GameHour(hour));
        results.push(b.receipts[0].applied);
        assert_eq!(
            r.world().countries["GER"].triggers.country.flags.get(FLAG),
            Some(&flag)
        );
        no_date(r.world());
    }
    assert_eq!(results, [0, 1, 0]);
    assert_eq!(r.pending_series(), 0);
    println!(
        "exact original declaration index={id}, source={:?}, caller civil calendar epoch=1941.06.22, synthetic surrender_progress=.31 and explicit previous flag=false, primitive mutations={results:?}",
        declaration.source
    );
}
