#[path = "../examples/interactive_map.rs"]
mod app;

#[test]
fn exact_http_host_origin_and_routes_are_enforced() {
    let host = "127.0.0.1:8765";
    let request = |verb: &str, path: &str, extra: &str, body: &str| {
        format!("{verb} {path} HTTP/1.1\r\nHost: {host}\r\n{extra}\r\n{body}")
    };
    assert!(app::parse_request(request("GET", "/", "", "").as_bytes(), host).is_ok());
    assert!(
        app::parse_request(request("GET", "/../../README.md", "", "").as_bytes(), host).is_err()
    );
    assert!(app::parse_request(request("GET", "/api/advance", "", "").as_bytes(), host).is_err());
    let body = "hours=1";
    let valid = format!(
        "Origin: http://{host}\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n",
        body.len()
    );
    let valid_request = request("POST", "/api/advance", &valid, body);
    let parsed = app::parse_request(valid_request.as_bytes(), host).unwrap();
    assert_eq!(parsed.path, "/api/advance");
    assert_eq!(parsed.body, body);
    assert!(
        app::parse_request(
            request(
                "POST",
                "/api/advance",
                &valid.replace("http://127.0.0.1:8765", "https://foreign.invalid"),
                body
            )
            .as_bytes(),
            host
        )
        .is_err()
    );
    assert!(
        app::parse_request(
            request(
                "POST",
                "/api/advance",
                &valid.replace("Origin:", "X-Origin:"),
                body
            )
            .as_bytes(),
            host
        )
        .is_err()
    );
    assert!(
        app::parse_request(
            request("POST", "/api/advance", &valid, "hours=24").as_bytes(),
            host
        )
        .is_err()
    );
    assert!(
        app::parse_request(
            request("GET", "/", "Host: evil.invalid\r\n", "").as_bytes(),
            host
        )
        .is_err()
    );
    assert!(
        app::parse_request(
            request("GET", "/", "Transfer-Encoding: chunked\r\n", "").as_bytes(),
            host
        )
        .is_err()
    );
}

#[test]
fn form_fields_reject_duplicates_and_unexpected_encoding() {
    let good = app::parse_fields(
        "tag=GER&from=1&to=2&hours=3",
        &["tag", "from", "to", "hours"],
    )
    .unwrap();
    assert_eq!(good["from"], "1");
    for bad in [
        "tag=GER&from=1&to=2&hours=3&tag=ENG",
        "tag=GER&from=1&to=2&hours=%33",
        "tag=GER&from=1&to=2&x=3",
        "tag=GER&from=1&to=2",
    ] {
        assert!(
            app::parse_fields(bad, &["tag", "from", "to", "hours"]).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn oversized_requests_and_cross_site_reads_fail_closed() {
    let host = "127.0.0.1:8765";
    let get = |extra: &str| format!("GET /map.bmp HTTP/1.1\r\nHost: {host}\r\n{extra}\r\n");
    assert!(app::parse_request(get("Sec-Fetch-Site: cross-site\r\n").as_bytes(), host).is_err());
    assert!(
        app::parse_request(get("Origin: https://foreign.invalid\r\n").as_bytes(), host).is_err()
    );
    let oversized = format!("X-Test: {}\r\n", "x".repeat(9000));
    assert!(app::parse_request(get(&oversized).as_bytes(), host).is_err());
    let body = "x".repeat(1025);
    let post = format!(
        "POST /api/clear HTTP/1.1\r\nHost: {host}\r\nOrigin: http://{host}\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    assert!(app::parse_request(post.as_bytes(), host).is_err());
}
