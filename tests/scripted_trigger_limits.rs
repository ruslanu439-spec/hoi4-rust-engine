use hoi4_data_engine::{
    effects::{self, HaltReason, RuntimeFacts},
    script::{self, Entry, Value},
    scripted_effects::{ExpansionLimits, OriginTree, ScriptedEffectCatalog},
    scripted_triggers::{PredicatePrepareError, ScriptedTriggerCatalog, TriggerExpansionError},
    triggers::Scope,
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

const EFFECT: &str = "common/scripted_effects/a.txt";
const TRIGGER: &str = "common/scripted_triggers/a.txt";
fn bindings(name: &str, path: &str) -> BTreeMap<String, PathBuf> {
    BTreeMap::from([(name.into(), PathBuf::from(path))])
}

#[test]
fn condition_only_expansion_preserves_spliced_effect_origins_and_opaque_scopes() {
    let mut effects = ScriptedEffectCatalog::default();
    effects.add_text(Path::new(EFFECT),"outer={if={limit={eligible=yes} set_variable={counter=1} if={limit={NOT={eligible=yes}} set_variable={counter=2}}} else={if={limit={eligible=yes} set_variable={counter=3}}} GER={if={limit={eligible=yes} set_variable={counter=4}}}}").unwrap();
    let mut triggers = ScriptedTriggerCatalog::default();
    triggers
        .add_text(
            Path::new(TRIGGER),
            "eligible={has_country_flag=approved always=yes}",
        )
        .unwrap();
    let input = script::parse("outer=yes").unwrap();
    let limits = ExpansionLimits::default();
    let selected_effect = bindings("outer", EFFECT);
    let selected_trigger = bindings("eligible", TRIGGER);
    let expanded = effects.expand(&input, &selected_effect, limits).unwrap();
    let original_usage = expanded.usage();
    let old_origin = expanded.origin_at(&[0, 1]).unwrap().clone();
    let prepared = triggers
        .expand_effect_limits(expanded, &selected_trigger, limits)
        .unwrap();
    let expected=script::parse("if={limit={AND={has_country_flag=approved always=yes}} set_variable={counter=1} if={limit={NOT={AND={has_country_flag=approved always=yes}}} set_variable={counter=2}}} else={if={limit={AND={has_country_flag=approved always=yes}} set_variable={counter=3}}} GER={if={limit={eligible=yes} set_variable={counter=4}}}").unwrap();
    assert_eq!(prepared.expanded.entries, expected);
    assert_eq!(prepared.expanded.origin_at(&[0, 1]), Some(&old_origin));
    assert_eq!(prepared.expanded.usage(), original_usage);
    assert_eq!(
        prepared
            .predicates
            .iter()
            .map(|p| p.limit_path.clone())
            .collect::<Vec<_>>(),
        vec![vec![0, 0], vec![0, 2, 0], vec![1, 0, 0]]
    );
    for predicate in &prepared.predicates {
        assert_eq!(predicate.invocations.len(), 1);
        assert_eq!(predicate.invocations[0].definition.name, "eligible");
    }
    let predicate = prepared.predicate_for_branch(&[0]).unwrap();
    assert_eq!(predicate.limit_path, vec![0, 0]);
    let (_, origin) = prepared.trigger_origin_at(&[0, 0, 0, 0]).unwrap();
    assert_eq!(origin.tree, OriginTree::Invocation(0));
    assert_eq!(origin.path, vec![0]);
    assert!(prepared.predicate_for_branch(&[2, 0]).is_none());
    assert_eq!(
        prepared.usage.calls,
        original_usage.calls
            + prepared
                .predicates
                .iter()
                .map(|p| p.usage.calls)
                .sum::<usize>()
    );
    assert_eq!(
        prepared.usage.entries,
        original_usage.entries
            + prepared
                .predicates
                .iter()
                .map(|p| p.usage.entries)
                .sum::<usize>()
    );
    assert_eq!(
        prepared.usage.text_bytes,
        original_usage.text_bytes
            + prepared
                .predicates
                .iter()
                .map(|p| p.usage.text_bytes)
                .sum::<usize>()
    );
    assert_eq!(prepared.usage.max_call_depth, 2);
    assert_eq!(
        prepared.usage.max_ast_depth,
        prepared
            .predicates
            .iter()
            .map(|p| p.limit_path.len() + p.usage.max_ast_depth)
            .max()
            .unwrap()
            .max(original_usage.max_ast_depth)
    );
    let mut facts = RuntimeFacts::default();
    facts.triggers.scope = Scope::Country;
    facts.triggers.country.flags.insert("approved".into(), true);
    let mut projected = facts.clone();
    // The unchanged GER scope handler eventually halts, but first supported
    // branch mutation on this clone demonstrates the predicate was expanded.
    let halt = effects::execute(&prepared.expanded.entries, &mut projected)
        .halt
        .unwrap();
    assert_eq!(halt.reason, HaltReason::UnsupportedEffect);
    assert_eq!(projected.variables["counter"], 1.0);
    assert!(facts.variables.is_empty());
    let measured = prepared.usage;
    let exact = ExpansionLimits {
        max_calls: measured.calls,
        max_entries: measured.entries,
        max_text_bytes: measured.text_bytes,
        max_call_depth: measured.max_call_depth,
        max_ast_depth: measured.max_ast_depth,
    };
    assert_eq!(
        triggers
            .expand_effect_limits(
                effects.expand(&input, &selected_effect, limits).unwrap(),
                &selected_trigger,
                exact
            )
            .unwrap()
            .usage,
        measured
    );
    let short = ExpansionLimits {
        max_calls: measured.calls - 1,
        ..exact
    };
    assert!(
        triggers
            .expand_effect_limits(
                effects.expand(&input, &selected_effect, limits).unwrap(),
                &selected_trigger,
                short
            )
            .is_err()
    );
    let shallow = ExpansionLimits {
        max_call_depth: 1,
        ..exact
    };
    assert!(
        triggers
            .expand_effect_limits(
                effects.expand(&input, &selected_effect, limits).unwrap(),
                &selected_trigger,
                shallow
            )
            .is_err()
    );
}

#[test]
fn nested_trigger_failure_has_limit_path_and_owned_invocation_ancestry() {
    let mut effects = ScriptedEffectCatalog::default();
    effects
        .add_text(
            Path::new(EFFECT),
            "outer={if={limit={gate=yes} set_variable={x=1}}}",
        )
        .unwrap();
    let mut triggers = ScriptedTriggerCatalog::default();
    triggers
        .add_text(Path::new(TRIGGER), "gate={other=yes} other={always=yes}")
        .unwrap();
    let limits = ExpansionLimits::default();
    let expanded = effects
        .expand(
            &script::parse("outer=yes").unwrap(),
            &bindings("outer", EFFECT),
            limits,
        )
        .unwrap();
    let error = triggers
        .expand_effect_limits(expanded, &bindings("gate", TRIGGER), limits)
        .unwrap_err();
    let PredicatePrepareError::TriggerExpansion {
        limit_path,
        failure,
    } = error
    else {
        panic!("{error:?}")
    };
    assert_eq!(limit_path, vec![0, 0]);
    assert_eq!(failure.active_invocations, vec![0]);
    assert_eq!(failure.invocations[0].definition.name, "gate");
    assert!(
        matches!(failure.error,TriggerExpansionError::UnselectedCall{name,at} if name=="other" && at.tree==OriginTree::Invocation(0)&&at.path==vec![0])
    );
    let mut malformed = effects
        .expand(
            &script::parse("always=yes").unwrap(),
            &BTreeMap::new(),
            limits,
        )
        .unwrap();
    malformed.entries = script::parse("if={limit={gate=yes}} else={limit={gate=yes}}").unwrap();
    assert!(matches!(
        triggers.expand_effect_limits(malformed, &bindings("gate", TRIGGER), limits),
        Err(PredicatePrepareError::MalformedControl { .. })
    ));
    let mut stale = effects
        .expand(
            &script::parse("always=yes").unwrap(),
            &BTreeMap::new(),
            limits,
        )
        .unwrap();
    stale.entries = script::parse("if={limit={gate=yes}}").unwrap();
    assert!(matches!(
        triggers.expand_effect_limits(stale, &bindings("gate", TRIGGER), limits),
        Err(PredicatePrepareError::MissingEffectOrigin { .. })
    ));
}

fn effect_body<'a>(entries: &'a [Entry], hook: &str) -> &'a [Entry] {
    for entry in entries {
        if let Entry::Assign {
            key,
            value: Value::Block(children),
            ..
        } = entry
        {
            if key == hook {
                for child in children {
                    if let Entry::Assign {
                        key,
                        value: Value::Block(body),
                        ..
                    } = child
                    {
                        if key == "effect" {
                            return body;
                        }
                    }
                }
            }
            if key == "on_actions" {
                return effect_body(children, hook);
            }
        }
    }
    panic!("missing effect body");
}

