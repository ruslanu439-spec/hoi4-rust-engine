#[path = "../examples/interactive_map.rs"]
mod app;

#[test]
fn marker_actions_are_explicit_post_and_strict_path() {
    let host = "127.0.0.1:8766";
    let get = |p: &str| format!("GET {p} HTTP/1.1\r\nHost: {host}\r\n\r\n");
    let post = |p: &str, origin: &str| {
        format!(
            "POST {p} HTTP/1.1\r\nHost: {host}\r\nOrigin: {origin}\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: 0\r\n\r\n"
        )
    };
    assert!(app::parse_request(get("/api/marker").as_bytes(), host).is_ok());
    for p in [
        "/api/marker-bind",
        "/api/marker-route",
        "/api/marker-cancel",
        "/api/marker-clear",
    ] {
        assert!(app::parse_request(get(p).as_bytes(), host).is_err());
        assert!(app::parse_request(post(p, "http://127.0.0.1:8766").as_bytes(), host).is_ok());
        assert!(app::parse_request(post(p, "https://other.invalid").as_bytes(), host).is_err());
    }
    assert_eq!(app::entry_path("3.0.12").unwrap(), vec![3, 0, 12]);
    for bad in [
        "",
        "3..0",
        "3.00",
        "3.-1",
        "../foo",
        "3/0",
        "1e2",
        "3.",
        "1000000001",
    ] {
        assert!(app::entry_path(bad).is_err(), "{bad}")
    }
}

#[test]
fn pinned_marker_moves_only_at_arrivals_with_verified_source() {
    let mut d = app::DemoHttpHarness::new().unwrap();
    let get = |p: &str| format!("GET {p} HTTP/1.1\r\nHost: 127.0.0.1:8766\r\n\r\n");
    let post = |p: &str, b: &str| {
        format!(
            "POST {p} HTTP/1.1\r\nHost: 127.0.0.1:8766\r\nOrigin: http://127.0.0.1:8766\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{b}",
            b.len()
        )
    };
    d.request(&post("/api/country", "tag=AAA")).unwrap();
    assert_eq!(
        d.request(&get("/api/marker")).unwrap(),
        r#"{"marker":null}"#
    );
    let bind = "tag=AAA&command=oob&key=demo_aaa&entry=1.0&confirmed=yes";
    assert!(
        d.request(&post(
            "/api/marker-bind",
            "tag=AAA&command=oob&key=demo_aaa&entry=1.99&confirmed=yes"
        ))
        .is_err()
    );
    let bound = d.request(&post("/api/marker-bind", bind)).unwrap();
    assert!(bound.contains(r#""original_province":1,"current_province":1"#));
    assert!(bound.contains(r#""country":"AAA""#));
    assert!(bound.contains(r#""entry":[1, 0]"#));
    assert!(d.request(&post("/api/marker-bind", bind)).is_err());
    assert!(
        d.request(&post("/api/route", "from=2&to=3&hours=1"))
            .is_err()
    );
    assert!(d.request(&post("/api/clear", "")).is_err());
    assert!(
        d.request(&post("/api/marker-route", "to=3&hours=2&confirmed=no"))
            .is_err()
    );
    d.request(&post("/api/country", "tag=BBB")).unwrap();
    assert!(
        d.request(&post("/api/marker-route", "to=3&hours=2&confirmed=yes"))
            .is_err()
    );
    d.request(&post("/api/country", "tag=AAA")).unwrap();
    let route = d
        .request(&post("/api/marker-route", "to=3&hours=2&confirmed=yes"))
        .unwrap();
    assert!(route.contains(r#""provinces":[1, 2, 3]"#));
    for (hour, arrived) in [(1, 1), (2, 2), (3, 2), (4, 3)] {
        let status = d.request(&post("/api/advance", "hours=1")).unwrap();
        assert!(status.contains(&format!(r#""clock":{hour},"#)));
        assert!(status.contains(&format!(
            r#""original_province":1,"current_province":{arrived},"#
        )));
    }
    let source = d.request(&get("/api/inspect?x=800&y=240")).unwrap();
    assert!(source.contains(r#""owner":"BBB""#));
    d.request(&post("/api/marker-cancel", "confirmed=yes"))
        .unwrap();
    assert!(
        d.request(&get("/api/marker"))
            .unwrap()
            .contains(r#""current_province":3"#)
    );
    assert!(
        d.request(&post("/api/marker-clear", "confirmed=no"))
            .is_err()
    );
    d.request(&post("/api/marker-clear", "confirmed=yes"))
        .unwrap();
    assert_eq!(
        d.request(&get("/api/marker")).unwrap(),
        r#"{"marker":null}"#
    );
}
