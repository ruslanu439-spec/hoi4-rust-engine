//! Read-only, opt-in projection coverage of exact country-tagged pulse hooks.
//! Every preview starts from the same 1936 facts independently. Never infer
//! automatic firing, global scope, engine ordering, or original game results.
use hoi4_data_engine::{
    effects::HaltReason,
    history::Date,
    on_actions::{Period, PreviewError, PulseCatalog, PulseScope},
    runtime::RuntimeWorld,
    script::{Entry, Value},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

fn assigned(entry: &Entry) -> Option<(&str, &Value)> {
    match entry {
        Entry::Assign { key, value, .. } => Some((key, value)),
        _ => None,
    }
}
fn at_path<'a>(mut entries: &'a [Entry], path: &[usize]) -> Option<&'a Entry> {
    let (last, parents) = path.split_last()?;
    for position in parents {
        entries = match assigned(entries.get(*position)?)?.1 {
            Value::Block(body) => body,
            _ => return None,
        };
    }
    entries.get(*last)
}
fn guard_terms(entry: &Entry) -> BTreeSet<String> {
    fn flatten(entries: &[Entry], result: &mut BTreeSet<String>) {
        for e in entries {
            if let Some((name, value)) = assigned(e) {
                match (name, value) {
                    ("AND" | "OR" | "NOT" | "and" | "or" | "not", Value::Block(b)) => {
                        flatten(b, result)
                    }
                    _ => {
                        result.insert(name.to_owned());
                    }
                }
            }
        }
    }
    let mut terms = BTreeSet::new();
    if let Some((_, Value::Block(body))) = assigned(entry) {
        for e in body {
            if let Some(("limit", Value::Block(limit))) = assigned(e) {
                flatten(limit, &mut terms);
            }
        }
    }
    terms
}

#[test]
#[ignore = "requires installed original HOI4, set HOI4_DIR; read-only independent preview"]
fn exact_country_tagged_pulse_coverage_at_1936_start() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let world = RuntimeWorld::load(&root, Date(1936, 1, 1)).unwrap();
    let mut paths: Vec<_> = std::fs::read_dir(root.join("common/on_actions"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("txt")))
        .collect();
    paths.sort();
    let mut catalog = PulseCatalog::default();
    for path in &paths {
        catalog
            .add_text(path, &std::fs::read_to_string(path).unwrap())
            .unwrap_or_else(|error| panic!("{path:?}: {error:?}"));
    }
    let mut selected = 0;
    let mut missing = 0;
    let mut completed = 0;
    let mut applied_nonzero = 0;
    let mut outcomes: BTreeMap<String, usize> = BTreeMap::new();
    let mut blockers: BTreeMap<(String, String), usize> = BTreeMap::new();
    let mut candidate_guards: BTreeMap<String, usize> = BTreeMap::new();
    let mut first_complete = None;
    let mut first_nonzero = None;
    for (id, declaration) in catalog.declarations().iter().enumerate() {
        if !matches!(
            declaration.hook.period,
            Period::Daily | Period::Weekly | Period::Monthly
        ) {
            continue;
        }
        let Some(tag) = declaration.hook.tag.as_ref() else {
            continue;
        };
        selected += 1;
        let location = format!(
            "{:?}_{tag} {}#{}:{}",
            declaration.hook.period,
            declaration
                .source
                .path
                .file_name()
                .unwrap()
                .to_string_lossy(),
            declaration.source.wrapper,
            declaration.source.member
        );
        let Some(facts) = world.countries.get(tag) else {
            missing += 1;
            *outcomes.entry("MissingCountry".into()).or_default() += 1;
            println!("MISSING {location}");
            continue;
        };
        match catalog.preview(id, &PulseScope::Country(tag.clone()), facts) {
            Ok(preview) => {
                completed += 1;
                if preview.applied > 0 {
                    applied_nonzero += 1;
                }
                *outcomes.entry("Complete".into()).or_default() += 1;
                let record = format!(
                    "{location} id={id} applied={} selected_branches={}",
                    preview.applied, preview.selected_branches
                );
                if first_complete.is_none() {
                    first_complete = Some(record.clone());
                }
                if preview.applied > 0 && first_nonzero.is_none() {
                    first_nonzero = Some(record.clone());
                }
                println!("COMPLETE {record}");
            }
            Err(PreviewError::Plan(issue)) => {
                *outcomes.entry(format!("Plan::{issue:?}")).or_default() += 1;
                println!("PLAN {location} {issue:?}");
            }
            Err(PreviewError::Halt {
                effect,
                member,
                reason,
                path,
            }) => {
                *outcomes.entry(format!("{reason:?}")).or_default() += 1;
                let entry = catalog
                    .effect_entries(id, effect)
                    .and_then(|body| at_path(body, &path));
                let key = entry
                    .and_then(assigned)
                    .map(|(key, _)| key)
                    .unwrap_or("<not-assignment-or-unresolved-path>");
                *blockers
                    .entry((format!("{reason:?}"), key.to_owned()))
                    .or_default() += 1;
                let guards = if reason == HaltReason::UnknownCondition {
                    entry.map(guard_terms).unwrap_or_default()
                } else {
                    BTreeSet::new()
                };
                for guard in &guards {
                    *candidate_guards.entry(guard.clone()).or_default() += 1;
                }
                println!(
                    "HALT {location} effect={effect} member={member} path={path:?} reason={reason:?} key={key} guard_candidates={guards:?}"
                );
            }
        }
    }
    let attempted = selected - missing;
    println!(
        "PULSE_COVERAGE tagged_total={selected} missing_country={missing} attempted={attempted} complete={completed} complete_nonzero_applied={applied_nonzero} countries={} files={}",
        world.countries.len(),
        catalog.file_count()
    );
    println!("OUTCOMES {outcomes:?}");
    println!("FIRST_BLOCKERS {blockers:?}");
    println!(
        "UNKNOWN_GUARD_CANDIDATES (not proof every predicate was unknown) {candidate_guards:?}"
    );
    println!("FIRST_COMPLETE {first_complete:?}");
    println!("FIRST_COMPLETE_NONZERO {first_nonzero:?}");
    assert!(
        attempted > 0,
        "no tagged declaration was attempted against existing country facts"
    );
    assert_eq!(outcomes.values().sum::<usize>(), selected);
    assert!(completed <= attempted && applied_nonzero <= completed);
}

