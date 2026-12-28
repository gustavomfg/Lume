//! The output of a process the project controls, made safe to keep and to draw as text.
//!
//! The output is untrusted. Each line loses its terminal sequences and invisible characters, and then goes through
//! the log redaction. The control characters leave first, so they cannot split a secret in two. What is held is bounded
//! while the process runs: the first lines and the last ones, with the number of lines left out between. The redaction runs
//! over those lines only, when the text is taken, so nothing leaves this module without it.
//!
//! The redaction knows shapes of secrets, not secrets: a password printed alone in a line is kept.

use std::collections::VecDeque;
use std::sync::LazyLock;

use regex::Regex;

use crate::limits::validation_run::{MAXIMUM_HEAD_BYTES, MAXIMUM_LINE_BYTES, MAXIMUM_TAIL_BYTES};
use crate::log_redaction::redact_credentials;

const CUT_LINE: &str = "[linha cortada]";
const REDACTED_KEY: &str = "[REDACTED-TOKEN]";
/// A private key that never ends stops hiding the output after this many lines.
const MAXIMUM_KEY_LINES: usize = 200;

/// `NAME_TOKEN=value`, which the log redaction leaves when the value has no quotes.
static ASSIGNMENT: LazyLock<Regex> = LazyLock::new(|| {
    compile(
        r#"(?i)([a-z0-9_]*(?:token|secret|password|passwd|api_?key|private_?key|credential)[a-z0-9_]*=)[^\s"']+"#,
    )
});

/// The user and the password of an address.
static ADDRESS_USER: LazyLock<Regex> = LazyLock::new(|| compile(r"://[^\s/@]+@"));

fn compile(pattern: &str) -> Regex {
    Regex::new(pattern).expect("the output redaction pattern is valid")
}

/// A line without terminal sequences, control characters and invisible or direction characters. A tab is kept.
pub fn plain_line(line: &str) -> String {
    let mut plain = String::with_capacity(line.len());
    let mut characters = line.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '\u{1b}' => match characters.next() {
                Some('[') => skip_control_sequence(&mut characters),
                Some(']' | 'P' | 'X' | '^' | '_') => skip_string(&mut characters),
                // `ESC ( B` and the like: intermediate characters, then a final one.
                Some(' '..='/') => {
                    while characters
                        .next()
                        .is_some_and(|next| (' '..='/').contains(&next))
                    {}
                }
                _ => {}
            },
            '\u{9b}' => skip_control_sequence(&mut characters),
            '\u{90}' | '\u{98}' | '\u{9d}'..='\u{9f}' => skip_string(&mut characters),
            '\t' => plain.push('\t'),
            _ if character.is_control() || is_invisible(character) => {}
            _ => plain.push(character),
        }
    }
    plain
}

/// The parameters of a control sequence, up to its final character.
fn skip_control_sequence(characters: &mut impl Iterator<Item = char>) {
    for character in characters {
        if ('@'..='~').contains(&character) {
            return;
        }
    }
}

/// A string sequence, such as a title or a link, up to BEL or ST.
fn skip_string(characters: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    while let Some(character) = characters.next() {
        match character {
            '\u{7}' | '\u{9c}' => return,
            '\u{1b}' => {
                characters.next_if_eq(&'\\');
                return;
            }
            _ => {}
        }
    }
}

/// Characters that draw nothing, or change the direction of what follows.
fn is_invisible(character: char) -> bool {
    matches!(
        character,
        '\u{ad}'
            | '\u{61c}'
            | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{feff}'
            | '\u{e0000}'..='\u{e007f}'
    )
}

/// One stream of a process (its output or its errors), cut into lines.
#[derive(Default)]
pub struct OutputStream {
    line: Vec<u8>,
    /// Whether the line passed the limit, so the rest of it is dropped.
    cut: bool,
    /// Whether the last byte was a carriage return, whose line feed ends no other line.
    returned: bool,
    /// How many lines of a private key were hidden, while inside one.
    key_lines: Option<usize>,
}

impl OutputStream {
    /// Takes what was read. Whole lines go to `log`; the last one waits for its end.
    pub fn feed(&mut self, bytes: &[u8], log: &mut OutputLog) {
        for &byte in bytes {
            let after_return = std::mem::replace(&mut self.returned, byte == b'\r');
            match byte {
                b'\n' if after_return => {}
                // A progress line is drawn over itself; here each version is a line.
                b'\n' | b'\r' => self.end_line(log),
                _ if self.line.len() < MAXIMUM_LINE_BYTES => self.line.push(byte),
                _ => self.cut = true,
            }
        }
    }

    /// The end of the stream: the last line may have no end.
    pub fn finish(&mut self, log: &mut OutputLog) {
        if !self.line.is_empty() {
            self.end_line(log);
        }
    }

    fn end_line(&mut self, log: &mut OutputLog) {
        let mut line = plain_line(&String::from_utf8_lossy(&self.line));
        self.line.clear();
        if std::mem::take(&mut self.cut) {
            // The last word may be the start of a secret, too short to be known as one.
            line.truncate(line.rfind(char::is_whitespace).unwrap_or(0));
            line.push_str(CUT_LINE);
        }
        if let Some(line) = self.without_key(line) {
            log.push(line);
        }
    }

    /// Hides a private key: its first line becomes a mark, and the others up to its end are dropped.
    fn without_key(&mut self, mut line: String) -> Option<String> {
        if let Some(hidden) = self.key_lines {
            let ended = line.contains("-----END") || hidden >= MAXIMUM_KEY_LINES;
            self.key_lines = (!ended).then_some(hidden + 1);
            return None;
        }
        if let Some(start) = line.find("-----BEGIN")
            && line[start..].contains("KEY")
        {
            let ended = line[start..].contains("-----END");
            self.key_lines = (!ended).then_some(0);
            line.truncate(start);
            line.push_str(REDACTED_KEY);
        }
        Some(line)
    }
}

fn redact(line: &str) -> String {
    let known = redact_credentials(line);
    let assigned = ASSIGNMENT.replace_all(&known, "${1}[REDACTED]");
    ADDRESS_USER
        .replace_all(&assigned, "://[REDACTED]@")
        .into_owned()
}

/// The lines held of a run: the first and the last ones, still without the redaction.
#[derive(Default)]
pub struct OutputLog {
    head: Vec<String>,
    head_bytes: usize,
    head_full: bool,
    tail: VecDeque<String>,
    tail_bytes: usize,
    omitted: usize,
}

impl OutputLog {
    fn push(&mut self, line: String) {
        if !self.head_full && self.head_bytes + line.len() < MAXIMUM_HEAD_BYTES {
            self.head_bytes += line.len() + 1;
            self.head.push(line);
            return;
        }
        self.head_full = true;
        self.tail_bytes += line.len() + 1;
        self.tail.push_back(line);
        while self.tail_bytes > MAXIMUM_TAIL_BYTES
            && let Some(dropped) = self.tail.pop_front()
        {
            self.tail_bytes -= dropped.len() + 1;
            self.omitted += 1;
        }
    }

    /// The text to store and to show, redacted.
    pub fn into_text(self) -> String {
        let mut text = String::new();
        let mut add = |line: &str| {
            text.push_str(line);
            text.push('\n');
        };
        self.head.iter().for_each(|line| add(&redact(line)));
        if self.omitted > 0 {
            add(&format!("[… {} linhas omitidas …]", self.omitted));
        }
        self.tail.iter().for_each(|line| add(&redact(line)));
        text.truncate(text.trim_end().len());
        text
    }
}
