#![allow(unused_imports)]
use hoi4_data_engine::decisions;
use hoi4_data_engine::script;
use hoi4_data_engine::triggers;

use decisions::{
    Catalog, Declaration, DefinitionKind, DiagnosticKind, FileCounts, Gate, GateDeclaration,
};
use std::path::Path;
use triggers::{CountryFacts, Scope, TriggerFacts, Truth};

fn country() -> TriggerFacts {
    TriggerFacts {
        scope: Scope::Country,
        country: CountryFacts {
            tag: Some("GER".to_owned()),
            stability: Some(0.7),
            ..Default::default()
        },
        ..Default::default()
    }
}

#[test]
fn catalog_projects_numeric_fields_and_preserves_expression_ast() {
    let mut catalog = Catalog::default();
    catalog.add_source(
        DefinitionKind::Category,
        Path::new("cats.txt"),
        "general = {}",
    );
    catalog.add_source(
        DefinitionKind::Decision,
        Path::new("defs.txt"),
        "general = {
            local = { cost = 12.5 days_remove = 5 days_re_enable = var:cool days_mission_timeout = 2 complete_effect = { foo = bar } }
            custom = { cost = { value = var:cost } }
            repeated = { cost = 1 cost = 2 }
            malformed = { days_remove > 7 }
        }",
    );
    let local = &catalog.decisions_in("general")["local"][0];
    assert_eq!(local.id, "local");
    assert_eq!(local.category, "general");
    assert_eq!(catalog.categories()["general"][0].id, "general");
    assert_eq!(
        catalog.categories()["general"][0].fields("allowed").count(),
        0
    );
    assert_eq!(local.cost(), Declaration::Literal(12.5));
    assert_eq!(local.days_remove(), Declaration::Literal(5));
    assert_eq!(local.days_re_enable(), Declaration::Unresolved);
    assert_eq!(local.days_mission_timeout(), Declaration::Literal(2));
    assert_eq!(local.fields("complete_effect").count(), 1);
    let custom = &catalog.decisions_in("general")["custom"][0];
    assert_eq!(custom.cost(), Declaration::Unresolved);
    assert_eq!(custom.days_remove(), Declaration::Absent);
    assert_eq!(
        catalog.decisions_in("general")["repeated"][0].cost(),
        Declaration::Unresolved
    );
    assert_eq!(
        catalog.decisions_in("general")["malformed"][0].days_remove(),
        Declaration::Unresolved
    );
}

#[test]
fn evaluates_only_explicit_category_and_decision_triggers() {
    let mut catalog = Catalog::default();
    catalog.add_source(
        DefinitionKind::Category,
        Path::new("a"),
        "general = { allowed = { has_dlc = test } visible = {} }",
    );
    catalog.add_source(DefinitionKind::Decision, Path::new("b"), "general = {
        valid = { allowed = { tag = GER } visible = { always = yes } available = { has_stability > 0.6 } }
        unsupported = { available = { original_tag = GER FROM = { always = yes } } }
        false_visible = { visible = { always = no } }
        malformed = { visible = yes allowed = {} allowed = { always = no } }
    }");
    let mut facts = country();
    let result = catalog.evaluate_gates("general", "valid", &facts).unwrap();
    assert_eq!(result.category_allowed, Truth::Unknown);
    assert_eq!(result.category_visible, Truth::True);
    assert_eq!(result.decision_allowed, Truth::True);
    assert_eq!(result.decision_visible, Truth::True);
    assert_eq!(result.decision_available, Truth::True);
    assert_eq!(result.combined_explicit(), Truth::Unknown);
    facts.dlc.insert("test".into(), false);
    assert_eq!(
        catalog
            .evaluate_gates("general", "valid", &facts)
            .unwrap()
            .combined_explicit(),
        Truth::False
    );
    facts.dlc.insert("test".into(), true);
    assert_eq!(
        catalog
            .evaluate_gates("general", "valid", &facts)
            .unwrap()
            .combined_explicit(),
        Truth::True
    );
    assert_eq!(
        catalog
            .evaluate_gates("general", "unsupported", &facts)
            .unwrap()
            .decision_available,
        Truth::Unknown
    );
    assert_eq!(
        catalog
            .evaluate_gates("general", "false_visible", &facts)
            .unwrap()
            .combined_explicit(),
        Truth::False
    );
    let malformed = catalog
        .evaluate_gates("general", "malformed", &facts)
        .unwrap();
    assert_eq!(malformed.decision_visible, Truth::Unknown);
    assert_eq!(malformed.decision_allowed, Truth::Unknown);
    assert_eq!(
        catalog
            .evaluate_gates("general", "valid", &TriggerFacts::default())
            .unwrap()
            .decision_available,
        Truth::Unknown
    );
    assert!(
        catalog
            .evaluate_gates("general", "not_found", &facts)
            .is_none()
    );
}

