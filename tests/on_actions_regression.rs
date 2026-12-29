use hoi4_data_engine::{
    effects::{HaltReason, RuntimeFacts},
    on_actions::*,
    scheduler::GameHour,
    script,
    triggers::Scope,
};
use std::path::PathBuf;

const SAMPLE: &str = r#"
on_actions = {
    on_startup = { effect = { set_country_flag=started } }
    on_daily_GER = {
        effect = { set_variable={step=1} }
        effect = { add_to_variable={step=2} }
    }
    on_daily_GER = { effect = { add_to_variable={step=3} } }
    on_weekly = { effect = { set_country_flag=weekly } }
    on_monthly = { random_events={ 1=unsupported.1 } effect={set_country_flag=monthly} }
    on_daily = { effect = no }
    on_daily = { effect = { set_country_flag=first } effect={ unknown_effect=yes } }
    on_daily = { effect = { set_country_flag=first } effect={ if={limit={has_country_flag=unobserved} set_country_flag=second} } }
    on_state_control_changed = { effect={ unknown=yes } }
}
"#;
fn sample() -> PulseCatalog {
    let mut c = PulseCatalog::default();
    c.add_text("common/on_actions/sample.txt", SAMPLE).unwrap();
    c
}
fn ger() -> PulseScope {
    PulseScope::Country("GER".into())
}
fn facts() -> RuntimeFacts {
    let mut facts = RuntimeFacts::default();
    facts.triggers.scope = Scope::Country;
    facts.triggers.country.tag = Some("GER".into());
    facts
}
fn selection(declaration: usize, schedule: Schedule) -> Selection {
    Selection {
        declaration,
        scope: ger(),
        schedule,
    }
}

#[test]
fn preserves_repeated_hooks_and_effect_members_with_source_locations() {
    let mut c = sample();
    c.add_text(
        "common/on_actions/second.txt",
        "on_actions={ on_daily_GER={effect={ set_country_flag=other }} }",
    )
    .unwrap();
    assert_eq!(c.file_count(), 2);
    assert_eq!(c.other_hooks(), 1);
    let ds = c.declarations();
    assert_eq!(ds.len(), 9);
    assert_eq!(ds[1].hook, ds[2].hook);
    assert_eq!(ds[1].hook, ds[8].hook);
    assert_eq!(ds[1].source.member, 1);
    assert_eq!(ds[2].source.member, 2);
    assert_eq!(
        ds[8].source.path,
        PathBuf::from("common/on_actions/second.txt")
    );
    assert_eq!(ds[1].effect_members, [0, 1]);
    assert_eq!(
        c.effect_entries(1, 0).unwrap(),
        script::parse("set_variable={step=1}").unwrap()
    );
    assert_eq!(
        c.effect_entries(1, 1).unwrap(),
        script::parse("add_to_variable={step=2}").unwrap()
    );
    assert_eq!(ds[4].issues, [ShapeIssue::UnsupportedMember { member: 0 }]);
    assert_eq!(ds[4].effect_members, [1]);
    assert!(c.effect_entries(4, 0).is_some());
    assert!(!ds[5].verified_shape());
    let count = c.declarations().len();
    assert_eq!(
        c.add_text("common/on_actions/sample.txt", SAMPLE),
        Err(IndexError::DuplicatePath)
    );
    assert!(matches!(
        c.add_text(
            "bad.txt",
            "on_actions={on_daily_GER={effect={}} on_daily_NATION={effect={}}}"
        ),
        Err(IndexError::InvalidPulseName { .. })
    ));
    assert!(matches!(
        c.add_text("bad.txt", "bad={}"),
        Err(IndexError::InvalidRoot { .. })
    ));
    assert!(matches!(
        c.add_text("bad.txt", "on_actions={"),
        Err(IndexError::Parse(_))
    ));
    assert_eq!(c.declarations().len(), count);
    assert_eq!(c.file_count(), 2);
}

