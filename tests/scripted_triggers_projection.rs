use hoi4_data_engine::{
    script::{self, Entry, Value},
    scripted_effects::{ExpansionLimit, ExpansionLimits, OriginTree},
    scripted_triggers::{IndexError, ResolveError, ScriptedTriggerCatalog, TriggerExpansionError},
    triggers::{self, Scope, TriggerFacts, Truth},
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

const A: &str = "common/scripted_triggers/a.txt";
const B: &str = "common/scripted_triggers/b.txt";
fn one(text: &str) -> Entry {
    let mut tree = script::parse(text).unwrap();
    assert_eq!(tree.len(), 1);
    tree.pop().unwrap()
}
fn binds(items: &[(&str, &str)]) -> BTreeMap<String, PathBuf> {
    items
        .iter()
        .map(|(k, p)| ((*k).into(), PathBuf::from(p)))
        .collect()
}

#[test]
fn exact_file_selection_and_parameter_rejection_or_reserved_override() {
    let mut catalog = ScriptedTriggerCatalog::default();
    catalog.add_text(Path::new(A),"sample={always=yes} duplicate={} duplicate=wrong param={has_country_flag=$ARG$} bracket={[[ARG] always=yes ]} always={always=no} bare {always=yes}").unwrap();
    catalog
        .add_text(Path::new(B), "sample={always=no}")
        .unwrap();
    let call = one("sample=yes");
    let a = catalog.resolve(Path::new(A), &call).unwrap();
    let b = catalog.resolve(Path::new(B), &call).unwrap();
    assert_eq!(a.definition.path, PathBuf::from(A));
    assert_eq!(a.definition.root_index, 0);
    assert_eq!(
        triggers::evaluate(a.body, &TriggerFacts::default()),
        Truth::True
    );
    assert_eq!(
        triggers::evaluate(b.body, &TriggerFacts::default()),
        Truth::False
    );
    let negative = catalog.resolve(Path::new(A), &one("sample=no")).unwrap();
    assert!(negative.negated);
    assert!(!a.negated && !b.negated);
    assert_eq!(negative.body, a.body);
    assert_eq!(
        catalog
            .resolve(Path::new(A), &one("sample={x=1}"))
            .unwrap_err(),
        ResolveError::InvalidCall
    );
    assert_eq!(
        catalog
            .resolve(Path::new(A), &one("var:sample=yes"))
            .unwrap_err(),
        ResolveError::InvalidCall
    );
    assert_eq!(
        catalog
            .resolve(Path::new(A), &one("duplicate=yes"))
            .unwrap_err(),
        ResolveError::DuplicateDefinition { count: 2 }
    );
    assert_eq!(
        catalog
            .resolve(Path::new(A), &one("param=yes"))
            .unwrap_err(),
        ResolveError::ParameterizedDefinition
    );
    assert_eq!(
        catalog
            .resolve(Path::new(A), &one("bracket=yes"))
            .unwrap_err(),
        ResolveError::ParameterizedDefinition
    );
    assert_eq!(
        catalog.resolve(Path::new(A), &one("bare=yes")).unwrap_err(),
        ResolveError::InvalidDefinition
    );
    assert_eq!(
        catalog
            .resolve(Path::new(A), &one("always=yes"))
            .unwrap_err(),
        ResolveError::ReservedName
    );
    assert_eq!(
        catalog
            .resolve(Path::new(B), &one("param=yes"))
            .unwrap_err(),
        ResolveError::MissingDefinition
    );
    assert_eq!(
        catalog.add_text(Path::new(A), "sample={}").unwrap_err(),
        IndexError::DuplicateSource
    );
    let reserved = Path::new("common/scripted_triggers/reserved.txt");
    catalog
        .add_text(
            reserved,
            "has_political_power={always=no} has_country_leader={always=no}",
        )
        .unwrap();
    for name in ["has_political_power", "has_country_leader"] {
        assert_eq!(
            catalog
                .resolve(reserved, &one(&format!("{name}=yes")))
                .unwrap_err(),
            ResolveError::ReservedName
        );
    }
    let broken = Path::new("common/scripted_triggers/broken.txt");
    assert!(matches!(
        catalog.add_text(broken, "broken={"),
        Err(IndexError::Parse(_))
    ));
    assert_eq!(catalog.diagnostics().len(), 1);
    assert_eq!(
        catalog.resolve(broken, &one("broken=yes")).unwrap_err(),
        ResolveError::UnparsedSource
    );
}

#[test]
fn implicit_conjunction_is_preserved_inside_or_and_not_and_unknown_scope_opaque() {
    let mut catalog = ScriptedTriggerCatalog::default();
    catalog
        .add_text(
            Path::new(A),
            "eligible={has_country_flag=approved has_war=no} nested={eligible=yes}",
        )
        .unwrap();
    let selected = binds(&[("eligible", A), ("nested", A)]);
    let f = |war: Option<bool>| {
        let mut f = TriggerFacts::default();
        f.scope = Scope::Country;
        f.country.flags.insert("approved".into(), true);
        f.country.has_war = war;
        f
    };
    for (text, expected) in [
        (
            "OR={nested=yes always=no}",
            [Truth::True, Truth::False, Truth::Unknown],
        ),
        (
            "NOT={eligible=yes}",
            [Truth::False, Truth::True, Truth::Unknown],
        ),
    ] {
        let expanded = catalog
            .expand(
                &script::parse(text).unwrap(),
                &selected,
                ExpansionLimits::default(),
            )
            .unwrap();
        for (war, expected) in [Some(false), Some(true), None].into_iter().zip(expected) {
            assert_eq!(triggers::evaluate(&expanded.entries, &f(war)), expected);
        }
        assert!(expanded.invocations.len() > 0);
        assert_eq!(expanded.origin_at(&[0, 0]).unwrap().tree, OriginTree::Input);
    }
    let input =
        script::parse("NOT={eligible=yes} OVERLORD={eligible=yes} check_variable={eligible=yes}")
            .unwrap();
    let output = catalog
        .expand(&input, &selected, ExpansionLimits::default())
        .unwrap();
    assert_eq!(output.entries,script::parse("NOT={AND={has_country_flag=approved has_war=no}} OVERLORD={eligible=yes} check_variable={eligible=yes}").unwrap());
    assert_eq!(output.invocations.len(), 1);
    assert_eq!(output.invocations[0].definition.name, "eligible");
    assert_eq!(output.invocations[0].output_path, vec![0, 0]);
    assert_eq!(
        output.origin_at(&[0, 0, 0]).unwrap().tree,
        OriginTree::Invocation(0)
    );
    assert_eq!(output.origin_at(&[1, 0]).unwrap().tree, OriginTree::Input);
}

#[test]
fn explicit_bindings_cycles_and_limits_fail_closed() {
    let mut catalog = ScriptedTriggerCatalog::default();
    catalog
        .add_text(
            Path::new(A),
            "a={b=yes} b={a=yes} empty={} known={always=yes} always={always=no}",
        )
        .unwrap();
    assert!(matches!(
        catalog.expand(
            &script::parse("a=yes").unwrap(),
            &binds(&[("a", A), ("b", A)]),
            ExpansionLimits::default()
        ),
        Err(TriggerExpansionError::Cycle { .. })
    ));
    assert!(matches!(
        catalog.expand(
            &script::parse("known=yes").unwrap(),
            &BTreeMap::new(),
            ExpansionLimits::default()
        ),
        Err(TriggerExpansionError::UnselectedCall { .. })
    ));
    assert!(matches!(
        catalog.expand(
            &script::parse("known=maybe").unwrap(),
            &binds(&[("known", A)]),
            ExpansionLimits::default()
        ),
        Err(TriggerExpansionError::InvalidCall { .. })
    ));
    assert!(matches!(
        catalog.expand(
            &script::parse("var:known=yes").unwrap(),
            &BTreeMap::new(),
            ExpansionLimits::default()
        ),
        Err(TriggerExpansionError::DynamicCall { .. })
    ));
    assert!(matches!(
        catalog.expand(&[], &binds(&[("always", A)]), ExpansionLimits::default()),
        Err(TriggerExpansionError::Resolution {
            reason: ResolveError::ReservedName,
            ..
        })
    ));
    assert!(matches!(
        catalog.expand(
            &script::parse("empty=yes").unwrap(),
            &binds(&[("empty", A)]),
            ExpansionLimits::default()
        ),
        Err(TriggerExpansionError::EmptyDefinition { .. })
    ));
    let input = script::parse("known=yes known=yes").unwrap();
    let limits = ExpansionLimits::default();
    for (limited, kind) in [
        (
            ExpansionLimits {
                max_calls: 1,
                ..limits
            },
            ExpansionLimit::Calls,
        ),
        (
            ExpansionLimits {
                max_entries: 1,
                ..limits
            },
            ExpansionLimit::Entries,
        ),
        (
            ExpansionLimits {
                max_ast_depth: 1,
                ..limits
            },
            ExpansionLimit::AstDepth,
        ),
        (
            ExpansionLimits {
                max_text_bytes: 1,
                ..limits
            },
            ExpansionLimit::TextBytes,
        ),
    ] {
        assert!(
            matches!(catalog.expand(&input,&binds(&[("known",A)]),limited),Err(TriggerExpansionError::LimitExceeded{limit,..}) if limit==kind)
        );
    }
    assert!(matches!(
        catalog.expand(
            &script::parse("a=yes").unwrap(),
            &binds(&[("a", A), ("b", A)]),
            ExpansionLimits {
                max_call_depth: 1,
                ..limits
            }
        ),
        Err(TriggerExpansionError::LimitExceeded {
            limit: ExpansionLimit::CallDepth,
            ..
        })
    ));
}

fn literal_calls<'a>(entries: &'a [Entry], name: &str, found: &mut Vec<&'a Entry>) {
    for entry in entries {
        let value = match entry {
            Entry::Assign { key, op, value } => {
                if key == name && op == "=" && matches!(value,Value::Atom(atom) if atom=="yes") {
                    found.push(entry);
                }
                value
            }
            Entry::Bare(value) => value,
        };
        if let Value::Block(children) | Value::Tagged(_, children) = value {
            literal_calls(children, name, found);
        }
    }
}