#[test]
#[ignore = "requires local original HOI4 installation via HOI4_DIR"]
fn stock_fra_effect_predicates_preserve_opaque_overlord_and_unknown_halt() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let effects = ScriptedEffectCatalog::load_original(&root).unwrap();
    let triggers = ScriptedTriggerCatalog::load_original(&root).unwrap();
    let original = script::parse(
        &std::fs::read_to_string(root.join("common/on_actions/13_goe_on_actions.txt")).unwrap(),
    )
    .unwrap();
    let body = effect_body(&original, "on_monthly_SYR");
    let chosen_effect = "common/scripted_effects/FRA_scripted_effects.txt";
    let chosen_trigger = "common/scripted_triggers/FRA_scripted_triggers.txt";
    let resolved = effects.resolve(Path::new(chosen_effect), &body[0]).unwrap();
    let limits = ExpansionLimits::default();
    let expanded = effects
        .expand(
            body,
            &bindings("FRA_sync_levant_cosmetic_tag_effect", chosen_effect),
            limits,
        )
        .unwrap();
    let prepared = triggers
        .expand_effect_limits(
            expanded,
            &bindings("is_vichy_france", chosen_trigger),
            limits,
        )
        .unwrap();
    assert_eq!(prepared.expanded.entries, resolved.body);
    assert!(!prepared.predicates.is_empty());
    assert!(prepared.predicates.iter().all(|p| p.invocations.is_empty()));
    let mut facts = RuntimeFacts::default();
    facts.triggers.scope = Scope::Country;
    let halt = effects::execute(&prepared.expanded.entries, &mut facts)
        .halt
        .unwrap();
    assert_eq!(halt.reason, HaltReason::UnknownCondition);
    assert!(prepared.predicate_for_branch(&halt.path).is_some());
    assert_eq!(
        prepared.expanded.origin_at(&halt.path).unwrap().tree,
        OriginTree::Invocation(0)
    );
}

