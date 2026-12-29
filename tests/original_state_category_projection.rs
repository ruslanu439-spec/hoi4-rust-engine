use hoi4_data_engine::{
    effects::HaltReason,
    history::Date,
    runtime::{LiteralRootBinding, RootBoundAction, RuntimeAction, RuntimeWorld},
    script::{Entry, Value, parse},
    triggers::Truth,
};
use std::{fs, path::PathBuf};

fn atom(entry: &Entry, key: &str, value: &str) -> bool {
    matches!(entry,Entry::Assign{key:k,op,value:Value::Atom(v)} if k==key && op=="=" && v==value)
}
#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_state_454_category_isolated_from_capacity_owner_and_other_effects() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let text = fs::read_to_string(root.join("events/BBA_Italy.txt")).unwrap();
    let lines: Vec<_> = text.lines().collect();
    assert_eq!(lines[13349].trim(), "id = BBA_italy_interaction_events.667");
    // The actual literal state block, not a reconstructed event or execution
    // of its parent transfer/opinion/decision/condition.
    let block = parse(&lines[13365..13391].join("\n")).unwrap();
    let [
        Entry::Assign {
            key,
            op,
            value: Value::Block(body),
        },
    ] = block.as_slice()
    else {
        panic!("expected actual state block")
    };
    assert_eq!((key.as_str(), op.as_str()), ("454", "="));
    assert!(atom(&body[0], "set_state_category", "town"));
    assert!(atom(&body[1], "add_extra_state_shared_building_slots", "2"));
    let categories =
        parse(&fs::read_to_string(root.join("common/state_category/town.txt")).unwrap()).unwrap();
    let [
        Entry::Assign {
            key,
            op,
            value: Value::Block(categories),
        },
    ] = categories.as_slice()
    else {
        panic!("expected category registry")
    };
    assert_eq!((key.as_str(), op.as_str()), ("state_categories", "="));
    let [
        Entry::Assign {
            key,
            op,
            value: Value::Block(town),
        },
    ] = categories.as_slice()
    else {
        panic!("expected one town category")
    };
    assert_eq!((key.as_str(), op.as_str()), ("town", "="));
    assert!(town.iter().any(|e| atom(e, "local_building_slots", "4"))); // declaration, not actual state capacity
    let mut w = RuntimeWorld::load(&root, Date(1936, 1, 1)).unwrap();
    let state = w.states.get_mut(&454).unwrap();
    assert_eq!(state.triggers.state.id, Some(454));
    assert_eq!(state.triggers.state.owner.as_deref(), Some("PAL"));
    assert_eq!(state.triggers.state.category.as_deref(), Some("rural"));
    state
        .triggers
        .state
        .fully_controlled_by
        .insert("PAL".into(), true);
    state
        .triggers
        .state
        .dynamic_modifiers
        .insert("caller_observed".into(), true);
    state.state_flags.insert("unrelated".into(), false);
    state.variables.insert("unrelated".into(), 7.0);
    let before = state.clone();
    // A surrounding capacity/building effect is unsupported. The preceding
    // category assignment must not publish from this selected block.
    let error = w
        .execute_literal_scoped_batch(&[RuntimeAction::Country("ITA", &block)])
        .unwrap_err();
    assert_eq!(
        (error.path, error.reason),
        (vec![0, 1], HaltReason::UnsupportedEffect)
    );
    assert_eq!(
        w.states[&454].triggers.state.category,
        before.triggers.state.category
    );
    let source = std::slice::from_ref(&body[0]);
    let selected = RootBoundAction {
        current: RuntimeAction::State(454, source),
        root: LiteralRootBinding::State(454),
    };
    let malformed = parse("set_state_category=unverified_fixture_category").unwrap();
    let error = w
        .execute_literal_scoped_batch_with_root(&[
            selected,
            RootBoundAction {
                current: RuntimeAction::State(454, &malformed),
                root: LiteralRootBinding::State(454),
            },
        ])
        .unwrap_err();
    assert_eq!(
        (error.block, error.path, error.reason),
        (1, vec![0], HaltReason::UnverifiedStateCategory)
    );
    assert_eq!(
        w.states[&454].triggers.state.category,
        before.triggers.state.category
    );
    let wrong = w
        .execute_literal_scoped_batch(&[RuntimeAction::Country("ITA", source)])
        .unwrap_err();
    assert_eq!(wrong.reason, HaltReason::WrongOrUnknownScope);
    assert_eq!(
        w.states[&454].triggers.state.category,
        before.triggers.state.category
    );
    let receipt = w
        .execute_literal_scoped_batch_with_root(&[selected])
        .unwrap();
    assert_eq!((receipt[0].applied, receipt[0].selected_branches), (1, 0));
    assert_eq!(
        w.eval_state(454, &parse("has_state_category=town").unwrap()),
        Truth::True
    );
    let after = &w.states[&454];
    assert_eq!(after.triggers.state.id, before.triggers.state.id);
    assert_eq!(after.triggers.state.owner, before.triggers.state.owner);
    assert_eq!(after.triggers.state.cores, before.triggers.state.cores);
    assert_eq!(after.triggers.state.claims, before.triggers.state.claims);
    assert_eq!(
        after.triggers.state.fully_controlled_by,
        before.triggers.state.fully_controlled_by
    );
    assert_eq!(
        after.triggers.state.dynamic_modifiers,
        before.triggers.state.dynamic_modifiers
    );
    assert_eq!(after.state_flags, before.state_flags);
    assert_eq!(after.variables, before.variables);
    // No building inventory, capacity, recruitment or parent event dispatch
    // is modeled by this explicitly selected category observation.
}