#[test]
fn provenance_preserves_duplicates_and_counts_invalid_data() {
    let mut catalog = Catalog::default();
    catalog.add_source(
        DefinitionKind::Category,
        Path::new("a"),
        "general = {} general = {} @esc = 1",
    );
    catalog.add_source(
        DefinitionKind::Decision,
        Path::new("b"),
        "general = { same = {} junk = no } rare = { also = {} }",
    );
    catalog.add_source(
        DefinitionKind::Decision,
        Path::new("c"),
        "general = { same = {} }",
    );
    catalog.add_source(DefinitionKind::Decision, Path::new("bad"), "rare = {");
    catalog.finish_index();
    let counts = catalog.counts();
    assert_eq!(
        counts.categories,
        FileCounts {
            attempted: 1,
            parsed: 1,
            ..Default::default()
        }
    );
    assert_eq!(
        counts.decisions,
        FileCounts {
            attempted: 3,
            parsed: 2,
            ..Default::default()
        }
    );
    assert_eq!(counts.category_definitions, 2);
    assert_eq!(counts.category_ids, 1);
    assert_eq!(counts.decision_definitions, 3);
    assert_eq!(counts.decision_ids, 2);
    assert_eq!(
        catalog.decisions_in("general")["same"][0].source,
        Path::new("b")
    );
    assert_eq!(
        catalog.decisions_in("general")["same"][1].source,
        Path::new("c")
    );
    assert_eq!(
        catalog
            .evaluate_gates("general", "same", &country())
            .unwrap()
            .combined_explicit(),
        Truth::Unknown
    );
    let rare = catalog.evaluate_gates("rare", "also", &country()).unwrap();
    assert_eq!(rare.category_allowed, Truth::Unknown);
    assert_eq!(rare.decision_available, Truth::True);
    assert!(
        catalog
            .diagnostics()
            .iter()
            .any(|d| d.kind == DiagnosticKind::DuplicateCategory)
    );
    assert!(
        catalog
            .diagnostics()
            .iter()
            .any(|d| d.kind == DiagnosticKind::DuplicateDecision)
    );
    assert!(
        catalog
            .diagnostics()
            .iter()
            .any(|d| d.kind == DiagnosticKind::UndeclaredCategory)
    );
    assert!(
        catalog
            .diagnostics()
            .iter()
            .any(|d| d.kind == DiagnosticKind::Parse)
    );
    assert!(
        catalog
            .diagnostics()
            .iter()
            .any(|d| d.kind == DiagnosticKind::Structure)
    );
}

#[test]
fn same_decision_id_in_distinct_categories_does_not_merge() {
    let mut catalog = Catalog::default();
    catalog.add_source(
        DefinitionKind::Category,
        Path::new("one"),
        "first = {} second = {}",
    );
    catalog.add_source(DefinitionKind::Decision, Path::new("two"), "first = { shared = { cost = 1 } } second = { shared = { cost = 2 available = { always = no } } }");
    catalog.finish_index();
    assert!(catalog.diagnostics().is_empty());
    assert_eq!(catalog.counts().decision_ids, 2);
    assert_eq!(
        catalog.decisions_in("first")["shared"][0].cost(),
        Declaration::Literal(1.0)
    );
    assert_eq!(
        catalog.decisions_in("second")["shared"][0].cost(),
        Declaration::Literal(2.0)
    );
    assert_eq!(
        catalog
            .evaluate_gates("first", "shared", &country())
            .unwrap()
            .decision_available,
        Truth::True
    );
    assert_eq!(
        catalog
            .evaluate_gates("second", "shared", &country())
            .unwrap()
            .decision_available,
        Truth::False
    );
    assert!(
        catalog
            .evaluate_gates("First", "shared", &country())
            .is_none()
    );
}

