use hoi4_data_engine::{
    effects::{self, HaltReason, RuntimeFacts},
    script::{self, Entry, Value},
    scripted_effects::{
        ExpansionError, ExpansionLimit, ExpansionLimits, OriginTree, ScriptedEffectCatalog,
    },
    triggers::Scope,
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

const A: &str = "common/scripted_effects/a.txt";
const B: &str = "common/scripted_effects/b.txt";

fn binds(items: &[(&str, &str)]) -> BTreeMap<String, PathBuf> {
    items
        .iter()
        .map(|(name, path)| ((*name).into(), PathBuf::from(path)))
        .collect()
}

#[test]
fn nested_selected_expansion_retains_source_and_output_coordinates() {
    let mut cat = ScriptedEffectCatalog::default();
    cat.add_text(
        Path::new(A),
        "outer={set_variable={counter=1} inner=yes add_to_variable={counter=3}}",
    )
    .unwrap();
    cat.add_text(Path::new(B), "inner={add_to_variable={counter=2}}")
        .unwrap();
    let input = script::parse("outer=yes outer=yes").unwrap();
    let expanded = cat
        .expand(
            &input,
            &binds(&[("outer", A), ("inner", B)]),
            ExpansionLimits::default(),
        )
        .unwrap();
    assert_eq!(expanded.entries, script::parse("set_variable={counter=1} add_to_variable={counter=2} add_to_variable={counter=3} set_variable={counter=1} add_to_variable={counter=2} add_to_variable={counter=3}").unwrap());
    assert_eq!(expanded.invocations.len(), 4);
    assert_eq!(expanded.invocations[0].site.tree, OriginTree::Input);
    assert_eq!(expanded.invocations[0].site.path, vec![0]);
    assert_eq!(expanded.invocations[0].output_range, 0..3);
    assert_eq!(expanded.invocations[1].site.tree, OriginTree::Invocation(0));
    assert_eq!(expanded.invocations[1].site.path, vec![1]);
    assert_eq!(expanded.invocations[1].output_range, 1..2);
    assert_eq!(expanded.invocations[3].definition.path, PathBuf::from(B));
    let origin = expanded.origin_at(&[1]).unwrap();
    assert_eq!(origin.tree, OriginTree::Invocation(1));
    assert_eq!(origin.path, vec![0]);
    let nested = expanded.origin_at(&[1, 0]).unwrap();
    assert_eq!(nested.tree, OriginTree::Invocation(1));
    assert_eq!(nested.path, vec![0, 0]);
    let mut facts = RuntimeFacts::default();
    facts.triggers.scope = Scope::Country;
    facts.variables.insert("counter".into(), 42.0);
    let mut draft = facts.clone();
    assert!(effects::execute(&expanded.entries, &mut draft).complete());
    assert_eq!(draft.variables["counter"], 6.0);
    assert_eq!(facts.variables["counter"], 42.0);
    assert_eq!(input, script::parse("outer=yes outer=yes").unwrap());
}

#[test]
fn branch_lists_expand_but_predicates_and_unknown_scope_operands_stay_exact() {
    let mut cat = ScriptedEffectCatalog::default();
    cat.add_text(
        Path::new(A),
        "selected={set_variable={counter=1}} empty={} invalid={else={selected=yes}}",
    )
    .unwrap();
    let selections = binds(&[("selected", A), ("empty", A)]);
    let input=script::parse("IF={selected=yes limit={selected=yes} selected=yes} ELSE_IF={limit={always=no} empty=yes} ELSE={empty=yes} GER={selected=yes} set_variable={selected=yes}").unwrap();
    let expanded = cat
        .expand(&input, &selections, ExpansionLimits::default())
        .unwrap();
    let expected=script::parse("IF={set_variable={counter=1} limit={selected=yes} set_variable={counter=1}} ELSE_IF={limit={always=no}} ELSE={} GER={selected=yes} set_variable={selected=yes}").unwrap();
    assert_eq!(expanded.entries, expected);
    assert_eq!(expanded.invocations.len(), 4);
    let predicate = expanded.origin_at(&[0, 1, 0]).unwrap();
    assert_eq!(predicate.tree, OriginTree::Input);
    assert_eq!(predicate.path, vec![0, 1, 0]);
    assert_eq!(expanded.origin_at(&[3, 0]).unwrap().tree, OriginTree::Input);
    for malformed in [
        "if={limit={always=yes}} empty=yes else={selected=yes}",
        "if={limit={always=yes} else={selected=yes}}",
        "if={limit={always=yes} limit={always=no} selected=yes}",
        "if={LIMIT={always=yes} selected=yes}",
        "else={empty=yes}",
        "if={limit={always=yes}} else={empty=yes} else_if={limit={always=yes} selected=yes}",
    ] {
        assert!(
            matches!(
                cat.expand(
                    &script::parse(malformed).unwrap(),
                    &selections,
                    ExpansionLimits::default()
                ),
                Err(ExpansionError::MalformedControl { .. })
            ),
            "{malformed}"
        );
    }
    assert!(matches!(
        cat.expand(
            &script::parse("invalid=yes").unwrap(),
            &binds(&[("invalid", A)]),
            ExpansionLimits::default()
        ),
        Err(ExpansionError::MalformedControl { .. })
    ));
}

#[test]
fn unselected_dynamic_and_ambiguous_calls_fail_closed() {
    let mut cat = ScriptedEffectCatalog::default();
    cat.add_text(Path::new(A), "selected={set_variable={x=1}} dup={} dup={} parameter={set_variable={x=$ARG$}} set_variable={} if={}").unwrap();
    let empty = BTreeMap::new();
    assert!(matches!(
        cat.expand(
            &script::parse("selected=yes").unwrap(),
            &empty,
            ExpansionLimits::default()
        ),
        Err(ExpansionError::UnselectedCall { .. })
    ));
    for malformed in [
        "selected=no",
        "selected={argument=1}",
        "selected>yes",
        "selected",
    ] {
        assert!(
            matches!(
                cat.expand(
                    &script::parse(malformed).unwrap(),
                    &binds(&[("selected", A)]),
                    ExpansionLimits::default()
                ),
                Err(ExpansionError::InvalidCall { .. })
            ),
            "{malformed}"
        );
    }
    for binding in ["set_variable", "if"] {
        assert!(matches!(
            cat.expand(&[], &binds(&[(binding, A)]), ExpansionLimits::default()),
            Err(ExpansionError::ReservedBinding { .. })
        ));
    }
    for binding in ["dup", "parameter", "missing"] {
        assert!(matches!(
            cat.expand(&[], &binds(&[(binding, A)]), ExpansionLimits::default()),
            Err(ExpansionError::Resolution { .. })
        ));
    }
    assert!(matches!(
        cat.expand(
            &script::parse("var:effect=yes").unwrap(),
            &empty,
            ExpansionLimits::default()
        ),
        Err(ExpansionError::DynamicCall { .. })
    ));
    // Unknown plain effects and opaque scopes are not guessed as scripted
    // declarations; they remain unchanged for the existing executor to halt.
    let input = script::parse("unknown_effect=yes GER={selected=yes}").unwrap();
    let expanded = cat
        .expand(&input, &empty, ExpansionLimits::default())
        .unwrap();
    assert_eq!(expanded.entries, input);
    let mut facts = RuntimeFacts::default();
    assert_eq!(
        effects::execute(&expanded.entries, &mut facts)
            .halt
            .unwrap()
            .reason,
        HaltReason::UnsupportedEffect
    );
}

#[test]
fn recursive_explosion_empty_calls_and_ast_limits_are_rejected() {
    let mut cat = ScriptedEffectCatalog::default();
    cat.add_text(Path::new(A), "a={b=yes} b={a=yes} self_ref={self_ref=yes} empty={} two={empty=yes empty=yes} leaves={set_variable={x=1} set_variable={y=2}}").unwrap();
    let limits = ExpansionLimits::default();
    assert!(matches!(
        cat.expand(
            &script::parse("a=yes").unwrap(),
            &binds(&[("a", A), ("b", A)]),
            limits
        ),
        Err(ExpansionError::Cycle { .. })
    ));
    assert!(matches!(
        cat.expand(
            &script::parse("self_ref=yes").unwrap(),
            &binds(&[("self_ref", A)]),
            limits
        ),
        Err(ExpansionError::Cycle { .. })
    ));
    for (input, selections, limited, kind) in [
        (
            "empty=yes empty=yes",
            binds(&[("empty", A)]),
            ExpansionLimits {
                max_calls: 1,
                ..limits
            },
            ExpansionLimit::Calls,
        ),
        (
            "two=yes",
            binds(&[("two", A), ("empty", A)]),
            ExpansionLimits {
                max_call_depth: 1,
                ..limits
            },
            ExpansionLimit::CallDepth,
        ),
        (
            "leaves=yes",
            binds(&[("leaves", A)]),
            ExpansionLimits {
                max_entries: 2,
                ..limits
            },
            ExpansionLimit::Entries,
        ),
        (
            "opaque={a={b=1}}",
            BTreeMap::new(),
            ExpansionLimits {
                max_ast_depth: 2,
                ..limits
            },
            ExpansionLimit::AstDepth,
        ),
        (
            "payload=abcdefghijklmnop",
            BTreeMap::new(),
            ExpansionLimits {
                max_text_bytes: 8,
                ..limits
            },
            ExpansionLimit::TextBytes,
        ),
    ] {
        let err = cat
            .expand(&script::parse(input).unwrap(), &selections, limited)
            .unwrap_err();
        assert!(
            matches!(err, ExpansionError::LimitExceeded{limit,..} if limit == kind),
            "{input}: {err:?}"
        );
    }
    assert!(matches!(
        cat.expand(
            &[],
            &BTreeMap::new(),
            ExpansionLimits {
                max_calls: usize::MAX,
                ..limits
            }
        ),
        Err(ExpansionError::InvalidLimits)
    ));
}

fn find_effect<'a>(entries: &'a [Entry], name: &str) -> &'a [Entry] {
    for entry in entries {
        if let Entry::Assign {
            key,
            value: Value::Block(children),
            ..
        } = entry
        {
            if key == name {
                for nested in children {
                    if let Entry::Assign {
                        key,
                        value: Value::Block(body),
                        ..
                    } = nested
                    {
                        if key == "effect" {
                            return body;
                        }
                    }
                }
            }
            if key == "on_actions" {
                return find_effect(children, name);
            }
        }
    }
    panic!("missing effect {name}");
}

