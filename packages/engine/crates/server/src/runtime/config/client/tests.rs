use super::*;

#[test]
fn endpoint_rules_follow_go_url_parse() {
    for ok in [
        "http://127.0.0.1:8765",
        "HTTP://[::1]:08765/agent?",
        "http://[::ffff:127.0.0.2]/#",
        "http://127.0.0.1:/",
        "http://127.9.9.9",
    ] {
        assert!(valid_agent_endpoint(ok), "{ok}");
    }
    for bad in [
        "",
        "https://127.0.0.1",
        "http://localhost:1",
        "http://192.168.0.1:1",
        "http://user@127.0.0.1",
        "http://127.0.0.1/?a",
        "http://127.0.0.1/#a",
        "http://127.0.0.1:0",
        "http://127.0.0.1:65536",
        "http://127.0.0.1/%zz",
        "http://::1:80",
        "http://[127.0.0.1]:80",
        "http://[::1%25lo]:80",
        "http://127.0.0.01",
        "http:127.0.0.1",
        "http:/127.0.0.1",
        "http://x[::1]:80",
        "http://abc[::1]:80/agent",
        "http://[[::1]:80",
        "http://127.0.0.1\u{7f}",
    ] {
        assert!(!valid_agent_endpoint(bad), "{bad}");
    }
}

#[test]
fn uuid_and_name_rules_follow_go() {
    assert!(parse_uuid_v4("3f2b8c1e-4a5d-4e6f-8a7b-9c0d1e2f3a4b").is_some());
    assert!(parse_uuid_v4("3F2B8C1E-4A5D-4E6F-8A7B-9C0D1E2F3A4B").is_none());
    assert!(parse_uuid_v4("3f2b8c1e-4a5d-1e6f-8a7b-9c0d1e2f3a4b").is_none());
    assert!(parse_uuid_v4("3f2b8c1e-4a5d-4e6f-0a7b-9c0d1e2f3a4b").is_none());
    assert!(valid_companion_name("Mira"));
    assert!(valid_companion_name(&"界".repeat(32)));
    assert!(!valid_companion_name(&"界".repeat(43)));
    assert!(!valid_companion_name("Mira Lee"));
    assert!(!valid_companion_name("Mira\u{a0}"));
    assert!(!valid_companion_name(""));
}

#[test]
fn log_levels_parse_like_go() {
    assert_eq!(LogLevel::parse_go(" WARNING "), Some(LogLevel::Warn));
    assert_eq!(LogLevel::parse_go("\u{130}nfo"), Some(LogLevel::Info));
    assert_eq!(LogLevel::parse_go("trace"), None);
}
