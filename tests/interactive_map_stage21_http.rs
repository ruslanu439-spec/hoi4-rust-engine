#[path = "../examples/interactive_map.rs"]
mod app;

#[test]
fn selected_oob_and_focus_routes_are_exact() {
    let host = "127.0.0.1:8765";
    let request = |path: &str| format!("GET {path} HTTP/1.1\r\nHost: {host}\r\n\r\n");
    for path in [
        "/api/oob?tag=FIN&command=set_oob&key=FIN_1936&offset=0&limit=128",
        "/api/focus-list?tag=FIN&query=FIN&limit=32",
        "/api/focus?tag=FIN&id=FIN_example",
    ] {
        assert!(
            app::parse_request(request(path).as_bytes(), host).is_ok(),
            "{path}"
        );
    }
    for path in [
        "/api/focus-complete?tag=FIN&id=FIN_example&confirmed=yes",
        "/api/focus-observe?tag=FIN",
        "/api/focus-source?file=README.md",
        "/api/oob/../../../README.md",
    ] {
        assert!(
            app::parse_request(request(path).as_bytes(), host).is_err(),
            "{path}"
        );
    }
}

#[test]
fn focus_mutations_require_same_origin_form_post() {
    let host = "127.0.0.1:8765";
    let request = |path: &str, origin: &str| {
        let body = "tag=FIN&id=FIN_example&confirmed=yes";
        format!(
            "POST {path} HTTP/1.1\r\nHost: {host}\r\nOrigin: {origin}\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
    };
    for path in ["/api/focus-complete", "/api/focus-observe"] {
        assert!(
            app::parse_request(request(path, "http://127.0.0.1:8765").as_bytes(), host).is_ok()
        );
        assert!(
            app::parse_request(request(path, "https://foreign.invalid").as_bytes(), host).is_err()
        );
    }
}

#[test]
fn identifiers_are_bounded_literal_not_paths() {
    for good in ["FIN_1936", "FIN_example", "A-B.1"] {
        assert!(app::literal_id(good).is_ok());
    }
    for bad in ["", "../README.md", "A/B", "A%2FB", "a b", "_", "..", "A\\B"] {
        assert!(app::literal_id(bad).is_err(), "{bad}");
    }
    assert!(app::literal_id(&"A".repeat(129)).is_err());
}

#[test]
fn signed_power_is_exact_and_bounded() {
    assert_eq!(app::exact_power("-500").unwrap(), -500.0);
    assert_eq!(app::exact_power("12.345").unwrap(), 12.345);
    for s in [
        "1e2", "+1", "1.0001", "1.", "-500.001", "2000.001", "NaN", "",
    ] {
        assert!(app::exact_power(s).is_err(), "{s}");
    }
}