#[test]
fn explicit_lazy_pulse_plan_has_deterministic_caller_ties_and_checked_bounds() {
    let c = sample();
    let mut plan = PulsePlan::new(
        &c,
        vec![
            selection(
                1,
                Schedule::Repeat {
                    first: GameHour(24),
                    interval_hours: 24,
                    last: GameHour(72),
                },
            ),
            selection(
                3,
                Schedule::Repeat {
                    first: GameHour(48),
                    interval_hours: 168,
                    last: GameHour(216),
                },
            ),
            selection(0, Schedule::Once(GameHour(48))),
            selection(
                1,
                Schedule::Repeat {
                    first: GameHour(u64::MAX - 1),
                    interval_hours: 2,
                    last: GameHour(u64::MAX),
                },
            ),
        ],
    )
    .unwrap();
    assert_eq!(plan.pending_series(), 4);
    assert!(plan.pop_due(GameHour(23)).is_none());
    let mut result = Vec::new();
    while let Some(o) = plan.pop_due(GameHour(216)) {
        result.push((o.due.0, o.selection));
    }
    assert_eq!(
        result,
        [(24, 0), (48, 0), (48, 1), (48, 2), (72, 0), (216, 1)]
    );
    assert_eq!(plan.pending_series(), 1);
    assert_eq!(
        plan.pop_due(GameHour(u64::MAX)).unwrap().due,
        GameHour(u64::MAX - 1)
    );
    assert_eq!(plan.pending_series(), 0);
    assert!(plan.pop_due(GameHour(u64::MAX)).is_none());
    for (declaration, schedule, error) in [
        (
            0,
            Schedule::Repeat {
                first: GameHour(0),
                interval_hours: 24,
                last: GameHour(24),
            },
            PlanError::UnverifiedRecurrence,
        ),
        (4, Schedule::Once(GameHour(1)), PlanError::UnverifiedShape),
        (
            1,
            Schedule::Repeat {
                first: GameHour(2),
                interval_hours: 0,
                last: GameHour(3),
            },
            PlanError::InvalidSchedule,
        ),
        (
            1,
            Schedule::Repeat {
                first: GameHour(3),
                interval_hours: 24,
                last: GameHour(2),
            },
            PlanError::InvalidSchedule,
        ),
    ] {
        assert!(
            matches!(PulsePlan::new(&c, vec![selection(declaration, schedule)]), Err(e) if e == error)
        );
    }
    assert!(matches!(
        PulsePlan::new(
            &c,
            vec![Selection {
                declaration: 1,
                scope: PulseScope::Country("FRA".into()),
                schedule: Schedule::Once(GameHour(1))
            }]
        ),
        Err(PlanError::ScopeMismatch)
    ));
}

#[test]
fn preview_requires_matching_explicit_scope_and_all_blocks_supported() {
    let c = sample();
    let original = facts();
    let projected = c.preview(1, &ger(), &original).unwrap();
    assert_eq!(projected.applied, 2);
    assert_eq!(projected.projected.variables["step"], 3.0);
    assert!(original.variables.is_empty());
    assert!(matches!(
        c.preview(1, &PulseScope::Country("FRA".into()), &original),
        Err(PreviewError::Plan(PlanError::ScopeMismatch))
    ));
    assert!(matches!(
        c.preview(4, &ger(), &original),
        Err(PreviewError::Plan(PlanError::UnverifiedShape))
    ));
    assert!(matches!(
        c.preview(6, &ger(), &original),
        Err(PreviewError::Halt {
            effect: 1,
            member: 1,
            reason: HaltReason::UnsupportedEffect,
            ..
        })
    ));
    assert!(matches!(
        c.preview(7, &ger(), &original),
        Err(PreviewError::Halt {
            effect: 1,
            member: 1,
            reason: HaltReason::UnknownCondition,
            ..
        })
    ));
    assert!(original.triggers.country.flags.is_empty());
    let mut plan = PulsePlan::new(&c, vec![selection(0, Schedule::Once(GameHour(10)))]).unwrap();
    let occurrence = plan.pop_due(GameHour(10)).unwrap();
    assert!(
        plan.preview(&occurrence, &original)
            .unwrap()
            .projected
            .triggers
            .country
            .flags["started"]
    );
    assert!(original.triggers.country.flags.is_empty());
}

