//! A line scanner that finds the declarations of a Rust, TypeScript, JavaScript or Python file.
//!
//! It is a heuristic, not a parser. It reads one line at a time and knows the usual shape of a declaration, the indentation
//! and whole-line comments. It misses a declaration that is split in an unusual way or produced by a macro, and it may
//! take a line inside a multi-line string for a declaration. It does no I/O.

use crate::code_intelligence::ProjectSymbolKind as Kind;
use crate::limits::project_index::{
    MAXIMUM_NAME_CHARACTERS, MAXIMUM_SCANNED_LINE_BYTES, MAXIMUM_SIGNATURE_CHARACTERS,
    MAXIMUM_SYMBOLS_PER_FILE,
};

/// The name and the version of the scanner, stored with each file. A change to what the scanner or the text units produce
/// must change the version, so that unchanged files are analysed again.
pub const SCANNER_ID: &str = "line-scan";
pub const SCANNER_VERSION: &str = "1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanLanguage {
    Rust,
    /// TypeScript or JavaScript. `markup` is a `.tsx` or `.jsx` file, where a function with a capital is a component.
    Script {
        markup: bool,
    },
    Python,
}

/// A declaration found in a file. The location is the line that declares it; the end of its body is not known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScannedSymbol {
    pub kind: Kind,
    pub name: String,
    /// The type, class or trait the declaration is a member of.
    pub scope: Option<String>,
    pub signature: String,
    /// One-based.
    pub line: i64,
    pub start_column: i64,
    pub end_column: i64,
    /// `pub`, `export`, or a Python name without a leading `_`.
    pub exported: bool,
}

/// What a line declares, before its place is known.
struct Declared<'a> {
    kind: Kind,
    name: &'a str,
    exported: bool,
}

/// An open type whose members are the lines indented below it.
struct Scope {
    indent: usize,
    name: String,
    /// The indentation of its first line, which is the one of its members.
    members: Option<usize>,
}

