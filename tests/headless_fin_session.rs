#[allow(dead_code)]
#[path = "../examples/headless_fin_session.rs"]
mod scenario;

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_fin_monotone_independent_event_economy_and_movement_session() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    scenario::run(&root);
}
