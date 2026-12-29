use hoi4_data_engine::{
    decisions::{
        ActivationObservation, Catalog, Declaration, DefinitionKind, PaidActivationObservation,
        PaidPreviewError, PoliticalPowerCharge, PreviewError,
    },
    effects::{HaltReason, RuntimeFacts},
    triggers::{Scope, Truth},
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

fn catalog(category: &str, definition: &str) -> Catalog {
    let mut c = Catalog::default();
    c.add_source(DefinitionKind::Category, Path::new("cat"), category);
    c.add_source(DefinitionKind::Decision, Path::new("defs"), definition);
    c.finish_index();
    c
}
fn facts(pp: Option<f64>) -> RuntimeFacts {
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::Country;
    f.triggers.country.tag = Some("GER".into());
    f.country_political_power = pp;
    f
}
fn observed(charge: PoliticalPowerCharge) -> PaidActivationObservation {
    PaidActivationObservation::ConfirmedImmediateUntargetedPoliticalPower { charge }
}

#[test]
fn observed_effective_charge_precedes_supported_effects_and_uses_runtime_gates() {
    let c = catalog(
        "general={allowed={tag=GER} visible={has_global_flag=world_ready}}",
        "general={test={cost=10.125 available={check_variable={ready=1}} complete_effect={add_political_power=1975 if={limit={has_global_flag=world_ready check_variable={ready=1}} set_country_flag=paid}}}}",
    );
    let mut f = facts(Some(30.5));
    f.variables.insert("ready".into(), 1.0);
    let globals = BTreeMap::from([("world_ready".into(), true)]);
    let p = c
        .preview_paid_complete_effects(
            "general",
            "test",
            &f,
            observed(PoliticalPowerCharge::Observed(9.25)),
            Some(&globals),
        )
        .unwrap();
    assert_eq!(p.gates.combined_explicit(), Truth::True);
    assert_eq!(p.payment.declared_cost_milli, 10125);
    assert_eq!(p.payment.effective_cost_milli, 9250);
    assert_eq!(p.payment.before_payment_milli, 30500);
    assert_eq!(p.payment.after_payment_milli, 21250);
    // A 1975 point gain would exceed the stock cap BEFORE payment.
    assert_eq!(p.projected_facts.country_political_power, Some(1996.25));
    assert_eq!((p.applied, p.selected_branches), (2, 1));
    assert_eq!(p.projected_facts.triggers.country.flags["paid"], true);
    assert_eq!(f.country_political_power, Some(30.5));
    assert!(f.triggers.country.flags.is_empty());
    assert_eq!(globals["world_ready"], true);
}

#[test]
fn declaration_match_and_exact_affordability_do_not_change_legacy_api() {
    let c = catalog(
        "general={}",
        "general={test={cost=50 complete_effect={}} free={cost=0 complete_effect={}}}",
    );
    let f = facts(Some(50.0));
    let p = c
        .preview_paid_complete_effects(
            "general",
            "test",
            &f,
            observed(PoliticalPowerCharge::ConfirmedDeclared),
            None,
        )
        .unwrap();
    assert_eq!(p.projected_facts.country_political_power, Some(0.0));
    assert_eq!(p.payment.effective_cost_milli, 50000);
    assert_eq!(
        c.preview_complete_effects(
            "general",
            "test",
            &f,
            ActivationObservation::ConfirmedImmediateUntargetedFree
        )
        .unwrap_err(),
        PreviewError::UnsupportedCost
    );
    assert_eq!(
        c.preview_paid_complete_effects(
            "general",
            "free",
            &f,
            observed(PoliticalPowerCharge::ConfirmedDeclared),
            None
        )
        .unwrap_err(),
        PaidPreviewError::Preview(PreviewError::UnsupportedCost)
    );
    assert_eq!(
        c.preview_complete_effects(
            "general",
            "free",
            &f,
            ActivationObservation::ConfirmedImmediateUntargetedFree
        )
        .unwrap()
        .projected_facts
        .country_political_power,
        Some(50.0)
    );
}

#[test]
fn rejects_unknown_dynamic_inexact_charge_and_balance_without_mutation() {
    use PaidPreviewError as E;
    let f = facts(Some(100.0));
    for cost in [
        "cost=0",
        "cost=-3",
        "cost=var:cost",
        "cost={value=2}",
        "cost=1e-999",
        "cost=1.0001",
        "cost=2 cost=3",
        "",
    ] {
        let c = catalog(
            "general={}",
            &format!("general={{test={{{cost} complete_effect={{}}}}}}"),
        );
        assert_eq!(
            c.preview_paid_complete_effects(
                "general",
                "test",
                &f,
                observed(PoliticalPowerCharge::ConfirmedDeclared),
                None
            )
            .unwrap_err(),
            E::Preview(PreviewError::UnsupportedCost),
            "{cost}"
        );
        assert_eq!(f.country_political_power, Some(100.0));
    }
    let c = catalog("general={}", "general={test={cost=20 complete_effect={}}}");
    assert_eq!(
        c.preview_paid_complete_effects(
            "general",
            "test",
            &f,
            PaidActivationObservation::Unconfirmed,
            None
        )
        .unwrap_err(),
        E::Preview(PreviewError::UnconfirmedActivation)
    );
    assert_eq!(
        c.preview_paid_complete_effects(
            "general",
            "test",
            &f,
            observed(PoliticalPowerCharge::Unknown),
            None
        )
        .unwrap_err(),
        E::UnknownEffectiveCost
    );
    for cost in [0.0, -1.0, 0.0001, f64::NAN, f64::INFINITY] {
        assert_eq!(
            c.preview_paid_complete_effects(
                "general",
                "test",
                &f,
                observed(PoliticalPowerCharge::Observed(cost)),
                None
            )
            .unwrap_err(),
            E::InvalidEffectiveCost
        );
    }
    assert_eq!(
        c.preview_paid_complete_effects(
            "general",
            "test",
            &facts(None),
            observed(PoliticalPowerCharge::ConfirmedDeclared),
            None
        )
        .unwrap_err(),
        E::MissingPoliticalPower
    );
    for balance in [0.0001, 2000.001, -500.001, f64::NAN, f64::INFINITY] {
        assert_eq!(
            c.preview_paid_complete_effects(
                "general",
                "test",
                &facts(Some(balance)),
                observed(PoliticalPowerCharge::ConfirmedDeclared),
                None
            )
            .unwrap_err(),
            E::InvalidPoliticalPower
        );
    }
    let insufficient = facts(Some(19.999));
    assert_eq!(
        c.preview_paid_complete_effects(
            "general",
            "test",
            &insufficient,
            observed(PoliticalPowerCharge::ConfirmedDeclared),
            None
        )
        .unwrap_err(),
        E::InsufficientPoliticalPower {
            available_milli: 19999,
            required_milli: 20000
        }
    );
    assert_eq!(insufficient.country_political_power, Some(19.999));
}

#[test]
fn unknown_false_and_unsupported_effect_rollback_charge_projection() {
    use PaidPreviewError as E;
    let mut f = facts(Some(100.0));
    f.variables.insert("ready".into(), 1.0);
    let c = catalog(
        "general={visible={has_global_flag=ready}}",
        "general={test={cost=20 available={check_variable={ready=1}} complete_effect={set_country_flag=started unsupported=yes}}}",
    );
    let error = c
        .preview_paid_complete_effects(
            "general",
            "test",
            &f,
            observed(PoliticalPowerCharge::ConfirmedDeclared),
            None,
        )
        .unwrap_err();
    assert!(
        matches!(error,E::Preview(PreviewError::GateNotTrue(g)) if g.combined_explicit()==Truth::Unknown)
    );
    let mut globals = BTreeMap::from([("ready".into(), false)]);
    let error = c
        .preview_paid_complete_effects(
            "general",
            "test",
            &f,
            observed(PoliticalPowerCharge::ConfirmedDeclared),
            Some(&globals),
        )
        .unwrap_err();
    assert!(
        matches!(error,E::Preview(PreviewError::GateNotTrue(g)) if g.combined_explicit()==Truth::False)
    );
    globals.insert("ready".into(), true);
    assert_eq!(
        c.preview_paid_complete_effects(
            "general",
            "test",
            &f,
            observed(PoliticalPowerCharge::ConfirmedDeclared),
            Some(&globals)
        )
        .unwrap_err(),
        E::Preview(PreviewError::EffectHalted {
            reason: HaltReason::UnsupportedEffect,
            path: vec![1]
        })
    );
    assert_eq!(f.country_political_power, Some(100.0));
    assert!(f.triggers.country.flags.is_empty());
    let timed = catalog(
        "general={}",
        "general={test={cost=20 days_remove=5 complete_effect={}}}",
    );
    assert_eq!(
        timed
            .preview_paid_complete_effects(
                "general",
                "test",
                &f,
                observed(PoliticalPowerCharge::ConfirmedDeclared),
                None
            )
            .unwrap_err(),
        E::Preview(PreviewError::UnsupportedDecisionField("days_remove".into()))
    );
}

#[test]
#[ignore = "requires installed original HOI4; set HOI4_DIR"]
fn installed_generic_decision_cost_evidence_and_unknown_stock_gate_abstention() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("HOI4_DIR"));
    let tutorial =
        std::fs::read_to_string(root.join("localisation/english/tutorial_l_english.yml")).unwrap();
    let interface =
        std::fs::read_to_string(root.join("localisation/english/decisions_l_english.yml")).unwrap();
    let defines = std::fs::read_to_string(root.join("common/defines/00_defines.lua")).unwrap();
    assert!(tutorial.contains("Making decisions costs \u{00a3}pol_power"));
    assert!(
        interface.contains("DECISION_COST_DESC:")
            && interface.contains("It costs \u{00a3}pol_power")
    );
    assert!(defines.contains("POLITICAL_POWER_LOWER_CAP = -500.0"));
    assert!(defines.contains("POLITICAL_POWER_UPPER_CAP = 2000.0"));
    let c = Catalog::load_original(&root).unwrap();
    let cat = "democratic_on_the_rise";
    let definition = "prepare_for_democratic_civil_war";
    assert_eq!(
        c.decisions_in(cat)[definition][0].cost(),
        Declaration::Literal(50.0)
    );
    let mut f = facts(Some(100.0));
    f.triggers.country.original_tag = Some("GER".into());
    f.triggers.country.controlled_state_count = Some(5);
    let error = c
        .preview_paid_complete_effects(
            cat,
            definition,
            &f,
            observed(PoliticalPowerCharge::ConfirmedDeclared),
            None,
        )
        .unwrap_err();
    assert!(
        matches!(error,PaidPreviewError::Preview(PreviewError::GateNotTrue(g)) if g.decision_available==Truth::Unknown)
    );
    assert_eq!(f.country_political_power, Some(100.0));
    assert!(f.triggers.country.flags.is_empty());
}
