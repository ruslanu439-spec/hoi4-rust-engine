//! Opt-in coverage of individually selected original tagged pulses. Each run
//! starts from freshly cloned observations for precisely one country, with
//! the loaded shared-global map, explicit date and no cross-scope routing.
//! This does not execute an actual campaign or infer original hook dispatch.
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

fn category(applied: usize) -> String {
    if applied == 0 {
        "CompleteNoOp".into()
    } else {
        "CompleteNonzero".into()
    }
}
fn preview_error(e: PreviewError) -> String {
    match e {
        PreviewError::Plan(issue) => format!("Plan::{issue:?}"),
        PreviewError::Halt { reason, .. } => format!("{reason:?}"),
    }
}

#[test]
#[ignore = "requires installed original HOI4; read-only scripts and isolated runtime projections; set HOI4_DIR"]
fn selected_tagged_pulse_execution_coverage_with_explicit_1936_calendar() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let original = RuntimeWorld::load(&root, Date(1936, 1, 1)).unwrap();
    let mut paths: Vec<_> = std::fs::read_dir(root.join("common/on_actions"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("txt")))
        .collect();
    paths.sort();
    let mut catalog = PulseCatalog::default();
    for path in paths {
        catalog
            .add_text(&path, &std::fs::read_to_string(&path).unwrap())
            .unwrap_or_else(|e| panic!("{path:?}: {e:?}"));
    }
    let date = DateLabel::new(1936, 1, 1);
    let calendar = CivilCalendar::new(date, LeapPolicy::Gregorian).unwrap();
    let (mut eligible, mut missing, mut global_changes) = (0, 0, 0);
    let mut legacy = BTreeMap::<String, usize>::new();
    let mut execution = BTreeMap::<String, usize>::new();
    let mut transitions = BTreeMap::<(String, String), usize>::new();
    let mut complete_nonzero = Vec::new();
    for (id, d) in catalog.declarations().iter().enumerate() {
        if !matches!(
            d.hook.period,
            Period::Daily | Period::Weekly | Period::Monthly
        ) {
            continue;
        }
        let Some(tag) = d.hook.tag.as_ref() else {
            continue;
        };
        let label = format!(
            "{:?}_{tag} {}#{}:{} id={id}",
            d.hook.period,
            d.source.path.file_name().unwrap().to_string_lossy(),
            d.source.wrapper,
            d.source.member
        );
        let Some(facts) = original.countries.get(tag) else {
            missing += 1;
            println!("MISSING {label}");
            continue;
        };
        eligible += 1;
        assert_eq!(facts.triggers.observed_date, None);
        let scope = PulseScope::Country(tag.clone());
        let mut preview_facts = facts.clone();
        preview_facts.triggers.observed_date = Some(date);
        let before = match catalog.preview_with_global_flags(
            id,
            &scope,
            &preview_facts,
            &original.global_flags,
        ) {
            Ok(preview) => category(preview.applied),
            Err(e) => preview_error(e),
        };
        let mut isolated = RuntimeWorld::default();
        isolated.countries.insert(tag.clone(), facts.clone());
        isolated.global_flags = original.global_flags.clone();
        let selection = Selection {
            declaration: id,
            scope,
            schedule: Schedule::Once(GameHour(0)),
        };
        let after = match PulseRunner::new_with_calendar(
            isolated,
            &catalog,
            vec![selection],
            calendar,
        ) {
            Ok(mut runner) => {
                let run = runner.advance_budgeted(GameHour(0), 1);
                assert_eq!(runner.world().countries.len(), 1);
                assert!(runner.world().states.is_empty());
                assert_eq!(runner.world().countries[tag].triggers.observed_date, None);
                match run {
                    Ok(batch) => {
                        assert!(batch.reached_end);
                        assert_eq!(batch.receipts.len(), 1);
                        let receipt = &batch.receipts[0];
                        assert_eq!(receipt.occurrence.due, GameHour(0));
                        assert_eq!(receipt.occurrence.declaration, id);
                        let changed = runner.world().global_flags != original.global_flags;
                        if changed {
                            global_changes += 1;
                        }
                        if before.starts_with("Complete") {
                            assert!(
                                !changed,
                                "legacy read-only preview cannot execute a global write"
                            );
                        }
                        if receipt.applied > 0 {
                            complete_nonzero.push(format!(
                                "{label} effects={} branches={} shared_globals_changed={changed}",
                                receipt.applied, receipt.selected_branches
                            ));
                        }
                        category(receipt.applied)
                    }
                    Err(PulseRunError::Halted { failure, receipts }) => {
                        assert!(receipts.is_empty());
                        assert_eq!(runner.world().global_flags, original.global_flags);
                        assert_eq!(runner.world().countries[tag].variables, facts.variables);
                        assert_eq!(
                            runner.world().countries[tag].triggers.country.flags,
                            facts.triggers.country.flags
                        );
                        let issue = match failure.issue {
                            PulseRunIssue::Preview(e) => preview_error(e),
                            other => format!("{other:?}"),
                        };
                        issue
                    }
                    Err(other) => panic!("unexpected bounded single-pulse error: {other:?}"),
                }
            }
            Err(e) => format!("Plan::{e:?}"),
        };
        *legacy.entry(before.clone()).or_default() += 1;
        *execution.entry(after.clone()).or_default() += 1;
        *transitions
            .entry((before.clone(), after.clone()))
            .or_default() += 1;
        if before != after {
            println!("EXECUTION_TRANSITION {label} {before} -> {after}");
        }
    }
    println!(
        "EXECUTION_COVERAGE eligible={eligible} missing={missing} loaded_countries={} catalog_files={} supplied_global_observations={} successful_global_changes={global_changes}",
        original.countries.len(),
        catalog.file_count(),
        original.global_flags.len()
    );
    println!("LEGACY_READ_ONLY_DATE_PREVIEW {legacy:?}");
    println!("ISOLATED_RUNNER_EXECUTION {execution:?}");
    println!("TRANSITIONS {transitions:?}");
    println!("NONZERO_COMPLETES {complete_nonzero:?}");
    assert!(eligible > 0);
    assert_eq!(legacy.values().sum::<usize>(), eligible);
    assert_eq!(execution.values().sum::<usize>(), eligible);
    assert_eq!(transitions.values().sum::<usize>(), eligible);
    assert_eq!(
        complete_nonzero.len(),
        execution.get("CompleteNonzero").copied().unwrap_or(0)
    );
}
