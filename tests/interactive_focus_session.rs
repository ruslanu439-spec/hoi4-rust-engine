use hoi4_data_engine::{
    Province, Raster, State, WorldMap,
    country::CountrySnapshot,
    events::{Catalog, FileKind},
    focus_rules::FocusCompletionError,
    history::{Date, Snapshot, read_state_snapshot},
    interactive::{FocusFactInput, InteractiveFocusError, OriginalMapSession},
    map_preview::CountryPalette,
    navigation::NavigationGraph,
    runtime::RuntimeWorld,
    scheduler::{CivilCalendar, DateLabel, GameHour, LeapPolicy},
    topology::Topology,
    triggers::Truth,
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::PathBuf,
};
fn calendar() -> CivilCalendar {
    CivilCalendar::new(DateLabel::new(1936, 1, 1), LeapPolicy::Gregorian).unwrap()
}
fn obs(id: &str, completed: bool) -> FocusFactInput {
    FocusFactInput {
        id: id.into(),
        completed,
    }
}
fn fixture() -> (OriginalMapSession, Catalog) {
    let map = WorldMap {
        provinces: BTreeMap::from([(
            1,
            Province {
                id: 1,
                rgb: [1, 2, 3],
                kind: "land".into(),
                coastal: false,
                terrain: "plains".into(),
                continent: 1,
            },
        )]),
        states: BTreeMap::from([(
            7,
            State {
                id: 7,
                name: "fixture".into(),
                provinces: vec![1],
            },
        )]),
        province_to_state: HashMap::from([(1, 7)]),
        raster: Raster {
            width: 1,
            height: 1,
            colors: vec![[1, 2, 3]],
        },
        pixels_by_province: HashMap::from([(1, 1)]),
        unknown_colors: HashMap::new(),
        warnings: vec![],
    };
    let history = Snapshot {
        states: BTreeMap::from([(
            7,
            read_state_snapshot("state={id=7 history={owner=AAA}}", Date(1936, 1, 1)).unwrap(),
        )]),
        country_tags: BTreeSet::from(["AAA".into(), "BBB".into()]),
        unknown_owners: BTreeSet::new(),
        deferred_commands: 0,
    };
    let mut w = RuntimeWorld::default();
    for tag in ["AAA", "BBB"] {
        w.insert_country(tag, &CountrySnapshot::default());
    }
    for state in history.states.values() {
        w.insert_state(state);
    }
    let topology = Topology {
        physical_borders: BTreeMap::new(),
        special_links: vec![],
        railways: vec![],
        supply_nodes: vec![],
        warnings: vec![],
    };
    let nav = NavigationGraph::from_topology([1], &topology, BTreeMap::new()).unwrap();
    let session =
        OriginalMapSession::from_parts(map, history, w, nav, CountryPalette::default(), calendar())
            .unwrap();
    let mut c = Catalog::default();
    assert!(c.add_text("common/national_focus/fixture.txt".into(),FileKind::Focus,"focus_tree={id=fixture focus={id=AAA_test prerequisite={focus=pre} mutually_exclusive={focus=rival} available={date>1936.1.1} completion_reward={add_political_power=5 set_global_flag=done}} focus={id=AAA_bad completion_reward={set_global_flag=bad add_political_power=5 unsupported_fixture=yes}} focus={id=pre completion_reward={}} focus={id=rival completion_reward={}} focus={id=AAA_duplicate completion_reward={}} focus={id=AAA_duplicate completion_reward={}}}"));
    c.finish();
    (session, c)
}
#[test]
fn selected_focus_requires_source_related_confirmed_observations_and_atomic_completion() {
    let (mut s, c) = fixture();
    assert!(s.list_focus_candidates(&c, "", 5).is_err());
    assert!(s.inspect_focus(&c, "AAA_test").is_err());
    s.select_country("AAA").unwrap();
    let list = s.list_focus_candidates(&c, "", 128).unwrap();
    assert_eq!(
        list.iter()
            .map(|c| c.selection.id.as_str())
            .collect::<Vec<_>>(),
        vec!["AAA_bad", "AAA_test"]
    );
    assert!(s.list_focus_candidates(&c, "", 129).is_err());
    assert!(s.inspect_focus(&c, "AAA_duplicate").is_err());
    let details = s.inspect_focus(&c, "AAA_test").unwrap();
    assert_eq!(details.completion, Truth::Unknown);
    assert_eq!(details.checks.prerequisites, Truth::Unknown);
    assert_eq!(details.checks.exclusive_clear, Truth::Unknown);
    assert_eq!(details.checks.available, Truth::False);
    assert_eq!(details.prerequisite_groups, vec![vec!["pre"]]);
    assert_eq!(details.exclusive_groups, vec![vec!["rival"]]);
    let selection = details.candidate.selection;
    let mut forged = selection.clone();
    forged.entry_path.push(999);
    assert!(
        s.observe_focus_inputs(
            &c,
            &forged,
            &[obs("AAA_test", false)],
            Some(50.),
            None,
            Truth::True
        )
        .is_err()
    );
    assert!(
        s.observe_focus_inputs(
            &c,
            &selection,
            &[obs("AAA_test", false), obs("unrelated", true)],
            Some(50.),
            None,
            Truth::True
        )
        .is_err()
    );
    assert!(
        s.observe_focus_inputs(
            &c,
            &selection,
            &[obs("AAA_test", false), obs("AAA_test", false)],
            Some(50.),
            None,
            Truth::True
        )
        .is_err()
    );
    assert!(
        s.observe_focus_inputs(
            &c,
            &selection,
            &[obs("AAA_test", false)],
            Some(50.),
            None,
            Truth::False
        )
        .is_err()
    );
    assert!(
        s.observe_focus_inputs(
            &c,
            &selection,
            &[obs("AAA_test", false)],
            Some(f64::NAN),
            None,
            Truth::True
        )
        .is_err()
    );
    assert!(
        s.world().countries["AAA"]
            .triggers
            .country
            .completed_focuses
            .is_empty()
    );
    assert_eq!(s.world().countries["AAA"].country_political_power, None);
    s.observe_focus_inputs(
        &c,
        &selection,
        &[
            obs("AAA_test", false),
            obs("pre", true),
            obs("rival", false),
        ],
        Some(50.),
        None,
        Truth::True,
    )
    .unwrap();
    assert!(
        s.observe_focus_inputs(
            &c,
            &selection,
            &[obs("rival", true)],
            None,
            None,
            Truth::True
        )
        .is_err()
    );
    assert!(
        s.observe_focus_inputs(&c, &selection, &[], Some(51.), None, Truth::True)
            .is_err()
    );
    assert_eq!(
        s.inspect_focus(&c, "AAA_test")
            .unwrap()
            .represented_eligibility,
        Truth::False
    );
    assert!(
        s.project_confirmed_focus_completion(&c, &selection, Truth::True)
            .is_err()
    );
    assert_eq!(
        s.world().countries["AAA"].country_political_power,
        Some(50.)
    );
    s.advance_hours(24, 8).unwrap();
    assert_eq!(
        s.inspect_focus(&c, "AAA_test")
            .unwrap()
            .represented_eligibility,
        Truth::True
    );
    s.select_country("BBB").unwrap();
    assert!(
        s.project_confirmed_focus_completion(&c, &selection, Truth::True)
            .is_err()
    );
    s.select_country("AAA").unwrap();
    assert!(
        s.project_confirmed_focus_completion(&c, &selection, Truth::False)
            .is_err()
    );
    let r = s
        .project_confirmed_focus_completion(&c, &selection, Truth::True)
        .unwrap();
    assert_eq!((r.id.as_str(), r.applied), ("AAA_test", 2));
    assert_eq!(
        s.world().countries["AAA"].country_political_power,
        Some(55.)
    );
    assert_eq!(s.world().countries["BBB"].country_political_power, None);
    assert_eq!(s.world().global_flags.get("done"), Some(&true));
    assert_eq!(s.status().clock, GameHour(24));
    assert_eq!(
        s.inspect_focus(&c, "AAA_test").unwrap().completion,
        Truth::True
    );
    assert!(matches!(
        s.project_confirmed_focus_completion(&c, &selection, Truth::True),
        Err(InteractiveFocusError::Native(
            FocusCompletionError::CompletionNotKnownIncomplete(Truth::True)
        ))
    ));
    let bad = s.inspect_focus(&c, "AAA_bad").unwrap().candidate.selection;
    s.observe_focus_inputs(&c, &bad, &[obs("AAA_bad", false)], None, None, Truth::True)
        .unwrap();
    assert!(matches!(
        s.project_confirmed_focus_completion(&c, &bad, Truth::True),
        Err(InteractiveFocusError::Native(
            FocusCompletionError::RewardHalt { .. }
        ))
    ));
    assert_eq!(
        s.world().countries["AAA"].country_political_power,
        Some(55.)
    );
    assert!(!s.world().global_flags.contains_key("bad"));
    assert_eq!(
        s.inspect_focus(&c, "AAA_bad").unwrap().completion,
        Truth::False
    );
    assert_eq!(s.status().clock, GameHour(24));
}
#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_arg_focus_confirmed_reward_with_explicit_slots_and_prerequisite() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").unwrap());
    let mut s = OriginalMapSession::load(&root, Date(1936, 1, 1), calendar()).unwrap();
    let c = Catalog::load(&root).unwrap();
    s.select_country("ARG").unwrap();
    let id = "ARG_universidad_de_buenos_aires";
    let candidates = s.list_focus_candidates(&c, id, 16).unwrap();
    let candidate = candidates.iter().find(|c| c.selection.id == id).unwrap();
    assert!(candidate.selection.source_path.ends_with("argentina.txt"));
    let details = s.inspect_focus(&c, id).unwrap();
    assert_eq!(details.completion, Truth::Unknown);
    assert_eq!(
        details.prerequisite_groups,
        vec![vec!["ARG_towards_a_greater_argentina"]]
    );
    assert_eq!(details.research_slots, None); // no fabricated historical initial slots
    let selection = details.candidate.selection;
    assert!(
        s.project_confirmed_focus_completion(&c, &selection, Truth::True)
            .is_err()
    );
    s.observe_focus_inputs(
        &c,
        &selection,
        &[obs(id, false), obs("ARG_towards_a_greater_argentina", true)],
        None,
        Some(3),
        Truth::True,
    )
    .unwrap();
    assert_eq!(
        s.inspect_focus(&c, id).unwrap().represented_eligibility,
        Truth::True
    );
    assert!(
        s.project_confirmed_focus_completion(&c, &selection, Truth::False)
            .is_err()
    );
    assert_eq!(s.inspect_country("ARG").unwrap().research_slots, Some(3));
    let r = s
        .project_confirmed_focus_completion(&c, &selection, Truth::True)
        .unwrap();
    assert_eq!((r.id.as_str(), r.applied), (id, 1));
    assert_eq!(s.inspect_country("ARG").unwrap().research_slots, Some(4));
    assert_eq!(s.inspect_country("GER").unwrap().research_slots, None);
    assert_eq!(s.status().clock, GameHour(0));
    assert_eq!(s.inspect_focus(&c, id).unwrap().completion, Truth::True);
    assert!(
        s.project_confirmed_focus_completion(&c, &selection, Truth::True)
            .is_err()
    );
}