#[test]
fn exact_else_if_limit_can_select_a_known_same_scope_branch() {
    let effects = ScriptedEffectCatalog::default();
    let mut triggers = ScriptedTriggerCatalog::default();
    triggers
        .add_text(Path::new(TRIGGER), "eligible={always=yes}")
        .unwrap();
    let limits = ExpansionLimits::default();
    let body=script::parse("IF={limit={always=no} set_variable={x=1}} ELSE_IF={limit={eligible=yes} set_variable={x=2}} ELSE={set_variable={x=3}}").unwrap();
    let expanded = effects.expand(&body, &BTreeMap::new(), limits).unwrap();
    let prepared = triggers
        .expand_effect_limits(expanded, &bindings("eligible", TRIGGER), limits)
        .unwrap();
    assert_eq!(prepared.predicates.len(), 2);
    assert!(prepared.predicates[0].invocations.is_empty());
    assert_eq!(prepared.predicates[1].limit_path, vec![1, 0]);
    assert_eq!(prepared.predicates[1].invocations.len(), 1);
    let mut facts = RuntimeFacts::default();
    facts.triggers.scope = Scope::Country;
    let report = effects::execute(&prepared.expanded.entries, &mut facts);
    assert!(report.complete());
    assert_eq!(report.applied, 1);
    assert_eq!(facts.variables["x"], 2.0);
}