#[test]
#[ignore = "requires HOI4_DIR pointing at an installed original"]
fn audits_original_category_and_decision_files_and_checks_known_fixture() {
    let path = std::env::var_os("HOI4_DIR").expect("HOI4_DIR");
    let catalog = Catalog::load_original(Path::new(&path)).unwrap();
    let counts = catalog.counts();
    println!("{counts:?}; diagnostics={}", catalog.diagnostics().len());
    for (kind, n) in catalog.diagnostic_counts() {
        println!("  {kind:?}: {n}");
    }
    for diagnostic in catalog.diagnostics().iter().take(24) {
        println!("  {diagnostic:?}");
    }
    let mut costs = [0; 3];
    let mut remove = [0; 3];
    let mut re_enable = [0; 3];
    let mut timeout = [0; 3];
    let mut category_gates = [0; 2];
    let mut decision_gates = [0; 3];
    fn bucket<T>(declaration: Declaration<T>) -> usize {
        match declaration {
            Declaration::Absent => 0,
            Declaration::Literal(_) => 1,
            Declaration::Unresolved => 2,
        }
    }
    for definition in catalog.categories().values().flatten() {
        for (i, gate) in [Gate::Allowed, Gate::Visible].into_iter().enumerate() {
            if matches!(definition.gate(gate), GateDeclaration::Block(_)) {
                category_gates[i] += 1;
            }
        }
    }
    for definition in catalog
        .decisions()
        .values()
        .flat_map(|group| group.values().flatten())
    {
        costs[bucket(definition.cost())] += 1;
        remove[bucket(definition.days_remove())] += 1;
        re_enable[bucket(definition.days_re_enable())] += 1;
        timeout[bucket(definition.days_mission_timeout())] += 1;
        for (i, gate) in [Gate::Allowed, Gate::Visible, Gate::Available]
            .into_iter()
            .enumerate()
        {
            if matches!(definition.gate(gate), GateDeclaration::Block(_)) {
                decision_gates[i] += 1;
            }
        }
    }
    println!(
        "declarations [absent, literal, unresolved]: cost={costs:?}; remove={remove:?}; re_enable={re_enable:?}; timeout={timeout:?}"
    );
    println!(
        "gate blocks category [allowed, visible]={category_gates:?}; decisions [allowed, visible, available]={decision_gates:?}"
    );
    assert!(counts.categories.parsed >= 50);
    assert!(counts.decisions.parsed >= 80);
    assert!(counts.category_ids >= 100);
    assert!(counts.decision_ids >= 1500);
    let definition = &catalog.decisions_in("political_actions")["improved_worker_conditions"][0];
    assert_eq!(definition.cost(), Declaration::Literal(100.0));
    assert_eq!(definition.days_remove(), Declaration::Literal(180));
    assert_eq!(definition.days_re_enable(), Declaration::Literal(540));
    let result = catalog
        .evaluate_gates(
            "political_actions",
            "improved_worker_conditions",
            &country(),
        )
        .unwrap();
    assert_eq!(result.decision_visible, Truth::True);
    assert_eq!(result.decision_available, Truth::Unknown);
}

fn preview_catalog(category: &str, definition: &str) -> Catalog {
    let mut catalog = Catalog::default();
    catalog.add_source(DefinitionKind::Category, Path::new("cat"), category);
    catalog.add_source(DefinitionKind::Decision, Path::new("decision"), definition);
    catalog.finish_index();
    catalog
}

fn preview_facts() -> hoi4_data_engine::effects::RuntimeFacts {
    hoi4_data_engine::effects::RuntimeFacts {
        triggers: country(),
        ..Default::default()
    }
}

