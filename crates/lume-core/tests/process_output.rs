//! The output of a process: terminal sequences, secrets and bounds.

use lume_core::limits::validation_run::{MAXIMUM_HEAD_BYTES, MAXIMUM_TAIL_BYTES};
use lume_core::process_output::{OutputLog, OutputStream, plain_line};

/// The kept text of an output that arrives in pieces of `size` bytes.
fn kept(output: &[u8], size: usize) -> String {
    let (mut stream, mut log) = (OutputStream::default(), OutputLog::default());
    for piece in output.chunks(size) {
        stream.feed(piece, &mut log);
    }
    stream.finish(&mut log);
    log.into_text()
}

#[test]
fn terminal_sequences_and_invisible_characters_leave_the_text() {
    for (line, plain) in [
        ("\u{1b}[1;31merro\u{1b}[0m", "erro"),
        ("\u{1b}]0;título\u{7}ok", "ok"),
        (
            "\u{1b}]8;;https://evil.invalid\u{1b}\\link\u{1b}]8;;\u{1b}\\",
            "link",
        ),
        ("\u{1b}(Ba\u{9b}2Jb\u{8}c", "abc"),
        ("a\tb\u{202e}c\u{200b}d\u{0}", "a\tbcd"),
        ("\u{1b}[", ""),
        ("\u{1b}", ""),
    ] {
        assert_eq!(plain_line(line), plain, "{line:?}");
    }
}

#[test]
fn lines_are_kept_whole_however_they_arrive() {
    let output = "um\r\n\r\ndois\rtrês\nação".as_bytes();
    for size in [1, 3, 100] {
        assert_eq!(kept(output, size), "um\n\ndois\ntrês\nação", "{size}");
    }
}

#[test]
fn secrets_are_hidden_before_the_text_is_kept() {
    let output = concat!(
        "Authorization: Bearer abcdefghijklmnop\n",
        "sk-\u{1b}[0mabcdefghijklmnopqrstuvwx\n",
        "DB_PASSWORD=hunter2 ok\n",
        "clone https://ana:hunter2@example.com/x\n",
        "-----BEGIN RSA PRIVATE KEY-----\nMIIEsegredo\nmais\n-----END RSA PRIVATE KEY-----\n",
        "fim\n",
    );
    let text = kept(output.as_bytes(), 7);
    let secrets = ["abcdefghijklmnop", "hunter2", "MIIEsegredo", "mais"];
    for (index, secret) in secrets.into_iter().enumerate() {
        // The message names the position only: a test does not print what it checks is hidden.
        assert!(!text.contains(secret), "secret {index} was kept");
    }
    assert!(text.contains("DB_PASSWORD=[REDACTED] ok"), "{text}");
    assert!(text.contains("https://[REDACTED]@example.com/x"), "{text}");
    assert!(text.ends_with("[REDACTED-TOKEN]\nfim"), "{text}");
}

#[test]
fn what_a_tool_says_about_an_error_is_kept() {
    let output = concat!(
        "error: 'cargo-clippy' is not installed\n",
        "{\"message\": \"x is not defined\", \"password\": \"hunter2\"}\n",
        "api_key: 'hunter2'\n",
    );
    assert_eq!(
        kept(output.as_bytes(), 7),
        concat!(
            "error: 'cargo-clippy' is not installed\n",
            "{\"message\": \"x is not defined\", \"[REDACTED]\"}\n",
            "api_key: [REDACTED]",
        )
    );
}

#[test]
fn a_long_output_keeps_its_start_and_its_end() {
    let output: String = (0..50_000).map(|line| format!("linha {line}\n")).collect();
    let text = kept(output.as_bytes(), 4_096);
    assert!(text.len() <= MAXIMUM_HEAD_BYTES + MAXIMUM_TAIL_BYTES + 64);
    assert!(text.starts_with("linha 0\n") && text.ends_with("linha 49999"));
    assert!(text.contains(" linhas omitidas …]\n"));
}

#[test]
fn a_line_without_end_is_cut_before_its_last_word() {
    let output = format!("início {}", "x".repeat(1_000_000));
    assert_eq!(kept(output.as_bytes(), 4_096), "início[linha cortada]");
}