#[test]
#[ignore = "read-only check against installed original on_actions; set HOI4_DIR"]
fn installed_pulse_declarations_are_indexed_without_automatic_game_semantics() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let directory = root.join("common/on_actions");
    let docs = std::fs::read_to_string(directory.join("_documentation.md")).unwrap();
    for key in [
        "on_startup",
        "on_daily",
        "on_daily_TAG",
        "on_weekly",
        "on_weekly_TAG",
        "on_monthly",
        "on_monthly_TAG",
    ] {
        assert!(docs.contains(&format!("`{key}`")));
    }
    let mut paths: Vec<_> = std::fs::read_dir(&directory)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "txt"))
        .collect();
    paths.sort();
    let mut catalog = PulseCatalog::default();
    for path in &paths {
        catalog
            .add_text(path, &std::fs::read_to_string(path).unwrap())
            .unwrap_or_else(|e| panic!("{path:?}: {e:?}"));
    }
    assert_eq!(catalog.file_count(), paths.len());
    let ds = catalog.declarations();
    for period in [
        Period::Startup,
        Period::Daily,
        Period::Weekly,
        Period::Monthly,
    ] {
        assert!(ds.iter().any(|d| d.hook.period == period));
    }
    assert!(
        ds.iter()
            .filter(|d| d.hook.period == Period::Startup)
            .count()
            > 1
    );
    let (id, startup) = ds
        .iter()
        .enumerate()
        .find(|(_, d)| {
            d.hook.period == Period::Startup && d.source.path.ends_with("00_on_actions.txt")
        })
        .unwrap();
    assert!(startup.effect_members.len() > 1);
    for effect in 0..startup.effect_members.len() {
        assert!(catalog.effect_entries(id, effect).is_some());
    }
    let result = catalog.preview(id, &ger(), &facts());
    assert!(
        result.is_err(),
        "first original startup must not be silently projected"
    );
    let original_world = hoi4_data_engine::runtime::RuntimeWorld::load(
        &root,
        hoi4_data_engine::history::Date(1936, 1, 1),
    )
    .unwrap();
    let before = original_world.countries["GER"].variables.clone();
    let before_flags = original_world.countries["GER"]
        .triggers
        .country
        .flags
        .clone();
    let mut runner = PulseRunner::new(
        original_world,
        &catalog,
        vec![selection(id, Schedule::Once(GameHour(0)))],
    )
    .unwrap();
    assert!(
        matches!(runner.advance_budgeted(GameHour(0), 1), Err(PulseRunError::Halted { failure: PulseFailure { issue: PulseRunIssue::Preview(_), .. }, receipts }) if receipts.is_empty())
    );
    assert_eq!(runner.world().countries["GER"].variables, before);
    assert_eq!(
        runner.world().countries["GER"].triggers.country.flags,
        before_flags
    );
    assert!(runner.failure().is_some());
    println!(
        "files={} pulses={} verified_shape={} effects={} other_hooks={}",
        catalog.file_count(),
        ds.len(),
        ds.iter().filter(|d| d.verified_shape()).count(),
        ds.iter().map(|d| d.effect_members.len()).sum::<usize>(),
        catalog.other_hooks()
    );
}

fn pulse_world() -> hoi4_data_engine::runtime::RuntimeWorld {
    let mut world = hoi4_data_engine::runtime::RuntimeWorld::default();
    let mut german = facts();
    german.variables.insert("step".into(), 0.0);
    world.countries.insert("GER".into(), german);
    let mut french = facts();
    french.triggers.country.tag = Some("FRA".into());
    world.countries.insert("FRA".into(), french);
    world
}

