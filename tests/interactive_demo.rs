use hoi4_data_engine::{
    interactive::FocusFactInput, interactive_demo::build_demo,
    interactive_units::project_static_oob_markers, navigation::PathLayer, scheduler::GameHour,
    triggers::Truth, units::OobCommand,
};
#[test]
fn synthetic_demo_uses_actual_session_route_and_static_data_without_assets() {
    let mut d = build_demo().unwrap();
    let s = &mut d.session;
    assert_eq!(s.map_dimensions(), (900, 480));
    assert_eq!(s.country_tags(), vec!["AAA", "BBB"]);
    assert_eq!(s.click_province(100, 240).unwrap().id, 1);
    assert_eq!(s.click_province(450, 240).unwrap().id, 2);
    assert_eq!(
        s.click_province(800, 240).unwrap().owner.as_deref(),
        Some("BBB")
    );
    assert_eq!(&s.render_map_bmp().unwrap()[..2], b"BM");
    s.select_country("AAA").unwrap();
    let p = project_static_oob_markers(
        &d.units,
        &d.countries,
        s.map(),
        "AAA",
        OobCommand::Oob,
        "demo_aaa",
        4,
    )
    .unwrap();
    assert_eq!(
        p.rows.iter().map(|r| r.province).collect::<Vec<_>>(),
        vec![1, 2]
    );
    assert!(p.unresolved.is_empty());
    let path = s.start_route(1, 3, PathLayer::Physical, 2).unwrap();
    assert_eq!(path.provinces, vec![1, 2, 3]);
    assert_eq!(s.advance_to(GameHour(4), 1).unwrap().clock, GameHour(2));
    assert_eq!(s.advance_to(GameHour(4), 1).unwrap().arrivals[0].to, 3);
    assert_eq!(s.status().clock, GameHour(4));
    assert_eq!(s.inspect_province(3).unwrap().owner.as_deref(), Some("BBB"));
}
#[test]
fn synthetic_focus_is_explicit_and_never_automatic() {
    let mut d = build_demo().unwrap();
    let s = &mut d.session;
    s.select_country("AAA").unwrap();
    let details = s.inspect_focus(&d.focus_catalog, "AAA_demo").unwrap();
    assert_eq!(details.completion, Truth::Unknown);
    let pick = details.candidate.selection;
    s.observe_focus_inputs(
        &d.focus_catalog,
        &pick,
        &[FocusFactInput {
            id: "AAA_demo".into(),
            completed: false,
        }],
        Some(50.),
        None,
        Truth::True,
    )
    .unwrap();
    let receipt = s
        .project_confirmed_focus_completion(&d.focus_catalog, &pick, Truth::True)
        .unwrap();
    assert_eq!(receipt.applied, 1);
    assert_eq!(
        s.world().countries["AAA"].country_political_power,
        Some(55.)
    );
    assert!(
        s.project_confirmed_focus_completion(&d.focus_catalog, &pick, Truth::True)
            .is_err()
    );
    assert_eq!(s.status().clock, GameHour(0));
}
