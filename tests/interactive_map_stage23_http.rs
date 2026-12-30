#[path = "../examples/interactive_map.rs"]
mod app;

#[test]
fn event_and_production_methods_are_exact() {
    let host = "127.0.0.1:8766";
    let get = |p: &str| format!("GET {p} HTTP/1.1\r\nHost: {host}\r\n\r\n");
    let post = |p: &str, origin: &str| {
        format!(
            "POST {p} HTTP/1.1\r\nHost: {host}\r\nOrigin: {origin}\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: 0\r\n\r\n"
        )
    };
    for p in [
        "/api/event-list?tag=AAA&query=demo&scheduled=0&limit=64",
        "/api/event?tag=AAA&index=0&scheduled=0",
        "/api/production",
    ] {
        assert!(app::parse_request(get(p).as_bytes(), host).is_ok(), "{p}");
    }
    for p in [
        "/api/event-project",
        "/api/production-start",
        "/api/production-advance",
        "/api/production-reset",
    ] {
        assert!(app::parse_request(get(p).as_bytes(), host).is_err());
        assert!(app::parse_request(post(p, "http://127.0.0.1:8766").as_bytes(), host).is_ok());
        assert!(app::parse_request(post(p, "https://other.invalid").as_bytes(), host).is_err());
    }
}

#[test]
fn strict_scenario_integers_and_options() {
    assert_eq!(app::scenario_number("1000000000").unwrap(), 1_000_000_000);
    for bad in ["1000000001", "-1", "+1", "1.0", "1e3", ""] {
        assert!(app::scenario_number(bad).is_err(), "{bad}")
    }
    assert_eq!(app::event_option("none").unwrap(), None);
    assert_eq!(app::event_option("0").unwrap(), Some(0));
    assert!(app::event_option("auto").is_err());
}

#[test]
fn demo_event_and_production_require_explicit_inputs_and_stay_independent() {
    let mut d = app::DemoHttpHarness::new().unwrap();
    let get = |p: &str| format!("GET {p} HTTP/1.1\r\nHost: 127.0.0.1:8766\r\n\r\n");
    let post = |p: &str, b: &str| {
        format!(
            "POST {p} HTTP/1.1\r\nHost: 127.0.0.1:8766\r\nOrigin: http://127.0.0.1:8766\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{b}",
            b.len()
        )
    };
    d.request(&post("/api/country", "tag=AAA")).unwrap();
    let list = d
        .request(&get(
            "/api/event-list?tag=AAA&query=demo.2&scheduled=0&limit=64",
        ))
        .unwrap();
    assert!(list.contains(r#""id":"demo.2""#));
    let event = d
        .request(&get("/api/event?tag=AAA&index=0&scheduled=0"))
        .unwrap();
    assert!(event.contains(r#""due":2"#));
    let selected = "tag=AAA&index=0&scheduled=0&option=0&confirmed=yes";
    assert!(d.request(&post("/api/event-project", selected)).is_err());
    d.request(&post(
        "/api/focus-observe",
        "tag=AAA&id=AAA_demo&kind=power&fact=power&value=50&confirmed=yes",
    ))
    .unwrap();
    for _ in 0..2 {
        d.request(&post("/api/advance", "hours=1")).unwrap();
    }
    assert!(
        d.request(&post(
            "/api/event-project",
            "tag=AAA&index=0&scheduled=0&option=0&confirmed=no"
        ))
        .is_err()
    );
    let receipt = d.request(&post("/api/event-project", selected)).unwrap();
    assert!(receipt.contains(r#""applied":1"#));
    assert!(d.request(&post("/api/event-project", selected)).is_err());
    assert!(
        d.request(&get("/api/focus?tag=AAA&id=AAA_demo"))
            .unwrap()
            .contains(r#""political_power":55"#)
    );
    let start =
        "tag=AAA&equipment=demo_equipment_1&start=0&stock=0&budget_milli=1250&confirmed=yes";
    assert_eq!(
        d.request(&get("/api/production")).unwrap(),
        r#"{"scenario":null}"#
    );
    let status = d.request(&post("/api/production-start", start)).unwrap();
    assert!(status.contains(r#""unit_cost_milli":500"#));
    assert!(d.request(&post("/api/production-start", start)).is_err());
    let first = d
        .request(&post(
            "/api/production-advance",
            "end=1&credit_milli=750&confirmed=yes",
        ))
        .unwrap();
    assert!(first.contains(r#""stock_after":1"#));
    let before = d.request(&get("/api/production")).unwrap();
    assert!(
        d.request(&post(
            "/api/production-advance",
            "end=2&credit_milli=501&confirmed=yes"
        ))
        .is_err()
    );
    assert_eq!(d.request(&get("/api/production")).unwrap(), before);
    let last = d
        .request(&post(
            "/api/production-advance",
            "end=2&credit_milli=500&confirmed=yes",
        ))
        .unwrap();
    assert!(last.contains(r#""stock_after":2"#));
    assert!(last.contains(r#""remaining_budget_milli":0"#));
    assert!(last.contains(r#""residual_milli":250"#));
    assert!(
        d.request(&get("/api/status"))
            .unwrap()
            .contains(r#""clock":2,"#)
    );
    assert!(
        d.request(&post("/api/production-reset", "confirmed=no"))
            .is_err()
    );
    assert_eq!(
        d.request(&post("/api/production-reset", "confirmed=yes"))
            .unwrap(),
        r#"{"scenario":null}"#
    );
}
