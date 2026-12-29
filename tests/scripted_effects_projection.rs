use hoi4_data_engine::{
    effects::{HaltReason, RuntimeFacts},
    script::{self, Entry, Value},
    scripted_effects::{IndexError, PreviewError, ResolveError, ScriptedEffectCatalog},
    triggers::Scope,
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

const A: &str = "common/scripted_effects/a.txt";
const B: &str = "common/scripted_effects/b.txt";

fn invocation(text: &str) -> Entry {
    let mut tree = script::parse(text).unwrap();
    assert_eq!(tree.len(), 1);
    tree.pop().unwrap()
}

#[test]
fn resolves_only_the_explicit_file_and_exact_literal_call() {
    let mut catalog = ScriptedEffectCatalog::default();
    catalog
        .add_text(Path::new(A), "sample={set_variable={x=1}} other={noop=yes}")
        .unwrap();
    catalog
        .add_text(Path::new(B), "sample={set_variable={x=9}}")
        .unwrap();
    assert_eq!(catalog.file_count(), 2);
    assert_eq!(catalog.definitions().len(), 3);
    let call = invocation("sample=yes");
    let a = catalog.resolve(Path::new(A), &call).unwrap();
    let b = catalog.resolve(Path::new(B), &call).unwrap();
    assert_eq!(a.definition.path, PathBuf::from(A));
    assert_eq!(a.definition.root_index, 0);
    assert_eq!(a.definition.name, "sample");
    assert_ne!(a.body, b.body);
    assert_eq!(a.body, script::parse("set_variable={x=1}").unwrap());
    assert_eq!(
        catalog
            .resolve(Path::new(B), &invocation("other=yes"))
            .unwrap_err(),
        ResolveError::MissingDefinition
    );
    assert_eq!(
        catalog
            .resolve(Path::new("common/scripted_effects/missing.txt"), &call)
            .unwrap_err(),
        ResolveError::MissingSource
    );
    assert_eq!(
        catalog
            .add_text(Path::new(A), "sample={noop=yes}")
            .unwrap_err(),
        IndexError::DuplicateSource
    );
    assert_eq!(
        catalog
            .add_text(Path::new("../escape.txt"), "")
            .unwrap_err(),
        IndexError::InvalidSource
    );
    for malformed in [
        "sample=no",
        "sample={x=1}",
        "sample>yes",
        "var:sample=yes",
        "$NAME$=yes",
        "sample",
        "sample=rgb{1 2}",
    ] {
        assert_eq!(
            catalog
                .resolve(Path::new(A), &invocation(malformed))
                .unwrap_err(),
            ResolveError::InvalidCall,
            "{malformed}"
        );
    }
}

#[test]
fn rejects_duplicate_invalid_parameterized_and_unparsed_definitions() {
    let mut catalog = ScriptedEffectCatalog::default();
    catalog
        .add_text(
            Path::new(A),
            r#"
        duplicate={noop=yes}
        duplicate=no
        bad=yes
        wrong_op > {noop=yes}
        bare {noop=yes}
        param={if={limit={always=no} set_variable={x="$VALUE$"}}}
        dynamic_key={$COMMAND$=yes}
        valid={math={text="$unterminated"}}
    "#,
        )
        .unwrap();
    for (name, error) in [
        ("duplicate", ResolveError::DuplicateDefinition { count: 2 }),
        ("bad", ResolveError::InvalidDefinition),
        ("wrong_op", ResolveError::InvalidDefinition),
        ("bare", ResolveError::InvalidDefinition),
        ("param", ResolveError::ParameterizedDefinition),
        ("dynamic_key", ResolveError::ParameterizedDefinition),
        ("valid", ResolveError::ParameterizedDefinition),
    ] {
        assert_eq!(
            catalog
                .resolve(Path::new(A), &invocation(&format!("{name}=yes")))
                .unwrap_err(),
            error
        );
    }
    let broken = catalog.add_text(Path::new(B), "broken={").unwrap_err();
    assert!(matches!(broken, IndexError::Parse(_)));
    assert_eq!(catalog.diagnostics().len(), 1);
    assert_eq!(catalog.diagnostics()[0].path, PathBuf::from(B));
    assert_eq!(
        catalog
            .resolve(Path::new(B), &invocation("broken=yes"))
            .unwrap_err(),
        ResolveError::UnparsedSource
    );
}

#[test]
fn preview_is_atomic_and_global_context_remains_read_only() {
    let mut catalog = ScriptedEffectCatalog::default();
    catalog.add_text(Path::new(A), r#"
        simple={if={limit={has_global_flag=ready} set_variable={counter=4}} add_to_variable={counter=2}}
        unsupported={set_variable={counter=4} nested_scripted_effect=yes add_to_variable={counter=2}}
        writer={set_variable={counter=7} set_global_flag=not_allowed}
        parameter={set_variable={counter=9} if={limit={always=no} $COMMAND$=yes}}
    "#).unwrap();
    let mut facts = RuntimeFacts::default();
    facts.triggers.scope = Scope::Country;
    facts.variables.insert("counter".into(), 1.0);
    let globals = BTreeMap::from([("ready".to_owned(), true)]);
    let original = facts.variables.clone();
    let preview = catalog
        .preview(
            Path::new(A),
            &invocation("simple=yes"),
            &facts,
            Some(&globals),
        )
        .unwrap();
    assert_eq!(preview.applied, 2);
    assert_eq!(preview.projected.variables["counter"], 6.0);
    assert_eq!(preview.definition.path, PathBuf::from(A));
    assert_eq!(facts.variables, original);
    for name in ["unsupported", "writer"] {
        let error = catalog
            .preview(
                Path::new(A),
                &invocation(&format!("{name}=yes")),
                &facts,
                Some(&globals),
            )
            .unwrap_err();
        assert!(
            matches!(error, PreviewError::Halt { attempted_applied: 1, path, .. } if path == vec![1])
        );
        assert_eq!(facts.variables, original);
        assert_eq!(globals, BTreeMap::from([("ready".to_owned(), true)]));
    }
    assert_eq!(
        catalog
            .preview(
                Path::new(A),
                &invocation("parameter=yes"),
                &facts,
                Some(&globals)
            )
            .unwrap_err(),
        PreviewError::Resolve(ResolveError::ParameterizedDefinition)
    );
    assert_eq!(facts.variables, original);
}

fn actual_calls<'a>(entries: &'a [Entry], name: &str, found: &mut Vec<&'a Entry>) {
    for entry in entries {
        let value = match entry {
            Entry::Assign { key, op, value } => {
                if key == name && op == "=" && matches!(value, Value::Atom(atom) if atom=="yes") {
                    found.push(entry);
                }
                value
            }
            Entry::Bare(value) => value,
        };
        if let Value::Block(nested) | Value::Tagged(_, nested) = value {
            actual_calls(nested, name, found);
        }
    }
}

#[test]
#[ignore = "requires original local HOI4 install; set HOI4_DIR"]
fn original_fra_and_swe_calls_resolve_selected_sources_but_execution_halts() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let catalog = ScriptedEffectCatalog::load_original(&root).unwrap();
    assert_eq!(catalog.attempted_count(), 52);
    assert_eq!(
        catalog.attempted_count(),
        catalog.file_count() + catalog.diagnostics().len()
    );
    assert!(catalog.definitions().len() > 1000);
    eprintln!(
        "scripted effects: {} attempted, {} parsed, {} named root entries, {} read/parse diagnostics",
        catalog.attempted_count(),
        catalog.file_count(),
        catalog.definitions().len(),
        catalog.diagnostics().len()
    );
    for diagnostic in catalog.diagnostics() {
        eprintln!("  {:?}", diagnostic);
    }
    let cases = [
        (
            "FRA_sync_levant_cosmetic_tag_effect",
            "FRA_scripted_effects.txt",
            vec!["01_tfv_on_actions.txt", "13_goe_on_actions.txt"],
            3,
        ),
        (
            "SWE_update_iron_ore_calc",
            "SWE_scripted_effects.txt",
            vec!["00_on_actions.txt"],
            1,
        ),
    ];
    for (name, file, call_files, expected_count) in cases {
        let source = PathBuf::from("common/scripted_effects").join(file);
        let mut count = 0;
        for call_file in call_files {
            let path = root.join("common/on_actions").join(call_file);
            let ast = script::parse(&std::fs::read_to_string(path).unwrap()).unwrap();
            let mut found = Vec::new();
            actual_calls(&ast, name, &mut found);
            count += found.len();
            for call in found {
                let resolved = catalog.resolve(&source, call).unwrap();
                assert_eq!(resolved.definition.name, name);
                assert!(resolved.body.len() > 0);
                let mut facts = RuntimeFacts::default();
                facts.triggers.scope = Scope::Country;
                facts.variables.insert("base_iron_output".into(), 100.0);
                let before = facts.variables.clone();
                let error = catalog.preview(&source, call, &facts, None).unwrap_err();
                if name.starts_with("SWE") {
                    assert!(
                        matches!(error, PreviewError::Halt { attempted_applied: 2, path, .. } if path == vec![2])
                    );
                } else {
                    assert!(matches!(
                        error,
                        PreviewError::Halt {
                            reason: HaltReason::UnknownCondition,
                            attempted_applied: 0,
                            ..
                        }
                    ));
                }
                assert_eq!(facts.variables, before);
            }
        }
        assert_eq!(count, expected_count);
    }
}