#[test]
#[ignore = "requires original local HOI4 installation via HOI4_DIR"]
fn original_fra_trigger_literal_calls_resolve_but_scope_not_inferred() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let cat = ScriptedTriggerCatalog::load_original(&root).unwrap();
    assert_eq!(cat.attempted_count(), 55);
    assert_eq!(
        cat.attempted_count(),
        cat.file_count() + cat.diagnostics().len()
    );
    eprintln!(
        "scripted triggers: {} attempted, {} parsed, {} named root entries, {} diagnostics",
        cat.attempted_count(),
        cat.file_count(),
        cat.definitions().len(),
        cat.diagnostics().len()
    );
    for diagnostic in cat.diagnostics() {
        eprintln!("  {diagnostic:?}");
    }
    let name = "is_vichy_france";
    let chosen = "common/scripted_triggers/FRA_scripted_triggers.txt";
    let source = script::parse(
        &std::fs::read_to_string(root.join("common/scripted_effects/FRA_scripted_effects.txt"))
            .unwrap(),
    )
    .unwrap();
    let mut calls = Vec::new();
    literal_calls(&source, name, &mut calls);
    assert!(calls.len() >= 2);
    let map = binds(&[(name, chosen)]);
    let resolved = cat.resolve(Path::new(chosen), calls[0]).unwrap();
    assert_eq!(
        resolved.body,
        script::parse("has_country_flag=vichy_france").unwrap()
    );
    let input = std::slice::from_ref(calls[0]);
    let expanded = cat.expand(input, &map, ExpansionLimits::default()).unwrap();
    let mut facts = TriggerFacts::default();
    facts.scope = Scope::Country;
    assert_eq!(
        triggers::evaluate(&expanded.entries, &facts),
        Truth::Unknown
    );
    facts.country.flags.insert("vichy_france".into(), true);
    assert_eq!(triggers::evaluate(&expanded.entries, &facts), Truth::True);
    facts.country.flags.insert("vichy_france".into(), false);
    assert_eq!(triggers::evaluate(&expanded.entries, &facts), Truth::False);
    let opaque = script::parse("OVERLORD={original_tag=FRA is_vichy_france=yes}").unwrap();
    let projected = cat
        .expand(&opaque, &map, ExpansionLimits::default())
        .unwrap();
    assert_eq!(projected.entries, opaque);
    assert!(projected.invocations.is_empty());
    assert_eq!(
        triggers::evaluate(&projected.entries, &facts),
        Truth::Unknown
    );
}

