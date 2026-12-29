#![allow(unused_imports)]
#![allow(dead_code)]
use hoi4_data_engine::ai_index;
use hoi4_data_engine::script;
use hoi4_data_engine::triggers;

use ai_index::*;
use std::path::Path;
use triggers::{Scope, TriggerFacts, Truth};

#[test]
fn gates_are_separate_conservative_queries() {
    let source = r#"
sample_plan = {
 name = "Sample plan"
 allowed = { original_tag = GER }
 enable = { AND = { is_historical_focus_on = yes has_game_rule = { rule = test option = A } } }
 abort = { OR = { ENG = { has_government = fascism } has_country_flag = stop } }
 enable_reverse = { tag = ENG }
 abort_when_not_enabled = yes
}
unknown_shapes = {
 allowed = yes
 enable = { always = yes }
 enable = { always = no }
}
"#;
    let mut index = AiIndex::default();
    index
        .add_text(AiKind::Plan, Path::new("plans/test.txt"), source)
        .unwrap();
    let plan = index.find(AiKind::Plan, "sample_plan").next().unwrap();
    assert_eq!(plan.name(), Some("Sample plan"));
    assert_eq!(plan.source, Path::new("plans/test.txt"));
    assert_eq!(plan.abort_when_not_enabled(), Some(true));
    let mut facts = AiGateFacts::default();
    assert_eq!(plan.gates(&facts).allowed, Some(Truth::Unknown));
    assert_eq!(plan.gates(&facts).enable, Some(Truth::Unknown));
    facts.triggers = TriggerFacts {
        scope: Scope::Country,
        ..TriggerFacts::default()
    };
    facts.triggers.country.tag = Some("ENG".into());
    facts.original_tag = Some("GER".into());
    facts.historical_focus = Some(true);
    facts.game_rules.insert("test".into(), "A".into());
    facts.triggers.country.flags.insert("stop".into(), false);
    assert_eq!(
        plan.gates(&facts),
        AiGateStatus {
            allowed: Some(Truth::True),
            enable: Some(Truth::True),
            abort: Some(Truth::Unknown),
            enable_reverse: Some(Truth::True),
        }
    );
    let second = index.find(AiKind::Plan, "unknown_shapes").next().unwrap();
    assert_eq!(second.gates(&facts).allowed, Some(Truth::Unknown));
    assert_eq!(second.gates(&facts).enable, Some(Truth::Unknown));
    assert_eq!(second.gates(&facts).abort, None);
    facts.game_rules.insert("test".into(), "B".into());
    facts.triggers.country.flags.insert("stop".into(), true);
    assert_eq!(plan.gates(&facts).enable, Some(Truth::False));
    assert_eq!(plan.gates(&facts).abort, Some(Truth::True));
}

#[test]
fn indexes_literals_without_evaluating_dynamic_values_or_weight_modifiers() {
    let text = r#"
 sample = {
   ai_strategy = { type = research_tech id = aircraft value = -12.50 }
   ai_strategy = { type = role_ratio id = infantry value = var:some_value }
   ai_strategy = { type = attack id = AAA value = @constant value = 5 }
   weight = { factor = 1.0 modifier = { factor = 8 always = no } }
   research = { artillery = 5.5 air = { factor = 12 } artillery = 4 }
   ai_national_focuses = { FOO_BAR conditional = { always = no } FOO_BAZ }
   extra_unknown = { anything = 9 }
 }
 sample = { weight = 3 }
 strange = yes
"#;
    let mut index = AiIndex::default();
    index
        .add_text(AiKind::Plan, Path::new("test.txt"), text)
        .unwrap();
    let defs: Vec<_> = index.find(AiKind::Plan, "sample").collect();
    assert_eq!(defs.len(), 2);
    let params: Vec<_> = defs[0].strategies().collect();
    assert_eq!(params[0].kind, Some("research_tech"));
    assert_eq!(params[0].id, Some("aircraft"));
    assert_eq!(params[0].value_literal, Some(-12.5));
    assert_eq!(params[1].value_literal, None);
    assert_eq!(params[2].value_literal, None);
    let weight: Vec<_> = defs[0].weights().collect();
    assert_eq!(weight[0].literal, Some(1.0));
    assert_eq!(weight[1].literal, None);
    assert_eq!(weight[1].field, "modifier");
    let research: Vec<_> = defs[0].preferences("research").collect();
    assert_eq!(
        research.iter().map(|p| p.literal).collect::<Vec<_>>(),
        [Some(5.5), None, Some(4.0)]
    );
    assert_eq!(
        defs[0].explicit_focuses().collect::<Vec<_>>(),
        ["FOO_BAR", "FOO_BAZ"]
    );
    assert_eq!(defs[1].weights().next().unwrap().literal, Some(3.0));
    assert_eq!(index.unindexed.len(), 1);
    assert!(matches!(&defs[0].raw[6], script::Entry::Assign {key, ..} if key=="extra_unknown"));
}

