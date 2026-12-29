use hoi4_data_engine::{
    country::CountrySnapshot,
    history::{Date, read_state_snapshot},
    runtime::{RuntimeAction, RuntimeWorld},
    script::parse,
    triggers::Truth,
};
fn fixture() -> RuntimeWorld {
    let mut w = RuntimeWorld::default();
    for tag in ["AAA", "BBB", "CCC"] {
        w.insert_country(tag, &CountrySnapshot::default());
    }
    for id in [7, 8] {
        w.insert_state(
            &read_state_snapshot(
                &format!("state={{id={id} history={{owner=AAA}}}}"),
                Date(1936, 1, 1),
            )
            .unwrap(),
        );
        for (tag, value) in [("AAA", true), ("BBB", false), ("CCC", false)] {
            w.countries
                .get_mut(tag)
                .unwrap()
                .triggers
                .country
                .controlled_states
                .insert(id, value);
        }
        seed_fully_controlled(&mut w, id);
    }
    w
}
fn seed_fully_controlled(w: &mut RuntimeWorld, id: u32) {
    let map = &mut w
        .states
        .get_mut(&id)
        .unwrap()
        .triggers
        .state
        .fully_controlled_by;
    map.insert("AAA".into(), true);
    map.insert("BBB".into(), false);
    map.insert("CCC".into(), false);
}
#[test]
fn coarse_owner_controller_and_transfer_clear_every_full_control_observation_even_idempotent() {
    let mut w = fixture();
    let owner = parse("set_state_owner_to=AAA").unwrap();
    let controller = parse("set_state_controller=7").unwrap();
    let transfer = parse("transfer_state=7").unwrap();
    for action in [
        RuntimeAction::State(7, &owner),
        RuntimeAction::Country("AAA", &controller),
        RuntimeAction::Country("BBB", &transfer),
    ] {
        seed_fully_controlled(&mut w, 7);
        assert_eq!(w.project_literal_state_relations(&[action]).unwrap(), 1);
        assert!(w.states[&7].triggers.state.fully_controlled_by.is_empty());
        for tag in ["AAA", "BBB", "CCC"] {
            assert_eq!(
                w.eval_state(7, &parse(&format!("is_fully_controlled_by={tag}")).unwrap()),
                Truth::Unknown
            );
        }
        assert_eq!(
            w.eval_state(8, &parse("is_fully_controlled_by=AAA").unwrap()),
            Truth::True
        );
        assert_eq!(
            w.eval_state(8, &parse("is_fully_controlled_by=BBB").unwrap()),
            Truth::False
        );
    }
    assert_eq!(
        w.eval_state(7, &parse("is_owned_by=BBB").unwrap()),
        Truth::True
    );
    assert_eq!(
        w.eval_country("BBB", &parse("controls_state=7").unwrap()),
        Truth::True
    );
    assert_eq!(
        w.eval_state(7, &parse("is_fully_controlled_by=BBB").unwrap()),
        Truth::Unknown
    );
}
#[test]
fn invalid_relation_batch_preserves_all_full_control_observations_and_coarse_facts() {
    let mut w = fixture();
    let before = w.states[&7].triggers.state.fully_controlled_by.clone();
    let owner = parse("set_state_owner_to=BBB").unwrap();
    let bad = parse("transfer_state=999").unwrap();
    assert!(
        w.project_literal_state_relations(&[
            RuntimeAction::State(7, &owner),
            RuntimeAction::Country("BBB", &bad)
        ])
        .is_err()
    );
    assert_eq!(w.states[&7].triggers.state.fully_controlled_by, before);
    assert_eq!(
        w.eval_state(7, &parse("is_owned_by=AAA").unwrap()),
        Truth::True
    );
    assert_eq!(
        w.eval_country("AAA", &parse("controls_state=7").unwrap()),
        Truth::True
    );
    // Contradictory existing coarse controller observations also block all
    // changes, even the earlier otherwise valid owner assignment.
    w.countries
        .get_mut("BBB")
        .unwrap()
        .triggers
        .country
        .controlled_states
        .insert(7, true);
    let controller = parse("set_state_controller=7").unwrap();
    assert!(
        w.project_literal_state_relations(&[
            RuntimeAction::State(7, &owner),
            RuntimeAction::Country("CCC", &controller)
        ])
        .is_err()
    );
    assert_eq!(w.states[&7].triggers.state.fully_controlled_by, before);
    assert_eq!(w.states[&8].triggers.state.fully_controlled_by, before);
    assert_eq!(
        w.eval_state(7, &parse("is_owned_by=AAA").unwrap()),
        Truth::True
    );
}