#[test]
#[ignore = "requires original local installation via HOI4_DIR"]
fn original_selected_fra_expands_but_nested_swe_scope_is_opaque() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let catalog = ScriptedEffectCatalog::load_original(&root).unwrap();
    let fra = "FRA_sync_levant_cosmetic_tag_effect";
    let swe = "SWE_update_iron_ore_calc";
    let fra_path = "common/scripted_effects/FRA_scripted_effects.txt";
    let swe_path = "common/scripted_effects/SWE_scripted_effects.txt";
    let map = binds(&[(fra, fra_path), (swe, swe_path)]);
    let goe = script::parse(
        &std::fs::read_to_string(root.join("common/on_actions/13_goe_on_actions.txt")).unwrap(),
    )
    .unwrap();
    let body = find_effect(&goe, "on_monthly_SYR");
    let resolved = catalog.resolve(Path::new(fra_path), &body[0]).unwrap();
    let expanded = catalog
        .expand(body, &map, ExpansionLimits::default())
        .unwrap();
    assert_eq!(expanded.entries, resolved.body);
    assert_eq!(expanded.invocations.len(), 1);
    let mut facts = RuntimeFacts::default();
    facts.triggers.scope = Scope::Country;
    let halt = effects::execute(&expanded.entries, &mut facts)
        .halt
        .unwrap();
    assert_eq!(halt.reason, HaltReason::UnknownCondition);
    assert_eq!(
        expanded.origin_at(&halt.path).unwrap().tree,
        OriginTree::Invocation(0)
    );

    let actions = script::parse(
        &std::fs::read_to_string(root.join("common/on_actions/00_on_actions.txt")).unwrap(),
    )
    .unwrap();
    let body = find_effect(&actions, "on_weekly_GER");
    let expanded = catalog
        .expand(body, &map, ExpansionLimits::default())
        .unwrap();
    assert_eq!(expanded.entries, body);
    assert!(expanded.invocations.is_empty());
    assert_eq!(
        effects::execute(&expanded.entries, &mut facts)
            .halt
            .unwrap()
            .reason,
        HaltReason::UnsupportedEffect
    );
}