#[test]
fn same_coordinate_replacement_focus_content_cannot_reuse_old_selection() {
    let (mut session, original) = fixture();
    session.select_country("AAA").unwrap();
    let selection = session
        .inspect_focus(&original, "AAA_test")
        .unwrap()
        .candidate
        .selection;
    session
        .observe_focus_inputs(
            &original,
            &selection,
            &[
                obs("AAA_test", false),
                obs("pre", true),
                obs("rival", false),
            ],
            Some(50.),
            None,
            Truth::True,
        )
        .unwrap();
    session.advance_hours(24, 8).unwrap();
    for (gate, reward) in [
        ("date>1936.1.1", "add_political_power=99"),
        ("always=yes", "add_political_power=5 set_global_flag=done"),
    ] {
        let mut replacement = Catalog::default();
        assert!(replacement.add_text("common/national_focus/fixture.txt".into(),FileKind::Focus,&format!("focus_tree={{id=fixture focus={{id=AAA_test prerequisite={{focus=pre}} mutually_exclusive={{focus=rival}} available={{{gate}}} completion_reward={{{reward}}}}}}}")));
        replacement.finish();
        let new = session
            .inspect_focus(&replacement, "AAA_test")
            .unwrap()
            .candidate
            .selection;
        assert_eq!(new.entry_path, selection.entry_path);
        assert_eq!(new.source_path, selection.source_path);
        assert_eq!(
            session.observe_focus_inputs(
                &replacement,
                &selection,
                &[obs("AAA_test", false)],
                None,
                None,
                Truth::True
            ),
            Err(InteractiveFocusError::StaleSelection)
        );
        assert_eq!(
            session.project_confirmed_focus_completion(&replacement, &selection, Truth::True),
            Err(InteractiveFocusError::StaleSelection)
        );
        assert_eq!(
            session.inspect_country("AAA").unwrap().political_power,
            Some(50.)
        );
    }
    assert_eq!(
        session
            .project_confirmed_focus_completion(&original, &selection, Truth::True)
            .unwrap()
            .applied,
        2
    );
}