/// The declarations of a file, in source order, at most `MAXIMUM_SYMBOLS_PER_FILE`.
pub fn scan(language: ScanLanguage, text: &str) -> Vec<ScannedSymbol> {
    let mut symbols = Vec::new();
    let mut scopes: Vec<Scope> = Vec::new();
    let mut comments = Comments::default();
    for (index, line) in text.lines().enumerate() {
        if symbols.len() >= MAXIMUM_SYMBOLS_PER_FILE {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty()
            || line.len() > MAXIMUM_SCANNED_LINE_BYTES
            || comments.covers(language, trimmed)
        {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        // A line that continues a header, such as `where` or `):`, does not close the type it belongs to.
        if !trimmed.starts_with(['{', ')']) && !trimmed.starts_with("where") {
            while scopes.last().is_some_and(|scope| scope.indent >= indent) {
                scopes.pop();
            }
        }
        let open = scopes.last_mut().filter(|scope| scope.indent < indent);
        let member_of = open.and_then(|scope| {
            let members = *scope.members.get_or_insert(indent);
            (members == indent).then(|| scope.name.clone())
        });
        let found = match language {
            ScanLanguage::Rust => rust(trimmed),
            ScanLanguage::Python => python(trimmed, indent),
            ScanLanguage::Script { .. } => script(trimmed, indent, member_of.is_some()),
        };
        if let Some(name) = opened_scope(language, trimmed, found.as_ref()) {
            scopes.push(Scope {
                indent,
                name,
                members: None,
            });
        }
        let Some(found) = found else {
            continue;
        };
        let kind = match found.kind {
            Kind::Function if member_of.is_some() => Kind::Method,
            Kind::Function if is_component(language, found.name) => Kind::Component,
            kind => kind,
        };
        symbols.push(ScannedSymbol {
            kind,
            name: cut(found.name, MAXIMUM_NAME_CHARACTERS),
            scope: member_of.map(|name| cut(&name, MAXIMUM_NAME_CHARACTERS)),
            signature: cut(
                trimmed.trim_end_matches('{').trim_end(),
                MAXIMUM_SIGNATURE_CHARACTERS,
            ),
            line: index as i64 + 1,
            start_column: line[..indent].chars().count() as i64 + 1,
            end_column: line.trim_end().chars().count() as i64 + 1,
            exported: found.exported,
        });
    }
    symbols
}

fn is_component(language: ScanLanguage, name: &str) -> bool {
    language == ScanLanguage::Script { markup: true }
        && name.starts_with(|first: char| first.is_uppercase())
}

fn cut(text: &str, characters: usize) -> String {
    text.chars().take(characters).collect()
}

/// The comment or docstring the scan is inside of. Only a comment that starts its line is known.
#[derive(Default)]
struct Comments {
    /// The text that ends the open comment.
    until: Option<&'static str>,
}

impl Comments {
    fn covers(&mut self, language: ScanLanguage, trimmed: &str) -> bool {
        if let Some(end) = self.until {
            if trimmed.contains(end) {
                self.until = None;
            }
            return true;
        }
        if language == ScanLanguage::Python {
            return self.covers_python(trimmed);
        }
        if trimmed.starts_with("/*") {
            if !trimmed.contains("*/") {
                self.until = Some("*/");
            }
            return true;
        }
        trimmed.starts_with("//")
    }

    fn covers_python(&mut self, trimmed: &str) -> bool {
        if trimmed.starts_with('#') {
            return true;
        }
        for quote in ["\"\"\"", "'''"] {
            let count = trimmed.matches(quote).count();
            if count > 0 {
                if count % 2 == 1 {
                    self.until = Some(quote);
                }
                return trimmed.starts_with(quote);
            }
        }
        false
    }
}

/// The name of the type a line opens, whose indented lines are its members.
fn opened_scope(
    language: ScanLanguage,
    trimmed: &str,
    found: Option<&Declared<'_>>,
) -> Option<String> {
    if language == ScanLanguage::Rust {
        let rest = trimmed.strip_prefix("unsafe ").unwrap_or(trimmed);
        if let Some(rest) = rest.strip_prefix("impl")
            && rest.starts_with([' ', '<'])
        {
            return implemented_type(rest);
        }
    }
    let found = found?;
    let opens = match language {
        ScanLanguage::Rust => found.kind == Kind::Interface,
        _ => found.kind == Kind::Class,
    };
    // A body that closes on its own line has no members below it.
    (opens && !trimmed.ends_with('}')).then(|| found.name.to_string())
}

/// The type of `impl<T> Trait for path::Type<T> {`: `Type`.
fn implemented_type(rest: &str) -> Option<String> {
    let mut depth = 0_i32;
    let mut after_generics = rest;
    if rest.starts_with('<') {
        for (index, character) in rest.char_indices() {
            match character {
                '<' => depth += 1,
                '>' => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                after_generics = &rest[index + 1..];
                break;
            }
        }
    }
    let target = after_generics
        .split_once(" for ")
        .map_or(after_generics, |(_, target)| target)
        .trim_start_matches(['&', ' ']);
    let target = target.strip_prefix("dyn ").unwrap_or(target);
    let path = target.split(['<', ' ', '{']).next()?;
    identifier(path.rsplit("::").next()?).map(str::to_string)
}

/// The identifier at the start of a text.
fn identifier(text: &str) -> Option<&str> {
    let text = text.strip_prefix("r#").unwrap_or(text);
    let end = text
        .find(|character: char| !(character.is_alphanumeric() || matches!(character, '_' | '$')))
        .unwrap_or(text.len());
    let name = &text[..end];
    (!name.is_empty() && !name.starts_with(|first: char| first.is_ascii_digit())).then_some(name)
}

/// The text after a word and the space that follows it.
fn after<'a>(text: &'a str, word: &str) -> Option<&'a str> {
    text.strip_prefix(word)
        .filter(|rest| rest.starts_with(' '))
        .map(str::trim_start)
}

/// Removes the modifiers at the start of a line, in any order.
fn without_modifiers<'a>(mut text: &'a str, modifiers: &[&str]) -> &'a str {
    while let Some(rest) = modifiers.iter().find_map(|word| after(text, word)) {
        text = rest;
    }
    text
}

fn rust(trimmed: &str) -> Option<Declared<'_>> {
    let (exported, text) = match trimmed.strip_prefix("pub") {
        Some(rest) if rest.starts_with(' ') => (true, rest.trim_start()),
        Some(rest) if rest.starts_with('(') => (false, rest.split_once(')')?.1.trim_start()),
        _ => (false, trimmed),
    };
    let (kind, rest) = rust_item(text)?;
    let name = identifier(rest)?;
    (name != "_").then_some(Declared {
        kind,
        name,
        exported,
    })
}

/// The kind of a Rust item, and the text that starts with its name.
fn rust_item(text: &str) -> Option<(Kind, &str)> {
    if let Some(rest) = after(text, "macro_rules!") {
        return Some((Kind::Function, rest));
    }
    if let Some(rest) = rust_function(text) {
        return Some((Kind::Function, rest));
    }
    if let Some(rest) = after(text, "const") {
        return Some((Kind::Variable, rest));
    }
    if let Some(rest) = after(text, "static") {
        return Some((Kind::Variable, after(rest, "mut").unwrap_or(rest)));
    }
    if let Some(rest) = after(text, "mod") {
        // `mod name;` only names another file.
        return (!text.ends_with(';')).then_some((Kind::Namespace, rest));
    }
    let text = without_modifiers(text, &["unsafe", "auto"]);
    [
        ("struct", Kind::Type),
        ("union", Kind::Type),
        ("type", Kind::Type),
        ("enum", Kind::Enum),
        ("trait", Kind::Interface),
    ]
    .into_iter()
    .find_map(|(word, kind)| after(text, word).map(|rest| (kind, rest)))
}