fn independent_payload_bytes(entries: &[Entry]) -> usize {
    fn value_bytes(value: &Value) -> usize {
        match value {
            Value::Atom(atom) => atom.len(),
            Value::Block(entries) => independent_payload_bytes(entries),
            Value::Tagged(tag, entries) => tag.len() + independent_payload_bytes(entries),
        }
    }
    entries
        .iter()
        .map(|entry| match entry {
            Entry::Assign { key, op, value } => key.len() + op.len() + value_bytes(value),
            Entry::Bare(value) => value_bytes(value),
        })
        .sum()
}

#[test]
fn expansion_usage_matches_exact_charged_payload_and_depths() {
    let mut cat = ScriptedEffectCatalog::default();
    cat.add_text(Path::new(A), "outer={set_variable={x=1} inner=yes}")
        .unwrap();
    cat.add_text(
        Path::new(B),
        "inner={if={limit={flag=yes} set_variable={y=2}}}",
    )
    .unwrap();
    let input = script::parse("outer=yes GER={inner=yes}").unwrap();
    let selected = binds(&[("outer", A), ("inner", B)]);
    let expanded = cat
        .expand_with_diagnostics(&input, &selected, ExpansionLimits::default())
        .unwrap();
    let usage = expanded.usage();
    assert_eq!(usage.calls, 2);
    assert_eq!(usage.entries, 9);
    assert_eq!(usage.entries, expanded.origins.len());
    assert_eq!(usage.calls, expanded.invocations.len());
    assert_eq!(usage.max_call_depth, 2);
    assert_eq!(usage.max_ast_depth, 3);
    let provenance_bytes: usize = expanded
        .invocations
        .iter()
        .map(|i| i.definition.name.len() + i.definition.path.as_os_str().len())
        .sum();
    assert_eq!(
        usage.text_bytes,
        independent_payload_bytes(&expanded.entries) + provenance_bytes
    );
    let exact = ExpansionLimits {
        max_calls: usage.calls,
        max_call_depth: usage.max_call_depth,
        max_entries: usage.entries,
        max_ast_depth: usage.max_ast_depth,
        max_text_bytes: usage.text_bytes,
    };
    assert_eq!(cat.expand(&input, &selected, exact).unwrap().usage(), usage);
    let failure = cat
        .expand_with_diagnostics(
            &input,
            &selected,
            ExpansionLimits {
                max_text_bytes: usage.text_bytes - 1,
                ..exact
            },
        )
        .unwrap_err();
    assert!(matches!(
        failure.error,
        ExpansionError::LimitExceeded {
            limit: ExpansionLimit::TextBytes,
            ..
        }
    ));
    assert!(failure.usage.text_bytes < usage.text_bytes);
}