#[test]
fn negative_scripted_trigger_negates_the_whole_conjunction_with_exact_provenance() {
    let mut catalog = ScriptedTriggerCatalog::default();
    catalog
        .add_text(
            Path::new(A),
            "eligible={has_country_flag=approved has_war=yes}",
        )
        .unwrap();
    let selected = binds(&[("eligible", A)]);
    let expanded = catalog
        .expand(
            &script::parse("eligible=no").unwrap(),
            &selected,
            ExpansionLimits::default(),
        )
        .unwrap();
    assert_eq!(
        expanded.entries,
        script::parse("NOT={AND={has_country_flag=approved has_war=yes}}").unwrap()
    );
    assert_eq!(expanded.invocations.len(), 1);
    assert_eq!(expanded.invocations[0].output_path, vec![0]);
    assert!(expanded.invocations[0].negated);
    for path in [&[0][..], &[0, 0][..]] {
        let origin = expanded.origin_at(path).unwrap();
        assert_eq!(origin.tree, OriginTree::Input);
        assert_eq!(origin.path, vec![0]);
    }
    for index in [0, 1] {
        let origin = expanded.origin_at(&[0, 0, index]).unwrap();
        assert_eq!(origin.tree, OriginTree::Invocation(0));
        assert_eq!(origin.path, vec![index]);
    }
    for (approved, war, expected) in [
        (Some(true), Some(true), Truth::False),
        (Some(true), Some(false), Truth::True),
        (Some(false), Some(true), Truth::True),
        (Some(false), Some(false), Truth::True),
        (Some(false), None, Truth::True),
        (None, Some(false), Truth::True),
        (Some(true), None, Truth::Unknown),
        (None, Some(true), Truth::Unknown),
        (None, None, Truth::Unknown),
    ] {
        let mut facts = TriggerFacts::default();
        facts.scope = Scope::Country;
        if let Some(approved) = approved {
            facts.country.flags.insert("approved".into(), approved);
        }
        facts.country.has_war = war;
        assert_eq!(
            triggers::evaluate(&expanded.entries, &facts),
            expected,
            "{approved:?} / {war:?}"
        );
        let positive = catalog
            .expand(
                &script::parse("NOT={eligible=no}").unwrap(),
                &selected,
                ExpansionLimits::default(),
            )
            .unwrap();
        let or = catalog
            .expand(
                &script::parse("OR={eligible=no always=no}").unwrap(),
                &selected,
                ExpansionLimits::default(),
            )
            .unwrap();
        assert_eq!(triggers::evaluate(&or.entries, &facts), expected);
        assert_eq!(
            triggers::evaluate(&positive.entries, &facts),
            match expected {
                Truth::True => Truth::False,
                Truth::False => Truth::True,
                Truth::Unknown => Truth::Unknown,
            }
        );
    }
    let exact = expanded.usage();
    assert_eq!(exact.entries, 4);
    assert_eq!(exact.calls, 1);
    assert_eq!(exact.max_call_depth, 1);
    assert_eq!(exact.max_ast_depth, 3);
    let positive = catalog
        .expand(
            &script::parse("eligible=yes").unwrap(),
            &selected,
            ExpansionLimits::default(),
        )
        .unwrap()
        .usage();
    assert_eq!(exact.text_bytes, positive.text_bytes + "NOT=".len());
    let limits = ExpansionLimits {
        max_calls: exact.calls,
        max_entries: exact.entries,
        max_text_bytes: exact.text_bytes,
        max_call_depth: exact.max_call_depth,
        max_ast_depth: exact.max_ast_depth,
    };
    assert_eq!(
        catalog
            .expand(&script::parse("eligible=no").unwrap(), &selected, limits)
            .unwrap()
            .usage(),
        exact
    );
    for (limit, kind) in [
        (
            ExpansionLimits {
                max_entries: limits.max_entries - 1,
                ..limits
            },
            ExpansionLimit::Entries,
        ),
        (
            ExpansionLimits {
                max_text_bytes: limits.max_text_bytes - 1,
                ..limits
            },
            ExpansionLimit::TextBytes,
        ),
        (
            ExpansionLimits {
                max_ast_depth: limits.max_ast_depth - 1,
                ..limits
            },
            ExpansionLimit::AstDepth,
        ),
    ] {
        assert!(
            matches!(catalog.expand(&script::parse("eligible=no").unwrap(),&selected,limit),Err(TriggerExpansionError::LimitExceeded{limit,..}) if limit==kind)
        );
    }
    let input = script::parse("OVERLORD={eligible=no}").unwrap();
    let result = catalog.expand(&input, &selected, limits).unwrap();
    assert_eq!(result.entries, input);
    assert!(result.invocations.is_empty());
}

