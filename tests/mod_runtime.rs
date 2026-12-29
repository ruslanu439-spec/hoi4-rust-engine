use hoi4_data_engine::{history::Date, runtime::RuntimeWorld, script::parse, triggers::Truth};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let p = std::env::temp_dir().join(format!(
            "hoi4-overlay-runtime-{}-{stamp}",
            std::process::id()
        ));
        fs::create_dir(&p).unwrap();
        Self(p)
    }
    fn write(&self, root: &str, relative: &str, data: &str) {
        let path = self.0.join(root).join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }
    fn root(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
#[test]
fn explicit_merge_only_overlay_reaches_runtime_with_replaced_and_added_files() {
    let f = Fixture::new();
    f.write(
        "base",
        "common/country_tags/00.txt",
        "AAA=\"countries/A.txt\" BBB=\"countries/B.txt\"",
    );
    f.write(
        "base",
        "history/countries/AAA - A.txt",
        "set_country_flag=base",
    );
    f.write(
        "base",
        "history/countries/BBB - B.txt",
        "set_country_flag=preserved",
    );
    f.write(
        "base",
        "history/states/1.txt",
        "state={id=1 history={owner=AAA}}",
    );
    f.write(
        "mod1",
        "history/countries/AAA - A.txt",
        "set_country_flag=modded",
    );
    f.write(
        "mod1",
        "common/country_tags/01.txt",
        "CCC=\"countries/C.txt\"",
    );
    f.write(
        "mod1",
        "history/countries/CCC - C.txt",
        "set_country_flag=added",
    );
    f.write(
        "mod2",
        "history/states/1.txt",
        "state={id=1 history={owner=CCC}}",
    );
    let world = RuntimeWorld::load_merge_only(
        &f.root("base"),
        &[f.root("mod1"), f.root("mod2")],
        Date(1936, 1, 1),
    )
    .unwrap();
    assert_eq!(world.countries.len(), 3);
    assert_eq!(world.states.len(), 1);
    assert_eq!(
        world.eval_country("AAA", &parse("has_country_flag=modded").unwrap()),
        Truth::True
    );
    assert_eq!(
        world.eval_country("AAA", &parse("has_country_flag=base").unwrap()),
        Truth::Unknown
    );
    assert_eq!(
        world.eval_country("BBB", &parse("has_country_flag=preserved").unwrap()),
        Truth::True
    );
    assert_eq!(
        world.eval_state(1, &parse("is_owned_by=CCC").unwrap()),
        Truth::True
    );
}
#[test]
fn overlay_rejects_duplicate_state_ids_in_distinct_files() {
    let f = Fixture::new();
    f.write(
        "base",
        "common/country_tags/00.txt",
        "AAA=\"countries/A.txt\"",
    );
    f.write(
        "base",
        "history/countries/AAA - A.txt",
        "set_country_flag=base",
    );
    f.write(
        "base",
        "history/states/1.txt",
        "state={id=1 history={owner=AAA}}",
    );
    f.write(
        "mod1",
        "history/states/different.txt",
        "state={id=1 history={owner=AAA}}",
    );
    let e = RuntimeWorld::load_merge_only(&f.root("base"), &[f.root("mod1")], Date(1936, 1, 1))
        .unwrap_err();
    assert!(e.contains("duplicate state ID"), "{e}");
}
#[test]
#[ignore = "requires original installation; set HOI4_DIR"]
fn zero_layer_runtime_matches_original_roster_and_explicit_observations() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let date = Date(1936, 1, 1);
    let original = RuntimeWorld::load(Path::new(&root), date).unwrap();
    let merge = RuntimeWorld::load_merge_only(&root, &[], date).unwrap();
    assert_eq!(
        original.countries.keys().collect::<Vec<_>>(),
        merge.countries.keys().collect::<Vec<_>>()
    );
    assert_eq!(
        original.states.keys().collect::<Vec<_>>(),
        merge.states.keys().collect::<Vec<_>>()
    );
    assert_eq!(
        original.unimplemented_country_commands,
        merge.unimplemented_country_commands
    );
    assert_eq!(
        original.unimplemented_state_commands,
        merge.unimplemented_state_commands
    );
    for (tag, facts) in &original.countries {
        assert_eq!(facts.variables, merge.countries[tag].variables);
        assert_eq!(
            facts.triggers.country.flags,
            merge.countries[tag].triggers.country.flags
        );
    }
    for (id, facts) in &original.states {
        assert_eq!(
            facts.triggers.state.owner,
            merge.states[id].triggers.state.owner
        );
        assert_eq!(
            facts.triggers.state.cores,
            merge.states[id].triggers.state.cores
        );
    }
}