#[test]
#[ignore = "requires installed original HOI4, set HOI4_DIR; compares explicit date observation only"]
fn exact_tagged_pulses_unknown_date_vs_explicit_1936_date() {
    use hoi4_data_engine::{on_actions::Preview, scheduler::DateLabel};
    fn category(result: Result<Preview, PreviewError>) -> String {
        match result {
            Ok(preview) if preview.applied == 0 => "CompleteNoOp".into(),
            Ok(_) => "CompleteNonzero".into(),
            Err(PreviewError::Plan(issue)) => format!("Plan::{issue:?}"),
            Err(PreviewError::Halt { reason, .. }) => format!("{reason:?}"),
        }
    }
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let world = RuntimeWorld::load(&root, Date(1936, 1, 1)).unwrap();
    let mut paths: Vec<_> = std::fs::read_dir(root.join("common/on_actions"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("txt")))
        .collect();
    paths.sort();
    let mut catalog = PulseCatalog::default();
    for path in &paths {
        catalog
            .add_text(path, &std::fs::read_to_string(path).unwrap())
            .unwrap_or_else(|error| panic!("{path:?}: {error:?}"));
    }
    let mut baseline = BTreeMap::<String, usize>::new();
    let mut observed = BTreeMap::<String, usize>::new();
    let mut transitions = BTreeMap::<(String, String), usize>::new();
    let mut new_noops = Vec::new();
    let mut new_nonzero = Vec::new();
    let mut eligible = 0;
    let mut missing = 0;
    for (id, declaration) in catalog.declarations().iter().enumerate() {
        if !matches!(
            declaration.hook.period,
            Period::Daily | Period::Weekly | Period::Monthly
        ) {
            continue;
        }
        let Some(tag) = declaration.hook.tag.as_ref() else {
            continue;
        };
        let Some(facts) = world.countries.get(tag) else {
            missing += 1;
            continue;
        };
        eligible += 1;
        assert_eq!(
            facts.triggers.observed_date, None,
            "data loading is not an explicit runtime date observation"
        );
        let scope = PulseScope::Country(tag.clone());
        let before = category(catalog.preview(id, &scope, facts));
        let mut date_observed = facts.clone();
        date_observed.triggers.observed_date = Some(DateLabel::new(1936, 1, 1));
        let after = category(catalog.preview(id, &scope, &date_observed));
        assert_eq!(facts.triggers.observed_date, None);
        *baseline.entry(before.clone()).or_default() += 1;
        *observed.entry(after.clone()).or_default() += 1;
        *transitions
            .entry((before.clone(), after.clone()))
            .or_default() += 1;
        if before != after {
            let location = format!(
                "{:?}_{tag} {}#{}:{} id={id} {before} -> {after}",
                declaration.hook.period,
                declaration
                    .source
                    .path
                    .file_name()
                    .unwrap()
                    .to_string_lossy(),
                declaration.source.wrapper,
                declaration.source.member
            );
            println!("DATE_TRANSITION {location}");
            if !before.starts_with("Complete") && after == "CompleteNoOp" {
                new_noops.push(location.clone());
            }
            if !before.starts_with("Complete") && after == "CompleteNonzero" {
                new_nonzero.push(location);
            }
        }
    }
    println!(
        "DATE_PULSE_COVERAGE eligible={eligible} missing={missing} baseline={baseline:?} explicit_1936_1_1={observed:?}"
    );
    println!("DATE_TRANSITIONS {transitions:?}");
    println!("NEW_NOOPS {new_noops:?}");
    println!("NEW_NONZERO {new_nonzero:?}");
    assert!(eligible > 0);
    assert_eq!(baseline.values().sum::<usize>(), eligible);
    assert_eq!(observed.values().sum::<usize>(), eligible);
    assert_eq!(transitions.values().sum::<usize>(), eligible);
}