fn rust_function(text: &str) -> Option<&str> {
    let mut text = without_modifiers(text, &["default", "const", "async", "unsafe", "safe"]);
    if let Some(rest) = after(text, "extern") {
        // The ABI, such as `"C"`, is optional.
        text = match rest.strip_prefix('"') {
            Some(abi) => abi.split_once('"')?.1.trim_start(),
            None => rest,
        };
    }
    after(text, "fn")
}

fn python(trimmed: &str, indent: usize) -> Option<Declared<'_>> {
    let text = after(trimmed, "async").unwrap_or(trimmed);
    let (kind, rest) = if let Some(rest) = after(text, "def") {
        (Kind::Function, rest)
    } else if let Some(rest) = after(text, "class") {
        (Kind::Class, rest)
    } else {
        // A constant of the module, by the usual convention: `NAME = value`.
        let name = identifier(trimmed)?;
        let rest = trimmed[name.len()..].trim_start();
        let constant = indent == 0
            && name.chars().any(|character| character.is_ascii_uppercase())
            && !name.chars().any(char::is_lowercase)
            && (rest.starts_with(':') || (rest.starts_with('=') && !rest.starts_with("==")));
        if !constant {
            return None;
        }
        (Kind::Variable, trimmed)
    };
    let name = identifier(rest)?;
    Some(Declared {
        kind,
        name,
        exported: !name.starts_with('_'),
    })
}

fn script(trimmed: &str, indent: usize, member: bool) -> Option<Declared<'_>> {
    let exported = after(trimmed, "export").is_some();
    let text = without_modifiers(
        trimmed,
        &["export", "default", "declare", "abstract", "async"],
    );
    let declared = |kind, name| Declared {
        kind,
        name,
        exported,
    };
    if let Some(rest) = text.strip_prefix("function")
        && rest.starts_with([' ', '*'])
    {
        let name = identifier(rest.trim_start_matches(['*', ' ']))?;
        return Some(declared(Kind::Function, name));
    }
    if let Some(rest) = after(text, "class") {
        let name = identifier(rest).filter(|name| *name != "extends")?;
        return Some(declared(Kind::Class, name));
    }
    let enumerated = after(text, "const").unwrap_or(text);
    if let Some(rest) = after(enumerated, "enum") {
        return Some(declared(Kind::Enum, identifier(rest)?));
    }
    if let Some(rest) = after(text, "interface") {
        return Some(declared(Kind::Interface, identifier(rest)?));
    }
    if let Some(rest) = after(text, "type") {
        let name = identifier(rest)?;
        return rest[name.len()..]
            .trim_start()
            .starts_with(['=', '<'])
            .then(|| declared(Kind::Type, name));
    }
    if let Some(rest) = after(text, "namespace").or_else(|| after(text, "module")) {
        let name = identifier(rest)?;
        return text.ends_with('{').then(|| declared(Kind::Namespace, name));
    }
    if let Some(rest) = ["const", "let", "var"]
        .iter()
        .find_map(|word| after(text, word))
    {
        return script_binding(rest, indent, trimmed, exported);
    }
    member.then(|| script_method(text)).flatten()
}

/// A binding of the module. A binding inside a function is not a declaration worth listing, and neither is a `require`.
fn script_binding<'a>(
    rest: &'a str,
    indent: usize,
    line: &str,
    exported: bool,
) -> Option<Declared<'a>> {
    if indent > 0 && !exported || line.contains("require(") {
        return None;
    }
    let name = identifier(rest)?;
    let kind = if line.contains("=>") || line.contains("function") {
        Kind::Function
    } else {
        Kind::Variable
    };
    Some(Declared {
        kind,
        name,
        exported,
    })
}

/// Words that open a block and look like a call, so they are never methods.
const CONTROL_WORDS: [&str; 8] = [
    "if", "for", "while", "switch", "catch", "return", "with", "function",
];

fn script_method(text: &str) -> Option<Declared<'_>> {
    let text = without_modifiers(
        text,
        &[
            "public",
            "private",
            "protected",
            "static",
            "readonly",
            "override",
            "accessor",
            "async",
            "get",
            "set",
        ],
    );
    let private = text.starts_with('#');
    let text = text.trim_start_matches(['*', '#']);
    let name = identifier(text)?;
    let rest = &text[name.len()..];
    let method = rest.starts_with(['(', '<']) && text.ends_with(['{', '}', '(', ',']);
    let arrow = rest.trim_start().starts_with(['=', ':']) && rest.contains("=>");
    let is_method = (method || arrow) && !CONTROL_WORDS.contains(&name);
    is_method.then_some(Declared {
        kind: Kind::Function,
        name,
        exported: !private,
    })
}