#[test]
#[ignore = "requires locally installed original HOI4 (HOI4_DIR)"]
fn reads_original_ai_files_and_known_fixtures() {
    let root = std::env::var_os("HOI4_DIR").expect("set HOI4_DIR");
    let index = AiIndex::load_original(Path::new(&root));
    println!(
        "coverage {:?}; diagnostics {:?}",
        index.coverage(),
        index.diagnostics
    );
    assert!(index.coverage()[&AiKind::Strategy].definitions > 900);
    assert!(index.coverage()[&AiKind::Plan].definitions > 300);
    assert!(index.coverage()[&AiKind::Focus].definitions > 60);
    let production = index
        .find(AiKind::Strategy, "ENG_unit_production")
        .next()
        .unwrap();
    assert_eq!(production.source, Path::new("common/ai_strategy/ENG.txt"));
    assert!(production.strategies().any(|a| a.kind == Some("role_ratio")
        && a.id == Some("garrison")
        && a.value_literal == Some(7.0)));
    let plan = index
        .find(AiKind::Plan, "German_historical")
        .next()
        .unwrap();
    assert_eq!(plan.name(), Some("German historical plan"));
    assert!(
        plan.explicit_focuses()
            .any(|name| name == "GER_the_triumphant_will")
    );
    assert!(
        plan.weights()
            .any(|w| w.field == "factor" && w.literal == Some(1.0))
    );
    let focus = index
        .find(AiKind::Focus, "ai_focus_defense_ENG")
        .next()
        .unwrap();
    assert!(
        focus
            .preferences("research")
            .any(|x| x.field == "defensive" && x.literal == Some(5.0))
    );
    let mut facts = AiGateFacts::default();
    facts.triggers.scope = Scope::Country;
    facts.original_tag = Some("ENG".into());
    assert_eq!(production.gates(&facts).allowed, Some(Truth::True));
    assert_eq!(production.gates(&facts).enable, Some(Truth::True));
    assert_eq!(plan.gates(&facts).allowed, Some(Truth::False));
}

#[test]
fn explicit_country_facts_do_not_infer_factions_or_focus_completion() {
    let mut index = AiIndex::default();
    index
        .add_text(
            AiKind::Strategy,
            Path::new("country.txt"),
            r#"
rule = {
 allowed = { has_war = no is_in_faction = yes is_major = no }
 enable = { has_completed_focus = FOO_awake }
 abort = { ENG = { has_war = yes } }
}
"#,
        )
        .unwrap();
    let rule = index.find(AiKind::Strategy, "rule").next().unwrap();
    let mut facts = AiGateFacts::default();
    facts.triggers.scope = Scope::Country;
    facts.at_war = Some(false);
    facts.in_faction = Some(true);
    facts.is_major = Some(false);
    let status = rule.gates(&facts);
    assert_eq!(status.allowed, Some(Truth::True));
    assert_eq!(status.enable, Some(Truth::Unknown));
    assert_eq!(status.abort, Some(Truth::Unknown));
    facts.completed_focuses.insert("FOO_awake".into(), false);
    assert_eq!(rule.gates(&facts).enable, Some(Truth::False));
    facts.completed_focuses.insert("FOO_awake".into(), true);
    assert_eq!(rule.gates(&facts).enable, Some(Truth::True));
    facts.triggers.scope = Scope::State;
    assert_eq!(rule.gates(&facts).allowed, Some(Truth::Unknown));
    assert_eq!(rule.gates(&facts).enable, Some(Truth::Unknown));
}

#[test]
fn malformed_file_is_reported_without_discarding_other_source_files() {
    let mut index = AiIndex::default();
    assert!(
        index
            .add_text(AiKind::Plan, Path::new("bad.txt"), "bad = {")
            .is_err()
    );
    index
        .add_text(AiKind::Plan, Path::new("good.txt"), "good = {}")
        .unwrap();
    let report = index.coverage();
    let coverage = &report[&AiKind::Plan];
    assert_eq!(
        (
            coverage.files_attempted,
            coverage.files_parsed,
            coverage.definitions
        ),
        (2, 1, 1)
    );
    assert_eq!(index.diagnostics.len(), 1);
    assert_eq!(index.diagnostics[0].source, Path::new("bad.txt"));
    assert_eq!(index.find(AiKind::Plan, "good").count(), 1);
}