#[test]
fn runner_commits_explicit_repeated_pulses_and_resumes_at_caller_ties() {
    let mut c = PulseCatalog::default();
    c.add_text(
        "fixture.txt",
        r#"on_actions={
        on_daily_GER={effect={add_to_variable={step=1}}}
        on_weekly_GER={effect={set_variable={step=10}}}
        on_startup={effect={set_country_flag=started}}
    }"#,
    )
    .unwrap();
    let mut r = PulseRunner::new(
        pulse_world(),
        &c,
        vec![
            selection(
                0,
                Schedule::Repeat {
                    first: GameHour(24),
                    interval_hours: 24,
                    last: GameHour(72),
                },
            ),
            selection(1, Schedule::Once(GameHour(48))),
            selection(2, Schedule::Once(GameHour(0))),
        ],
    )
    .unwrap();
    assert!(matches!(
        r.advance_budgeted(GameHour(72), 0),
        Err(PulseRunError::ZeroBudget)
    ));
    assert_eq!(r.now(), GameHour(0));
    let first = r.advance_budgeted(GameHour(72), 2).unwrap();
    assert_eq!(
        first
            .receipts
            .iter()
            .map(|x| (x.occurrence.due.0, x.occurrence.selection))
            .collect::<Vec<_>>(),
        [(0, 2), (24, 0)]
    );
    assert!(!first.reached_end);
    assert_eq!(r.now(), GameHour(24));
    assert_eq!(r.world().countries["GER"].variables["step"], 1.0);
    let tied = r.advance_budgeted(GameHour(72), 1).unwrap();
    assert_eq!(tied.receipts[0].occurrence.selection, 0);
    assert_eq!(r.now(), GameHour(48));
    assert!(!tied.reached_end);
    assert_eq!(r.world().countries["GER"].variables["step"], 2.0);
    assert!(matches!(
        r.advance_budgeted(GameHour(47), 1),
        Err(PulseRunError::Backwards { .. })
    ));
    let next = r.advance_budgeted(GameHour(48), 1).unwrap();
    assert_eq!(next.receipts[0].occurrence.selection, 1);
    assert_eq!(r.world().countries["GER"].variables["step"], 10.0);
    assert!(next.reached_end);
    let last = r.advance_budgeted(GameHour(100), 1).unwrap();
    assert_eq!(last.receipts[0].occurrence.due, GameHour(72));
    assert_eq!(last.receipts[0].applied, 1);
    assert!(last.reached_end);
    assert_eq!(r.now(), GameHour(100));
    assert_eq!(r.pending_series(), 0);
    assert_eq!(r.world().countries["GER"].variables["step"], 11.0);
    assert!(r.world().countries["GER"].triggers.country.flags["started"]);
    assert!(r.world().countries["FRA"].variables.is_empty());
    assert!(
        r.advance_budgeted(GameHour(101), 2)
            .unwrap()
            .receipts
            .is_empty()
    );
}

#[test]
fn runner_rolls_back_failed_occurrence_keeps_prior_commits_and_halts_stickily() {
    let c = sample();
    let mut r = PulseRunner::new(
        pulse_world(),
        &c,
        vec![
            selection(0, Schedule::Once(GameHour(0))),
            selection(
                6,
                Schedule::Repeat {
                    first: GameHour(24),
                    interval_hours: 24,
                    last: GameHour(48),
                },
            ),
            selection(3, Schedule::Once(GameHour(24))),
        ],
    )
    .unwrap();
    let PulseRunError::Halted { failure, receipts } =
        r.advance_budgeted(GameHour(100), 4).unwrap_err()
    else {
        panic!("expected halt")
    };
    assert_eq!(receipts.len(), 1);
    assert_eq!(receipts[0].occurrence.selection, 0);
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
    let german = &r.world().countries["GER"];
    assert!(german.triggers.country.flags["started"]);
    assert!(!german.triggers.country.flags.contains_key("first"));
    assert!(!german.triggers.country.flags.contains_key("weekly"));
    let pending = r.pending_series();
    assert_eq!(r.failure(), Some(&failure));
    assert_eq!(
        r.advance_budgeted(GameHour(1000), usize::MAX),
        Err(PulseRunError::Halted {
            failure,
            receipts: Vec::new()
        })
    );
    assert_eq!(r.pending_series(), pending);
    assert_eq!(r.now(), GameHour(24));
}

#[test]
fn runner_projects_explicit_state_only_and_errors_for_missing_scope() {
    let mut c = PulseCatalog::default();
    c.add_text(
        "state.txt",
        "on_actions={on_startup={effect={set_state_flag=start}}}",
    )
    .unwrap();
    let mut world = pulse_world();
    let mut state = RuntimeFacts::default();
    state.triggers.scope = Scope::State;
    state.triggers.state.id = Some(78);
    world.states.insert(78, state);
    let mut r = PulseRunner::new(
        world,
        &c,
        vec![
            Selection {
                declaration: 0,
                scope: PulseScope::State(78),
                schedule: Schedule::Once(GameHour(3)),
            },
            Selection {
                declaration: 0,
                scope: PulseScope::State(79),
                schedule: Schedule::Once(GameHour(5)),
            },
        ],
    )
    .unwrap();
    let PulseRunError::Halted { failure, receipts } =
        r.advance_budgeted(GameHour(10), 5).unwrap_err()
    else {
        panic!("expected missing scope")
    };
    assert_eq!(failure.issue, PulseRunIssue::MissingScope);
    assert_eq!(failure.occurrence.scope, PulseScope::State(79));
    assert_eq!(receipts.len(), 1);
    assert!(r.world().states[&78].state_flags["start"]);
    assert!(!r.world().states.contains_key(&79));
    assert!(r.world().countries["GER"].triggers.country.flags.is_empty());
}