#[test]
fn free_immediate_complete_effect_preview_does_not_mutate_source() {
    use decisions::ActivationObservation;
    let c = preview_catalog(
        "general={allowed={tag=GER} visible={always=yes}}",
        "general={test={cost=0.0 allowed={tag=GER} available={has_stability>0.6} complete_effect={set_country_flag=first if={limit={has_country_flag=first} add_stability=0.05} set_variable={counter=1}}}}",
    );
    let f = preview_facts();
    let p = c
        .preview_complete_effects(
            "general",
            "test",
            &f,
            ActivationObservation::ConfirmedImmediateUntargetedFree,
        )
        .unwrap();
    assert_eq!(p.gates.combined_explicit(), Truth::True);
    assert_eq!(p.applied, 3);
    assert_eq!(p.selected_branches, 1);
    assert_eq!(p.effect_entries.len(), 3);
    assert_eq!(p.projected_facts.triggers.country.stability, Some(0.75));
    assert_eq!(p.projected_facts.triggers.country.flags["first"], true);
    assert_eq!(p.projected_facts.variables["counter"], 1.0);
    assert_eq!(f.triggers.country.stability, Some(0.7));
    assert!(!f.triggers.country.flags.contains_key("first"));
    assert!(!f.variables.contains_key("counter"));
}

#[test]
fn complete_effect_preview_rejects_missing_observations_and_nonliteral_costs() {
    use decisions::{ActivationObservation as A, PreviewError as E};
    let f = preview_facts();
    for (definition, error) in [
        ("general={test={complete_effect={}}}", E::UnsupportedCost),
        (
            "general={test={cost=2 complete_effect={}}}",
            E::UnsupportedCost,
        ),
        (
            "general={test={cost=var:c complete_effect={}}}",
            E::UnsupportedCost,
        ),
        (
            "general={test={cost=1e-999 complete_effect={}}}",
            E::UnsupportedCost,
        ),
        (
            "general={test={cost=0 cost=0 complete_effect={}}}",
            E::UnsupportedCost,
        ),
        (
            "general={test={cost=0 complete_effect=yes}}",
            E::InvalidEffectBlock,
        ),
        (
            "general={test={cost=0 complete_effect={} complete_effect={}}}",
            E::InvalidEffectBlock,
        ),
        ("general={test={cost=0}}", E::InvalidEffectBlock),
        (
            "general={test={cost=0 days_remove=2 complete_effect={}}}",
            E::UnsupportedDecisionField("days_remove".into()),
        ),
        (
            "general={test={cost=0 target_trigger={} complete_effect={}}}",
            E::UnsupportedDecisionField("target_trigger".into()),
        ),
        (
            "general={test={cost=0 custom_cost_trigger={} complete_effect={}}}",
            E::UnsupportedDecisionField("custom_cost_trigger".into()),
        ),
        (
            "general={test={cost=0 modifier={} complete_effect={}}}",
            E::UnsupportedDecisionField("modifier".into()),
        ),
    ] {
        let c = preview_catalog("general={}", definition);
        assert_eq!(
            c.preview_complete_effects("general", "test", &f, A::ConfirmedImmediateUntargetedFree)
                .unwrap_err(),
            error,
            "{definition}"
        );
    }
    let c = preview_catalog("general={}", "general={test={cost=0 complete_effect={}}}");
    assert_eq!(
        c.preview_complete_effects("general", "test", &f, A::Unconfirmed)
            .unwrap_err(),
        E::UnconfirmedActivation
    );
    let mut missing = f.clone();
    missing.triggers.scope = Scope::Unknown;
    assert_eq!(
        c.preview_complete_effects(
            "general",
            "test",
            &missing,
            A::ConfirmedImmediateUntargetedFree
        )
        .unwrap_err(),
        E::WrongScope
    );
    missing.triggers.scope = Scope::Country;
    missing.triggers.country.tag = None;
    assert_eq!(
        c.preview_complete_effects(
            "general",
            "test",
            &missing,
            A::ConfirmedImmediateUntargetedFree
        )
        .unwrap_err(),
        E::MissingCountryIdentity
    );
}