#[test]
fn hidden_effect_traversal_preserves_origin_but_tooltips_are_opaque() {
    let mut effects = ScriptedEffectCatalog::default();
    effects.add_text(Path::new(EFFECT), "outer={hidden_effect={inner=yes if={limit={eligible=yes} inner=yes}} effect_tooltip={inner=yes if={limit={eligible=yes} inner=yes}} custom_effect_tooltip=KEY GER={hidden_effect={inner=yes}}} inner={set_variable={x=1}}").unwrap();
    let mut triggers = ScriptedTriggerCatalog::default();
    triggers
        .add_text(Path::new(TRIGGER), "eligible={always=yes}")
        .unwrap();
    let selected = BTreeMap::from([
        ("outer".into(), PathBuf::from(EFFECT)),
        ("inner".into(), PathBuf::from(EFFECT)),
    ]);
    let expanded = effects
        .expand(
            &script::parse("outer=yes").unwrap(),
            &selected,
            ExpansionLimits::default(),
        )
        .unwrap();
    let expected = script::parse("hidden_effect={set_variable={x=1} if={limit={eligible=yes} set_variable={x=1}}} effect_tooltip={inner=yes if={limit={eligible=yes} inner=yes}} custom_effect_tooltip=KEY GER={hidden_effect={inner=yes}}").unwrap();
    assert_eq!(expanded.entries, expected);
    assert_eq!(expanded.invocations.len(), 3);
    assert_eq!(expanded.invocations[1].output_parent, vec![0]);
    assert_eq!(expanded.invocations[2].output_parent, vec![0, 1]);
    assert_eq!(
        expanded.origin_at(&[0, 1, 1]).unwrap().tree,
        OriginTree::Invocation(2)
    );
    assert_eq!(
        expanded.origin_at(&[1, 1, 0, 0]).unwrap().tree,
        OriginTree::Invocation(0)
    );
    let prepared = triggers
        .expand_effect_limits(
            expanded,
            &bindings("eligible", TRIGGER),
            ExpansionLimits::default(),
        )
        .unwrap();
    assert_eq!(prepared.predicates.len(), 1);
    assert_eq!(prepared.predicates[0].limit_path, vec![0, 1, 0]);
    assert_eq!(prepared.usage.calls, 4);
    assert_eq!(prepared.usage.max_ast_depth, 5);
    let expected = script::parse("hidden_effect={set_variable={x=1} if={limit={AND={always=yes}} set_variable={x=1}}} effect_tooltip={inner=yes if={limit={eligible=yes} inner=yes}} custom_effect_tooltip=KEY GER={hidden_effect={inner=yes}}").unwrap();
    assert_eq!(prepared.expanded.entries, expected);
    let mut facts = RuntimeFacts::default();
    facts.triggers.scope = Scope::Country;
    let report = effects::execute(&prepared.expanded.entries, &mut facts);
    assert_eq!(report.applied, 2);
    assert_eq!(report.selected_branches, 1);
    let halt = report.halt.unwrap();
    assert_eq!(halt.reason, HaltReason::UnsupportedEffect);
    assert_eq!(halt.path, vec![3]);
    assert_eq!(facts.variables["x"], 1.0);
}

#[test]
fn malformed_hidden_and_tooltip_controls_reject_without_descending_opaque_blocks() {
    let effects = ScriptedEffectCatalog::default();
    for malformed in [
        "hidden_effect=yes",
        "hidden_effect>{set_variable={x=1}}",
        "hidden_effect={else={}}",
        "effect_tooltip=yes",
        "effect_tooltip>{}",
        "custom_effect_tooltip>KEY",
        "custom_effect_tooltip={localization_key=KEY}",
        "custom_effect_tooltip=ROOT.key",
    ] {
        assert!(
            effects
                .expand(
                    &script::parse(malformed).unwrap(),
                    &BTreeMap::new(),
                    ExpansionLimits::default()
                )
                .is_err(),
            "{malformed}"
        );
    }
    let opaque =
        script::parse("effect_tooltip={else={} hidden_effect=yes} GER={hidden_effect=yes}")
            .unwrap();
    let promoted = effects
        .expand(&opaque, &BTreeMap::new(), ExpansionLimits::default())
        .unwrap();
    let trigger = ScriptedTriggerCatalog::default();
    let prepared = trigger
        .expand_effect_limits(promoted, &BTreeMap::new(), ExpansionLimits::default())
        .unwrap();
    assert_eq!(prepared.expanded.entries, opaque);
    assert!(prepared.predicates.is_empty());
}

