use hoi4_data_engine::{
    WorldMap,
    history::{Date, Snapshot},
    map_preview::{CountryPalette, PixelKind, render_bmp},
    runtime::RuntimeWorld,
    script::parse,
    triggers::Truth,
};
use std::path::PathBuf;
#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_runtime_and_political_data_preview() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let mut runtime = RuntimeWorld::load(&root, Date(1936, 1, 1)).unwrap();
    assert_eq!(runtime.countries.len(), 364);
    assert_eq!(runtime.states.len(), 1081);
    assert_eq!(runtime.country_diagnostics.len(), 1);
    assert!(runtime.country_diagnostics[0].contains("deferred incomplete future suffix"));
    assert_eq!(
        runtime.eval_country("NOR", &parse("tag=NOR has_government=democratic").unwrap()),
        Truth::True
    );
    assert_eq!(
        runtime.eval_country("GER", &parse("tag=GER has_government=fascism").unwrap()),
        Truth::True
    );
    assert_eq!(
        runtime.eval_state(64, &parse("is_owned_by=GER").unwrap()),
        Truth::True
    );
    assert_eq!(
        runtime.eval_country("GER", &parse("has_dlc=\"unknown fixture DLC\"").unwrap()),
        Truth::Unknown
    );
    let effect = parse("if={limit={tag=GER} set_country_flag=rust_integration_test}").unwrap();
    assert!(runtime.execute_country("GER", &effect).unwrap().complete());
    assert_eq!(
        runtime.eval_country(
            "GER",
            &parse("has_country_flag=rust_integration_test").unwrap()
        ),
        Truth::True
    );
    assert_eq!(
        runtime.eval_country(
            "FRA",
            &parse("has_country_flag=rust_integration_test").unwrap()
        ),
        Truth::Unknown
    );
    let world = WorldMap::load(&root).unwrap();
    let state = Snapshot::load(&root, Date(1936, 1, 1)).unwrap();
    let palette = CountryPalette::load(&root, &state).unwrap();
    let stats = render_bmp(&world, &state, &palette, std::io::sink()).unwrap();
    assert_eq!((stats.width, stats.height), (5632, 2048));
    assert_eq!(stats.owner_pixels.len(), 90);
    assert_eq!(stats.pixel_counts[&PixelKind::Owned], 4052725);
    assert_eq!(stats.pixel_counts[&PixelKind::Sea], 7431216);
    assert_eq!(stats.pixel_counts[&PixelKind::Lake], 50395);
    assert!(stats.missing_owner_colors.is_empty());
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_world_explicit_multiscope_batch_commits_or_rolls_back() {
    use hoi4_data_engine::runtime::{RuntimeAction, RuntimeBatchError};
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let mut world = RuntimeWorld::load(&root, Date(1936, 1, 1)).unwrap();
    let set = parse("set_country_flag=rust_batch_fixture").unwrap();
    let state = parse("add_claim_by=FRA").unwrap();
    let unknown = parse("set_country_flag=other unsupported_fixture=yes").unwrap();
    let baseline_claim = world.states[&64].triggers.state.claims.get("FRA").copied();
    let failed = world.execute_batch(&[
        RuntimeAction::Country("GER", &set),
        RuntimeAction::State(64, &state),
        RuntimeAction::Country("FRA", &unknown),
    ]);
    assert!(matches!(
        failed,
        Err(RuntimeBatchError::Halted {
            action_index: 2,
            ..
        })
    ));
    assert_eq!(
        world.eval_country(
            "GER",
            &parse("has_country_flag=rust_batch_fixture").unwrap()
        ),
        Truth::Unknown
    );
    assert_eq!(
        world.eval_country("FRA", &parse("has_country_flag=other").unwrap()),
        Truth::Unknown
    );
    assert_eq!(
        world.states[&64].triggers.state.claims.get("FRA").copied(),
        baseline_claim
    );
    let report = world
        .execute_batch(&[
            RuntimeAction::Country("GER", &set),
            RuntimeAction::State(64, &state),
        ])
        .unwrap();
    assert_eq!(report.len(), 2);
    assert!(report.iter().all(|r| r.complete()));
    assert_eq!(
        world.eval_country(
            "GER",
            &parse("has_country_flag=rust_batch_fixture").unwrap()
        ),
        Truth::True
    );
    assert_eq!(
        world.states[&64].triggers.state.claims.get("FRA"),
        Some(&true)
    );
    assert_eq!(
        world.eval_state(64, &parse("is_owned_by=GER").unwrap()),
        Truth::True
    );
    assert_eq!((world.countries.len(), world.states.len()), (364, 1081));
}