#[test]
fn mixed_polarity_cycles_are_not_distinct_calls() {
    let mut catalog = ScriptedTriggerCatalog::default();
    catalog
        .add_text(
            Path::new(A),
            "a={b=no} b={a=yes} self_cycle={self_cycle=no}",
        )
        .unwrap();
    for (input, selected) in [
        ("a=no", binds(&[("a", A), ("b", A)])),
        ("self_cycle=yes", binds(&[("self_cycle", A)])),
    ] {
        let failure = catalog
            .expand_with_diagnostics(
                &script::parse(input).unwrap(),
                &selected,
                ExpansionLimits::default(),
            )
            .unwrap_err();
        assert!(matches!(failure.error, TriggerExpansionError::Cycle { .. }));
        assert_eq!(failure.active_invocations.len(), failure.invocations.len());
        assert!(failure.usage.calls > 0);
    }
}

#[test]
#[ignore = "requires original local HOI4 installation via HOI4_DIR"]
fn original_lone_wolf_finland_negative_call_negates_original_multi_clause_group() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let path = root.join("events/AAT_Sweden.txt");
    let before = std::fs::read(&path).unwrap();
    let parsed = script::parse(std::str::from_utf8(&before).unwrap()).unwrap();
    fn find<'a>(entries: &'a [Entry], out: &mut Vec<&'a Entry>) {
        for entry in entries {
            let value = match entry {
                Entry::Assign { key, op, value } => {
                    if key == "FIN_is_lone_wolf_finland"
                        && op == "="
                        && matches!(value,Value::Atom(atom) if atom=="no")
                    {
                        out.push(entry);
                    }
                    value
                }
                Entry::Bare(value) => value,
            };
            if let Value::Block(body) | Value::Tagged(_, body) = value {
                find(body, out);
            }
        }
    }
    let mut calls = Vec::new();
    find(&parsed, &mut calls);
    assert_eq!(calls.len(), 2);
    let catalog = ScriptedTriggerCatalog::load_original(&root).unwrap();
    let source = "common/scripted_triggers/FIN_scripted_triggers.txt";
    let resolved = catalog.resolve(Path::new(source), calls[0]).unwrap();
    assert_eq!(
        resolved.body,
        script::parse("original_tag=FIN has_idea=FIN_the_lone_wolf").unwrap()
    );
    let expanded = catalog
        .expand(
            std::slice::from_ref(calls[0]),
            &binds(&[("FIN_is_lone_wolf_finland", source)]),
            ExpansionLimits::default(),
        )
        .unwrap();
    for (tag, idea, expected) in [
        ("FIN", Some(true), Truth::False),
        ("FIN", Some(false), Truth::True),
        ("GER", None, Truth::True),
        ("FIN", None, Truth::Unknown),
    ] {
        let mut facts = TriggerFacts::default();
        facts.scope = Scope::Country;
        facts.country.original_tag = Some(tag.into());
        if let Some(idea) = idea {
            facts.country.ideas.insert("FIN_the_lone_wolf".into(), idea);
        }
        assert_eq!(triggers::evaluate(&expanded.entries, &facts), expected);
    }
    assert_eq!(std::fs::read(path).unwrap(), before);
}
