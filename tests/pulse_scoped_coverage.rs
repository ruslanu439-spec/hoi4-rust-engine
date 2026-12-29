//! Read-only original-data coverage of explicitly selected stock tagged pulses.
//! A fresh full set of observed history facts is supplied for each projection;
//! no actual campaign dispatch, original game execution or additional facts.
use hoi4_data_engine::{
    history::Date,
    on_actions::{
        Period, PreviewError, PulseCatalog, PulseRunError, PulseRunIssue, PulseRunner, PulseScope,
        Schedule, Selection,
    },
    runtime::RuntimeWorld,
    scheduler::{CivilCalendar, DateLabel, GameHour, LeapPolicy},
};
use std::{collections::BTreeMap, path::PathBuf};

fn identical_observations(source: &RuntimeWorld) -> RuntimeWorld {
    RuntimeWorld {
        countries: source.countries.clone(),
        states: source.states.clone(),
        global_flags: source.global_flags.clone(),
        country_diagnostics: source.country_diagnostics.clone(),
        unimplemented_country_commands: source.unimplemented_country_commands,
        unimplemented_state_commands: source.unimplemented_state_commands,
    }
}

#[test]
#[ignore = "requires installed original HOI4; isolated caller-selected literal scope projection only"]
fn original_tagged_pulses_local_vs_literal_scopes() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let original = RuntimeWorld::load(&root, Date(1936, 1, 1)).unwrap();
    let before = format!("{original:?}");
    let mut paths: Vec<_> = std::fs::read_dir(root.join("common/on_actions"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("txt")))
        .collect();
    paths.sort();
    let mut catalog = PulseCatalog::default();
    for path in paths {
        catalog
            .add_text(&path, &std::fs::read_to_string(&path).unwrap())
            .unwrap();
    }
    let calendar = CivilCalendar::new(DateLabel::new(1936, 1, 1), LeapPolicy::Gregorian).unwrap();
    let mut outcomes = [
        BTreeMap::<String, usize>::new(),
        BTreeMap::<String, usize>::new(),
    ];
    let mut transitions = BTreeMap::<(String, String), usize>::new();
    let mut eligible = 0;
    let mut missing = 0;
    for (id, d) in catalog.declarations().iter().enumerate() {
        if !matches!(
            d.hook.period,
            Period::Daily | Period::Weekly | Period::Monthly
        ) {
            continue;
        }
        let Some(tag) = &d.hook.tag else {
            continue;
        };
        if !original.countries.contains_key(tag) {
            missing += 1;
            continue;
        }
        eligible += 1;
        let mut categories = Vec::new();
        for (index, routed) in [false, true].into_iter().enumerate() {
            let selection = Selection {
                declaration: id,
                scope: PulseScope::Country(tag.clone()),
                schedule: Schedule::Once(GameHour(0)),
            };
            let mut runner = PulseRunner::new_with_calendar(
                identical_observations(&original),
                &catalog,
                vec![selection],
                calendar,
            )
            .unwrap();
            if routed {
                runner = runner.with_literal_scope_blocks();
            }
            let category = match runner.advance_budgeted(GameHour(0), 1) {
                Ok(batch) => {
                    assert!(batch.reached_end);
                    assert_eq!(batch.receipts.len(), 1);
                    let receipt = &batch.receipts[0];
                    assert_eq!(receipt.occurrence.declaration, id);
                    if receipt.applied == 0 {
                        assert_eq!(format!("{:?}", runner.world()), before);
                        "CompleteNoOp".to_owned()
                    } else {
                        println!(
                            "NONZERO routed={routed} id={id} tag={tag} applied={} branches={}",
                            receipt.applied, receipt.selected_branches
                        );
                        "CompleteNonzero".to_owned()
                    }
                }
                Err(PulseRunError::Halted { failure, receipts }) => {
                    assert!(receipts.is_empty());
                    assert_eq!(
                        format!("{:?}", runner.world()),
                        before,
                        "failed pulse must leave every scoped fact unchanged"
                    );
                    match failure.issue {
                        PulseRunIssue::Preview(PreviewError::Halt { reason, .. }) => {
                            format!("{reason:?}")
                        }
                        PulseRunIssue::Preview(PreviewError::Plan(issue)) => {
                            format!("Plan::{issue:?}")
                        }
                        other => format!("{other:?}"),
                    }
                }
                Err(other) => panic!("unexpected bounded run failure {other:?}"),
            };
            assert!(
                runner
                    .world()
                    .countries
                    .values()
                    .all(|f| f.triggers.observed_date.is_none())
            );
            assert!(
                runner
                    .world()
                    .states
                    .values()
                    .all(|f| f.triggers.observed_date.is_none())
            );
            *outcomes[index].entry(category.clone()).or_default() += 1;
            categories.push(category);
        }
        if categories[0] != categories[1] {
            println!(
                "SCOPED_TRANSITION {:?}_{tag} id={id}: {} -> {}",
                d.hook.period, categories[0], categories[1]
            );
        }
        *transitions
            .entry((categories[0].clone(), categories[1].clone()))
            .or_default() += 1;
    }
    println!(
        "SCOPED_COVERAGE eligible={eligible} missing={missing} local={:?} literal={:?} transitions={transitions:?}",
        outcomes[0], outcomes[1]
    );
    assert!(eligible > 0);
    assert_eq!(outcomes[0].values().sum::<usize>(), eligible);
    assert_eq!(outcomes[1].values().sum::<usize>(), eligible);
}
