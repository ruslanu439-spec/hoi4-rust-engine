use hoi4_data_engine::{
    country::CountryDataset,
    history::Date,
    interactive::OriginalMapSession,
    interactive_demo::build_demo,
    interactive_units::{project_static_oob_markers, select_static_oob_marker},
    navigation::{NavigationGraph, PathLayer},
    scheduler::{CivilCalendar, DateLabel, GameHour, LeapPolicy},
    topology::Topology,
    triggers::Truth,
    units::{OobCommand, UnitsDataset},
};
use std::path::PathBuf;
const LAYER: PathLayer = PathLayer::PhysicalExcludingDeclaredImpassable;
#[test]
fn demo_marker_pins_exact_declaration_and_only_advances_scenario_position() {
    let mut demo = build_demo().unwrap();
    let s = &mut demo.session;
    let static_rows = project_static_oob_markers(
        &demo.units,
        &demo.countries,
        s.map(),
        "AAA",
        OobCommand::Oob,
        "demo_aaa",
        128,
    )
    .unwrap();
    let row = &static_rows.rows[0];
    assert_eq!(row.province, 1);
    let selection = select_static_oob_marker(
        &demo.units,
        &demo.countries,
        s.map(),
        "AAA",
        OobCommand::Oob,
        "demo_aaa",
        static_rows.source.file_path,
        &row.declaration.path,
    )
    .unwrap();
    assert!(s.bind_scenario_marker(&selection, Truth::True).is_err());
    s.select_country("BBB").unwrap();
    assert!(s.bind_scenario_marker(&selection, Truth::True).is_err());
    s.select_country("AAA").unwrap();
    assert!(s.bind_scenario_marker(&selection, Truth::Unknown).is_err());
    s.start_route(1, 3, LAYER, 2).unwrap();
    assert!(s.bind_scenario_marker(&selection, Truth::True).is_err());
    s.clear_route();
    assert!(
        s.bind_scenario_marker_from_source(
            &demo.units,
            &demo.countries,
            "AAA",
            OobCommand::Oob,
            "demo_aaa",
            std::path::Path::new("wrong.txt"),
            &row.declaration.path,
            Truth::True
        )
        .is_err()
    );
    let marker = s
        .bind_scenario_marker_from_source(
            &demo.units,
            &demo.countries,
            "AAA",
            OobCommand::Oob,
            "demo_aaa",
            static_rows.source.file_path,
            &row.declaration.path,
            Truth::True,
        )
        .unwrap();
    assert_eq!(marker.country, "AAA");
    assert_eq!(marker.oob_key, "demo_aaa");
    assert_eq!(marker.command, OobCommand::Oob);
    assert_eq!(marker.source_path, static_rows.source.file_path);
    assert_eq!(marker.declaration_path, row.declaration.path);
    assert_eq!(marker.template_path, row.template.path);
    assert_eq!(
        (
            marker.original_province,
            marker.current_province,
            marker.bound_at
        ),
        (1, 1, GameHour(0))
    );
    assert_eq!(marker.hit_pixel, s.province_hit_pixel(1).unwrap());
    assert!(s.bind_scenario_marker(&selection, Truth::True).is_err());
    assert!(s.start_route(2, 3, LAYER, 1).is_err());
    assert!(s.start_explicit_route(LAYER, &[2, 3], &[1]).is_err());
    assert!(
        s.start_scenario_marker_route(3, LAYER, 0, Truth::True)
            .is_err()
    );
    assert!(
        s.start_scenario_marker_route(3, LAYER, 1, Truth::False)
            .is_err()
    );
    assert!(
        s.start_explicit_scenario_marker_route(LAYER, &[2, 3], &[1], Truth::True)
            .is_err()
    );
    assert!(
        s.start_explicit_scenario_marker_route(LAYER, &[1, 3], &[1], Truth::True)
            .is_err()
    );
    assert_eq!(s.scenario_marker().unwrap(), marker);
    let route = s
        .start_scenario_marker_route(3, LAYER, 2, Truth::True)
        .unwrap();
    assert_eq!(route.provinces, vec![1, 2, 3]);
    s.clear_route();
    assert!(s.scenario_marker().unwrap().route.is_some()); // generic cancel cannot bypass confirmation
    s.select_country("BBB").unwrap();
    assert!(
        s.start_scenario_marker_route(1, LAYER, 1, Truth::True)
            .is_err()
    );
    assert!(s.cancel_scenario_marker_route(Truth::True).is_err());
    let r = s.advance_hours(1, 1).unwrap();
    assert!(r.arrivals.is_empty());
    assert_eq!(s.scenario_marker().unwrap().current_province, 1);
    let r = s.advance_hours(4, 1).unwrap();
    assert_eq!(r.clock, GameHour(2));
    assert!(!r.reached_horizon);
    assert_eq!(s.scenario_marker().unwrap().current_province, 2);
    assert_eq!(
        s.scenario_marker().unwrap().hit_pixel,
        s.province_hit_pixel(2).unwrap()
    );
    s.select_country("AAA").unwrap();
    let before = s.scenario_marker().unwrap();
    assert!(s.cancel_scenario_marker_route(Truth::False).is_err());
    assert_eq!(s.scenario_marker().unwrap(), before);
    s.cancel_scenario_marker_route(Truth::True).unwrap();
    assert_eq!(s.scenario_marker().unwrap().current_province, 2);
    assert!(s.status().route.is_none());
    assert!(
        s.start_explicit_scenario_marker_route(LAYER, &[1, 2], &[1], Truth::True)
            .is_err()
    );
    let route = s
        .start_scenario_marker_route(3, LAYER, 1, Truth::True)
        .unwrap();
    assert_eq!(route.provinces, vec![2, 3]);
    s.advance_hours(1, 8).unwrap();
    let after = s.scenario_marker().unwrap();
    assert_eq!(after.current_province, 3);
    assert_eq!(after.original_province, 1);
    assert!(after.route.as_ref().unwrap().complete);
    assert_eq!(s.inspect_province(1).unwrap().owner.as_deref(), Some("AAA"));
    assert_eq!(s.inspect_province(3).unwrap().owner.as_deref(), Some("BBB"));
    assert_eq!(row.province, 1);
    assert_eq!(row.declaration.location, Some(1));
    assert_eq!(s.world().countries["AAA"].country_political_power, None);
    assert!(s.clear_scenario_marker(Truth::Unknown).is_err());
    assert_eq!(s.scenario_marker().unwrap(), after);
    s.clear_scenario_marker(Truth::True).unwrap();
    assert!(s.scenario_marker().is_none());
    assert!(s.status().route.is_none());
    assert_eq!(s.status().clock, GameHour(3));
    s.start_route(1, 3, LAYER, 1).unwrap();
}
#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_fin_marker_projects_exact_adjacent_static_route_without_world_change() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").unwrap());
    let date = Date(1936, 1, 1);
    let calendar = CivilCalendar::new(DateLabel::new(1936, 1, 1), LeapPolicy::Gregorian).unwrap();
    let mut s = OriginalMapSession::load(&root, date, calendar).unwrap();
    let countries = CountryDataset::load(&root, date).unwrap();
    let units = UnitsDataset::load_with_workers(&root, 6).unwrap();
    let topology = Topology::load(&root, s.map()).unwrap();
    let graph = NavigationGraph::load(&root, s.map(), &topology).unwrap();
    let rows = project_static_oob_markers(
        &units,
        &countries,
        s.map(),
        "FIN",
        OobCommand::SetOob,
        "FIN_1936",
        128,
    )
    .unwrap();
    let row = rows.rows.first().unwrap();
    let original = row.province;
    let neighbor = graph
        .neighbors(original)
        .unwrap()
        .iter()
        .find(|x| {
            x.physical_border_pixels.is_some()
                && !x.declared_impassable
                && x.province != original
                && s.province_hit_pixel(x.province).unwrap().is_some()
        })
        .unwrap()
        .province;
    let selected = select_static_oob_marker(
        &units,
        &countries,
        s.map(),
        "FIN",
        OobCommand::SetOob,
        "FIN_1936",
        rows.source.file_path,
        &row.declaration.path,
    )
    .unwrap();
    s.select_country("FIN").unwrap();
    let p0 = s.inspect_province(original).unwrap();
    let p1 = s.inspect_province(neighbor).unwrap();
    let marker = s.bind_scenario_marker(&selected, Truth::True).unwrap();
    assert_eq!(marker.original_province, original);
    assert_eq!(marker.current_province, original);
    let route = s
        .start_scenario_marker_route(neighbor, LAYER, 6, Truth::True)
        .unwrap();
    assert_eq!(route.provinces, vec![original, neighbor]);
    s.advance_hours(5, 8).unwrap();
    assert_eq!(s.scenario_marker().unwrap().current_province, original);
    let r = s.advance_hours(1, 8).unwrap();
    assert_eq!(r.arrivals.len(), 1);
    assert_eq!(s.scenario_marker().unwrap().current_province, neighbor);
    assert_eq!(s.status().clock, GameHour(6));
    assert_eq!(s.inspect_province(original).unwrap(), p0);
    assert_eq!(s.inspect_province(neighbor).unwrap(), p1);
    assert_eq!(row.declaration.location, Some(original));
    println!(
        "FIN scenario marker {:?} {:?} {original}->{neighbor}",
        marker.source_path, marker.declaration_path
    );
}