#[test]
fn nested_error_keeps_owned_invocation_ancestry_without_partial_ast() {
    let mut cat = ScriptedEffectCatalog::default();
    cat.add_text(Path::new(A), "outer={complete=yes inner=yes} complete={set_variable={x=1}} inner={set_variable={y=2} absent=yes} absent={}").unwrap();
    let input = script::parse("outer=yes").unwrap();
    let selected = binds(&[("outer", A), ("complete", A), ("inner", A)]);
    let limits = ExpansionLimits::default();
    let failure = cat
        .expand_with_diagnostics(&input, &selected, limits)
        .unwrap_err();
    assert_eq!(
        cat.expand(&input, &selected, limits).unwrap_err(),
        failure.error
    );
    let ExpansionError::UnselectedCall { name, at } = &failure.error else {
        panic!("{failure:?}")
    };
    assert_eq!(name, "absent");
    assert_eq!(at.tree, OriginTree::Invocation(2));
    assert_eq!(at.path, vec![1]);
    assert_eq!(failure.invocations.len(), 3);
    assert_eq!(failure.active_invocations, vec![0, 2]);
    assert_eq!(failure.invocations[0].definition.name, "outer");
    assert_eq!(failure.invocations[0].site.tree, OriginTree::Input);
    assert_eq!(failure.invocations[1].definition.name, "complete");
    assert_eq!(failure.invocations[1].output_range, 0..1);
    assert_eq!(failure.invocations[2].definition.name, "inner");
    assert_eq!(failure.invocations[2].site.tree, OriginTree::Invocation(0));
    assert_eq!(failure.invocations[2].site.path, vec![1]);
    assert_eq!(failure.usage.calls, 3);
    assert_eq!(failure.usage.entries, 4);
    assert_eq!(failure.usage.max_call_depth, 2);
    assert_eq!(failure.usage.max_ast_depth, 2);
    let bytes: usize = failure
        .invocations
        .iter()
        .map(|i| i.definition.name.len() + i.definition.path.as_os_str().len())
        .sum();
    assert_eq!(
        failure.usage.text_bytes,
        bytes
            + independent_payload_bytes(
                &script::parse("set_variable={x=1} set_variable={y=2}").unwrap()
            )
    );
    // Dropping catalog does not invalidate the diagnostic's owned ancestry.
    drop(cat);
    assert_eq!(failure.invocations[2].definition.path, PathBuf::from(A));
}

#[test]
fn preflight_and_cycle_failures_report_only_the_charged_budget() {
    let mut cat = ScriptedEffectCatalog::default();
    cat.add_text(Path::new(A), "a={b=yes} b={a=yes}").unwrap();
    let limits = ExpansionLimits::default();
    let preflight = cat
        .expand_with_diagnostics(&[], &binds(&[("missing", A)]), limits)
        .unwrap_err();
    assert!(matches!(preflight.error, ExpansionError::Resolution { .. }));
    assert!(preflight.invocations.is_empty());
    assert!(preflight.active_invocations.is_empty());
    assert_eq!(preflight.usage, Default::default());
    let selected = binds(&[("a", A), ("b", A)]);
    let failure = cat
        .expand_with_diagnostics(&script::parse("a=yes").unwrap(), &selected, limits)
        .unwrap_err();
    assert!(
        matches!(failure.error,ExpansionError::Cycle{at,..} if at.tree==OriginTree::Invocation(1) && at.path==vec![0])
    );
    assert_eq!(failure.active_invocations, vec![0, 1]);
    assert_eq!(failure.usage.calls, 2);
    assert_eq!(failure.usage.entries, 0);
    assert_eq!(failure.usage.max_call_depth, 2);
    assert_eq!(failure.usage.max_ast_depth, 0);
}
