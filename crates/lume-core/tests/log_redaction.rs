//! The log redaction. `fixtures/log-redaction.json` holds fixed inputs with the output each one must give.

use lume_core::log_redaction::{MAX_TEXT_UNITS, redact_text, redact_value};
use serde_json::{Value, json};

const FIXTURE: &str = include_str!("fixtures/log-redaction.json");

fn fixture() -> Value {
    serde_json::from_str(FIXTURE).expect("the fixture is JSON")
}

#[test]
fn the_text_redaction_gives_the_recorded_outputs() {
    let fixture = fixture();
    let cases = fixture["text"].as_array().expect("text cases");
    assert!(!cases.is_empty());
    for case in cases {
        let input = case["input"].as_str().expect("input");
        let expected = case["output"].as_str().expect("output");
        assert_eq!(redact_text(input), expected, "input {input:?}");
    }
}

#[test]
fn the_value_redaction_gives_the_recorded_outputs() {
    let fixture = fixture();
    let cases = fixture["value"].as_array().expect("value cases");
    assert!(!cases.is_empty());
    for case in cases {
        assert_eq!(
            redact_value(&case["input"]),
            case["output"],
            "input {}",
            case["input"]
        );
    }
}

#[test]
fn the_fixture_keeps_the_vectors_of_the_security_tests() {
    let fixture = fixture();
    let inputs: Vec<&str> = fixture["text"]
        .as_array()
        .expect("text cases")
        .iter()
        .map(|case| case["input"].as_str().expect("input"))
        .collect();
    for vector in [
        "Authorization: Bearer segredo-super-secreto",
        "authorization=Basic YWxhZGRpbjpvcGVuc2VzYW1l",
        "token=\"valor com espaços\"",
        "{\"api_key\":\"chave-json\",\"ok\":true}",
    ] {
        assert!(inputs.contains(&vector), "missing vector {vector:?}");
    }
    let value = json!({
        "authorization": "Bearer segredo",
        "prompt": "pedido privado",
        "content": "arquivo completo",
        "error": "falha com dados privados",
        "nested": { "password": "senha", "safe": "ok" }
    });
    assert_eq!(redact_value(&value), json!({ "nested": { "safe": "ok" } }));
}

#[test]
fn the_text_limit_counts_utf16_units() {
    let emoji = "😀".repeat(4_500);
    let redacted = redact_text(&emoji);
    assert_eq!(redacted.encode_utf16().count(), MAX_TEXT_UNITS);
    assert_eq!(redacted.chars().count(), MAX_TEXT_UNITS / 2);
}

/// A Rust string cannot hold a lone surrogate, so the cut comes before a pair that straddles the limit and keeps 7999
/// units.
#[test]
fn a_pair_straddling_the_limit_is_dropped_whole() {
    let text = format!("a{}", "😀".repeat(5_000));
    let redacted = redact_text(&text);
    assert_eq!(redacted.encode_utf16().count(), MAX_TEXT_UNITS - 1);
    assert!(
        redacted
            .chars()
            .all(|character| character == 'a' || character == '😀')
    );
}

/// The private key header of every algorithm is redacted, with or without `PRIVATE` or `ENCRYPTED`.
#[test]
fn every_private_key_algorithm_header_is_redacted() {
    for header in [
        "-----BEGIN PRIVATE KEY-----",
        "-----BEGIN RSA PRIVATE KEY-----",
        "-----BEGIN DSA PRIVATE KEY-----",
        "-----BEGIN EC PRIVATE KEY-----",
        "-----BEGIN OPENSSH PRIVATE KEY-----",
        "-----BEGIN RSA KEY-----",
        "-----BEGIN ENCRYPTED PRIVATE KEY-----",
    ] {
        assert_eq!(redact_text(header), "[REDACTED-TOKEN]", "{header}");
    }
}

/// The header pattern is not wider than the private key headers.
#[test]
fn the_header_pattern_does_not_match_other_pem_labels() {
    for text in [
        "-----BEGIN KEY-----",
        "-----BEGIN PUBLIC KEY-----",
        "-----BEGIN CERTIFICATE-----",
    ] {
        assert_eq!(redact_text(text), text);
    }
}