#[test]
fn wrapper_names_cannot_be_shadowed_or_bypass_expansion_limits() {
    use hoi4_data_engine::scripted_effects::{ExpansionError, ExpansionLimit, ResolveError};
    let mut catalog = ScriptedEffectCatalog::default();
    catalog
        .add_text(
            Path::new(EFFECT),
            "hidden_effect={set_variable={x=99}} effect_tooltip={} custom_effect_tooltip={}",
        )
        .unwrap();
    let limits = ExpansionLimits::default();
    for (name, proper) in [
        ("hidden_effect", "hidden_effect={}"),
        ("effect_tooltip", "effect_tooltip={}"),
        ("custom_effect_tooltip", "custom_effect_tooltip=KEY"),
    ] {
        let call = script::parse(&format!("{name}=yes")).unwrap();
        assert_eq!(
            catalog.resolve(Path::new(EFFECT), &call[0]).unwrap_err(),
            ResolveError::ReservedName
        );
        assert!(matches!(
            catalog.expand(&[], &bindings(name, EFFECT), limits),
            Err(ExpansionError::ReservedBinding { .. })
        ));
        assert!(matches!(
            catalog.expand(&script::parse(proper).unwrap(), &BTreeMap::new(), limits),
            Err(ExpansionError::UnselectedCall { .. })
        ));
    }
    let catalog = ScriptedEffectCatalog::default();
    let too_deep = script::parse("hidden_effect={hidden_effect={set_variable={x=1}}}").unwrap();
    assert!(matches!(
        catalog.expand(
            &too_deep,
            &BTreeMap::new(),
            ExpansionLimits {
                max_ast_depth: 3,
                ..limits
            }
        ),
        Err(ExpansionError::LimitExceeded {
            limit: ExpansionLimit::AstDepth,
            ..
        })
    ));
}

#[test]
fn negative_limit_keeps_combined_effect_trigger_budget_and_origin() {
    let mut effects = ScriptedEffectCatalog::default();
    effects
        .add_text(
            Path::new(EFFECT),
            "outer={if={limit={eligible=no} set_variable={x=1}}}",
        )
        .unwrap();
    let mut triggers = ScriptedTriggerCatalog::default();
    triggers
        .add_text(
            Path::new(TRIGGER),
            "eligible={has_country_flag=approved always=yes}",
        )
        .unwrap();
    let input = script::parse("outer=yes").unwrap();
    let selected_effect = bindings("outer", EFFECT);
    let selected_trigger = bindings("eligible", TRIGGER);
    let limits = ExpansionLimits::default();
    let make = |budget| {
        triggers.expand_effect_limits(
            effects.expand(&input, &selected_effect, limits).unwrap(),
            &selected_trigger,
            budget,
        )
    };
    let prepared = make(limits).unwrap();
    let expected = script::parse(
        "if={limit={NOT={AND={has_country_flag=approved always=yes}}} set_variable={x=1}}",
    )
    .unwrap();
    assert_eq!(prepared.expanded.entries, expected);
    assert_eq!(prepared.predicates.len(), 1);
    assert!(prepared.predicates[0].invocations[0].negated);
    let (_, origin) = prepared.trigger_origin_at(&[0, 0, 0, 0, 0]).unwrap();
    assert_eq!(origin.tree, OriginTree::Invocation(0));
    assert_eq!(origin.path, vec![0]);
    let usage = prepared.usage;
    assert_eq!(usage.calls, 2);
    assert_eq!(usage.max_call_depth, 2);
    assert_eq!(usage.max_ast_depth, 5);
    let exact = ExpansionLimits {
        max_calls: usage.calls,
        max_entries: usage.entries,
        max_text_bytes: usage.text_bytes,
        max_call_depth: usage.max_call_depth,
        max_ast_depth: usage.max_ast_depth,
    };
    assert_eq!(make(exact).unwrap().usage, usage);
    for short in [
        ExpansionLimits {
            max_entries: usage.entries - 1,
            ..exact
        },
        ExpansionLimits {
            max_text_bytes: usage.text_bytes - 1,
            ..exact
        },
        ExpansionLimits {
            max_ast_depth: usage.max_ast_depth - 1,
            ..exact
        },
        ExpansionLimits {
            max_call_depth: usage.max_call_depth - 1,
            ..exact
        },
    ] {
        assert!(make(short).is_err());
    }
    let mut facts = RuntimeFacts::default();
    facts.triggers.scope = Scope::Country;
    let unknown = effects::execute(&prepared.expanded.entries, &mut facts);
    assert_eq!(unknown.halt.unwrap().reason, HaltReason::UnknownCondition);
    assert!(facts.variables.is_empty());
    facts
        .triggers
        .country
        .flags
        .insert("approved".into(), false);
    assert!(effects::execute(&prepared.expanded.entries, &mut facts).complete());
    assert_eq!(facts.variables["x"], 1.0);
}
