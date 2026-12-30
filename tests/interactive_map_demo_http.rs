#[path = "../examples/interactive_map.rs"]
mod app;

#[test]
fn demo_flag_is_exact_and_original_path_unchanged() {
    use std::ffi::OsString;
    let args = |rows: &[&str]| rows.iter().map(OsString::from).collect::<Vec<_>>();
    assert_eq!(
        app::parse_launch(&args(&["--demo", "8766"]))
            .unwrap()
            .is_demo(),
        true
    );
    assert_eq!(
        app::parse_launch(&args(&["C:\\Games\\HOI4", "8766"]))
            .unwrap()
            .is_demo(),
        false
    );
    for invalid in [
        vec!["--demo"],
        vec!["--demo", "0"],
        vec!["--demo", "8766", "extra"],
        vec!["--other", "8766"],
    ] {
        assert!(app::parse_launch(&args(&invalid)).is_err());
    }
}

#[test]
fn synthetic_page_never_labels_map_as_original() {
    let demo = app::page_html(true);
    assert!(demo.contains("DEMO"));
    assert!(demo.contains("Синтетическая карта"));
    assert!(!demo.contains("Оригинальные данные"));
    assert!(!demo.contains("Карта из установленной игры"));
    assert!(app::page_html(false).contains("Оригинальные данные"));
}

#[test]
fn same_http_dispatch_projects_demo_route_at_exact_hours() {
    let mut demo = app::DemoHttpHarness::new().unwrap();
    let get = |path: &str| format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:8766\r\n\r\n");
    let post = |path: &str, body: &str| {
        format!(
            "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:8766\r\nOrigin: http://127.0.0.1:8766\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
    };
    assert_eq!(
        demo.request(&get("/api/countries")).unwrap(),
        r#"{"tags":["AAA","BBB"]}"#
    );
    assert!(
        demo.request(&get("/api/inspect?x=100&y=240"))
            .unwrap()
            .contains(r#""id":1"#)
    );
    demo.request(&post("/api/country", "tag=AAA")).unwrap();
    let oob = demo
        .request(&get(
            "/api/oob?tag=AAA&command=oob&key=demo_aaa&offset=0&limit=2",
        ))
        .unwrap();
    assert!(oob.contains(r#""total":2"#));
    let route = demo
        .request(&post("/api/route", "from=1&to=3&hours=2"))
        .unwrap();
    assert!(route.contains(r#""provinces":[1, 2, 3]"#));
    for (hour, arrived) in [(1, 1), (2, 2), (3, 2), (4, 3)] {
        let status = demo.request(&post("/api/advance", "hours=1")).unwrap();
        assert!(status.contains(&format!(r#""clock":{hour},"#)));
        assert!(status.contains(&format!(r#""last_arrived":{arrived},"#)));
        if hour == 4 {
            assert!(status.contains(r#""complete":true"#));
        }
    }
    let focus = demo
        .request(&get("/api/focus?tag=AAA&id=AAA_demo"))
        .unwrap();
    assert!(focus.contains(r#""completion":"unknown""#));
    assert!(
        demo.request(&post(
            "/api/focus-complete",
            "tag=AAA&id=AAA_demo&confirmed=yes"
        ))
        .is_err()
    );
    demo.request(&post(
        "/api/focus-observe",
        "tag=AAA&id=AAA_demo&kind=focus&fact=AAA_demo&value=no&confirmed=yes",
    ))
    .unwrap();
    demo.request(&post(
        "/api/focus-observe",
        "tag=AAA&id=AAA_demo&kind=power&fact=power&value=50&confirmed=yes",
    ))
    .unwrap();
    let receipt = demo
        .request(&post(
            "/api/focus-complete",
            "tag=AAA&id=AAA_demo&confirmed=yes",
        ))
        .unwrap();
    assert!(receipt.contains(r#""applied":1"#));
    assert!(receipt.contains(r#""political_power":55"#));
    assert!(
        demo.request(&get("/api/status"))
            .unwrap()
            .contains(r#""clock":4,"#)
    );
}