#[test]
fn complete_effect_preview_rejects_false_unknown_gates_and_duplicate_definitions() {
    use decisions::{ActivationObservation as A, PreviewError as E};
    let f = preview_facts();
    for (category, definition, expected) in [
        (
            "general={visible={has_dlc=test}}",
            "general={test={cost=0 complete_effect={}}}",
            Truth::Unknown,
        ),
        (
            "general={allowed={always=no}}",
            "general={test={cost=0 complete_effect={}}}",
            Truth::False,
        ),
        (
            "general={}",
            "general={test={cost=0 available={has_country_flag=unknown} complete_effect={}}}",
            Truth::Unknown,
        ),
    ] {
        let c = preview_catalog(category, definition);
        let error = c
            .preview_complete_effects("general", "test", &f, A::ConfirmedImmediateUntargetedFree)
            .unwrap_err();
        assert!(matches!(error, E::GateNotTrue(report) if report.combined_explicit() == expected));
    }
    for (category, definition, expected) in [
        (
            "other={}",
            "general={test={cost=0 complete_effect={}}}",
            E::MissingCategory,
        ),
        (
            "general={} general={}",
            "general={test={cost=0 complete_effect={}}}",
            E::AmbiguousCategory,
        ),
        (
            "general={}",
            "general={test={} test={}}",
            E::AmbiguousDecision,
        ),
        ("general={}", "general={other={}}", E::MissingDecision),
    ] {
        let c = preview_catalog(category, definition);
        assert_eq!(
            c.preview_complete_effects("general", "test", &f, A::ConfirmedImmediateUntargetedFree)
                .unwrap_err(),
            expected
        );
    }
}

#[test]
fn unsupported_effect_discards_entire_projection() {
    use decisions::{ActivationObservation as A, PreviewError as E};
    use hoi4_data_engine::effects::HaltReason;
    let c = preview_catalog(
        "general={}",
        "general={test={cost=0 complete_effect={set_country_flag=first do_unknown=yes set_country_flag=late}}}",
    );
    let f = preview_facts();
    assert_eq!(
        c.preview_complete_effects("general", "test", &f, A::ConfirmedImmediateUntargetedFree)
            .unwrap_err(),
        E::EffectHalted {
            reason: HaltReason::UnsupportedEffect,
            path: vec![1]
        }
    );
    assert!(f.triggers.country.flags.is_empty());
}

#[test]
#[ignore = "requires HOI4_DIR pointing at an installed original"]
fn original_free_decision_abstains_when_category_gate_is_not_modeled() {
    use decisions::{ActivationObservation as A, PreviewError as E};
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("HOI4_DIR"));
    let docs = std::fs::read_to_string(root.join("common/decisions/_documentation.md")).unwrap();
    assert!(docs.contains("Scope: THIS = Country"));
    assert!(docs.contains("Checked once per game at start"));
    let c = Catalog::load_original(&root).unwrap();
    let mut f = preview_facts();
    f.triggers.country.tag = Some("FRA".into());
    f.triggers.country.original_tag = Some("FRA".into());
    f.triggers
        .country
        .completed_focuses
        .insert("FRA_intervention_in_spain".into(), true);
    f.triggers
        .country
        .flags
        .insert("FRA_non_military_aid_allowed".into(), true);
    let category = "FRA_spanish_intervention_category";
    let decision = "FRA_ban_non_military_aid";
    assert_eq!(
        c.decisions_in(category)[decision][0].cost(),
        Declaration::Literal(0.0)
    );
    let error = c
        .preview_complete_effects(category, decision, &f, A::ConfirmedImmediateUntargetedFree)
        .unwrap_err();
    assert!(
        matches!(error, E::GateNotTrue(report) if report.category_visible == Truth::Unknown && report.decision_visible == Truth::True)
    );
    assert_eq!(
        f.triggers.country.flags["FRA_non_military_aid_allowed"],
        true
    );
    assert!(
        !f.triggers
            .country
            .flags
            .contains_key("FRA_non_intervention")
    );
}