#[test]
fn explicit_subtree_masks_reach_runtime_history_loader() {
    use hoi4_data_engine::mod_overlay::SubtreeLayer;
    use std::{
        fs,
        path::Path,
        time::{SystemTime, UNIX_EPOCH},
    };
    struct Fixture(PathBuf);
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let fixture = Fixture(
        std::env::temp_dir().join(format!("hoi4-runtime-mask-{}-{unique}", std::process::id())),
    );
    fs::create_dir(&fixture.0).unwrap();
    let write = |path: &str, content: &str| {
        let file = fixture.0.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content).unwrap();
    };
    write(
        "base/common/country_tags/00.txt",
        "AAA=\"countries/A.txt\" BBB=\"countries/B.txt\"",
    );
    write(
        "base/history/countries/AAA - A.txt",
        "set_country_flag=base set_variable={x=4}",
    );
    write(
        "base/history/countries/BBB - B.txt",
        "set_country_flag=preserved",
    );
    write(
        "base/history/states/old1.txt",
        "state={id=1 history={owner=AAA}}",
    );
    write(
        "base/history/states/old2.txt",
        "state={id=2 history={owner=AAA}}",
    );
    write(
        "layer/history/states/new1.txt",
        "state={id=1 history={owner=BBB add_core_of=BBB}}",
    );
    write(
        "layer/history/states/nested/ignored.txt",
        "state={id=99 history={owner=BBB}}",
    );
    let base = fixture.0.join("base");
    let layer = fixture.0.join("layer");
    let masks = vec![PathBuf::from("history/states")];
    let date = Date(1936, 1, 1);
    let merged = RuntimeWorld::load_merge_only(&base, &[layer.clone()], date).unwrap_err();
    assert!(merged.contains("duplicate state ID"), "{merged}");
    let masked = RuntimeWorld::load_with_subtree_replacements(
        &base,
        &[SubtreeLayer {
            root: layer.clone(),
            replace_subtrees: masks.clone(),
        }],
        date,
    )
    .unwrap();
    assert_eq!(masked.states.keys().copied().collect::<Vec<_>>(), vec![1]);
    assert_eq!(
        masked.eval_state(1, &parse("is_owned_by=BBB is_core_of=BBB").unwrap()),
        Truth::True
    );
    assert_eq!(
        masked.eval_state(2, &parse("is_owned_by=AAA").unwrap()),
        Truth::Unknown
    );
    assert_eq!(
        masked.eval_country("AAA", &parse("has_country_flag=base").unwrap()),
        Truth::True
    );
    assert_eq!(
        masked.eval_country("BBB", &parse("has_country_flag=preserved").unwrap()),
        Truth::True
    );
    assert_eq!(masked.countries["AAA"].variables["x"], 4.0);
    fs::create_dir(fixture.0.join("empty")).unwrap();
    let empty = RuntimeWorld::load_with_subtree_replacements(
        &base,
        &[SubtreeLayer {
            root: fixture.0.join("empty"),
            replace_subtrees: masks,
        }],
        date,
    )
    .unwrap_err();
    assert!(
        empty.contains("no explicit replacement data files in")
            && empty.contains(&Path::new("history/states").display().to_string()),
        "{empty}"
    );
    assert!(base.join("history/states/old1.txt").is_file());
    assert!(base.join("history/states/old2.txt").is_file());
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_literal_state_relation_fragments_are_projected_without_inferred_side_effects() {
    use hoi4_data_engine::runtime::RuntimeAction;
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let docs =
        std::fs::read_to_string(root.join("documentation/effects_documentation.md")).unwrap();
    for (command, scope, description) in [
        (
            "set_state_controller",
            "COUNTRY",
            "set controller for state",
        ),
        (
            "transfer_state",
            "COUNTRY",
            "set owner and controller for state",
        ),
        (
            "set_state_owner_to",
            "STATE",
            "Set owner of a state to a given country",
        ),
    ] {
        let section = docs
            .split_once(&format!("## {command}\n"))
            .map(|(_, rest)| rest)
            .or_else(|| {
                docs.split_once(&format!("## {command}\r\n"))
                    .map(|(_, rest)| rest)
            })
            .unwrap();
        let section = section.split("\n## ").next().unwrap();
        assert!(section.contains(&format!("Supported Scopes: {scope}")));
        assert!(section.contains(description));
    }
    let france = std::fs::read_to_string(root.join("events/France.txt")).unwrap();
    let controller = parse(
        france
            .lines()
            .find(|l| l.trim() == "set_state_controller = 28")
            .unwrap(),
    )
    .unwrap();
    let denmark = std::fs::read_to_string(root.join("events/AAT_Denmark.txt")).unwrap();
    let transfer = parse(
        denmark
            .lines()
            .find(|l| l.trim() == "transfer_state = 99")
            .unwrap(),
    )
    .unwrap();
    let owner_script =
        std::fs::read_to_string(root.join("common/scripted_effects/ITA_scripted_effects.txt"))
            .unwrap();
    let owner = parse(
        owner_script
            .lines()
            .find(|l| l.trim() == "set_state_owner_to = RDS")
            .unwrap(),
    )
    .unwrap();
    let mut w = RuntimeWorld::load(&root, Date(1936, 1, 1)).unwrap();
    let original_owner = w.states[&28].triggers.state.owner.clone();
    let original_cores = w.states[&99].triggers.state.cores.clone();

    // These are explicit caller-selected literal fragments, not proof that
    // their original guards/events are true or that their scopes match a campaign.
    assert_eq!(
        w.project_literal_state_relations(&[
            RuntimeAction::Country("GER", &controller),
            RuntimeAction::Country("GER", &transfer)
        ])
        .unwrap(),
        2
    );
    assert_eq!(w.states[&28].triggers.state.owner, original_owner);
    assert_eq!(
        w.eval_country(
            "GER",
            &parse("controls_state=28 controls_state=99").unwrap()
        ),
        Truth::True
    );
    assert_eq!(
        w.eval_country("FRA", &parse("controls_state=28").unwrap()),
        Truth::Unknown
    );
    assert_eq!(
        w.eval_state(99, &parse("is_owned_by=GER").unwrap()),
        Truth::True
    );
    assert_eq!(w.states[&99].triggers.state.cores, original_cores);

    // The literal dynamic-country target in this source fragment is not
    // present in original initialized facts, and must not materialize a country.
    assert!(!w.countries.contains_key("RDS"));
    assert!(
        w.project_literal_state_relations(&[RuntimeAction::State(99, &owner)])
            .is_err()
    );
    assert_eq!(
        w.eval_state(99, &parse("is_owned_by=GER").unwrap()),
        Truth::True
    );
    assert_eq!((w.countries.len(), w.states.len()), (364, 1081));
}
