//! The pure rules of the project index: the symbol scanner, the text units, the search excerpt and the stack.

use lume_core::code_intelligence::ProjectSymbolKind as Kind;
use lume_core::limits::project_index::{
    MAXIMUM_EXCERPT_CHARACTERS, MAXIMUM_SYMBOLS_PER_FILE, MAXIMUM_UNIT_CHARACTERS, UNIT_LINES,
};
use lume_core::project_index::IndexSearchRequest;
use lume_core::project_scan::{file_kind, is_manifest, locate, manifest_stack, text_units};
use lume_core::symbol_scan::{ScanLanguage, scan};

/// The kind, the name with its scope, and the line of each symbol.
fn found(language: ScanLanguage, text: &str) -> Vec<(Kind, String, i64)> {
    scan(language, text)
        .into_iter()
        .map(|symbol| {
            let name = match symbol.scope {
                Some(scope) => format!("{scope}.{}", symbol.name),
                None => symbol.name,
            };
            (symbol.kind, name, symbol.line)
        })
        .collect()
}

fn of(list: &[(Kind, &str, i64)]) -> Vec<(Kind, String, i64)> {
    list.iter()
        .map(|(kind, name, line)| (*kind, name.to_string(), *line))
        .collect()
}

#[test]
fn rust_declarations_are_found_with_their_type() {
    let text = "\
// fn commented() {}
/* fn blocked() {}
fn blocked_too() {} */
pub const LIMIT: usize = 3;
mod other;
pub(crate) mod inner {
    pub async unsafe fn deep() {}
}
pub struct Point<T> {
    x: T,
}
impl<T: Into<u8>> std::fmt::Display for shapes::Point<T>
where
    T: Copy,
{
    const NAME: &str = \"p\";
    pub fn draw(&self) {
        fn helper() {}
    }
}
pub trait Shape { }
trait Area {
    fn area(&self) -> f64;
}
enum Color { Red }
macro_rules! shout { () => {} }
extern \"C\" fn callback() {}
let fnord = 1;
const _: () = ();
";
    assert_eq!(
        found(ScanLanguage::Rust, text),
        of(&[
            (Kind::Variable, "LIMIT", 4),
            (Kind::Namespace, "inner", 6),
            (Kind::Function, "deep", 7),
            (Kind::Type, "Point", 9),
            (Kind::Variable, "Point.NAME", 16),
            (Kind::Method, "Point.draw", 17),
            (Kind::Function, "helper", 18),
            (Kind::Interface, "Shape", 21),
            (Kind::Interface, "Area", 22),
            (Kind::Method, "Area.area", 23),
            (Kind::Enum, "Color", 25),
            (Kind::Function, "shout", 26),
            (Kind::Function, "callback", 27),
        ])
    );
    let symbols = scan(ScanLanguage::Rust, text);
    assert!(symbols[0].exported && !symbols[1].exported);
    assert_eq!(symbols[5].signature, "pub fn draw(&self)");
    assert_eq!((symbols[5].start_column, symbols[5].end_column), (5, 25));
}

#[test]
fn script_declarations_are_found_and_calls_are_not() {
    let text = "\
import x from 'y'
export default function* walk(root) {
  const local = 1
  if (root) {
  }
}
export class Store extends Base {
  #cache = new Map()
  constructor(path: string) {
    super()
    run(() => {
    })
  }
  static async open(path) {
    while (path) {
    }
  }
  handle = (event) => {
  }
}
export interface Shape { a: number }
type Id = string
const enum Level { Low }
const add = (a, b) => a + b
const fs = require('fs')
export const LIMIT = 3
function Panel(props) {
}
";
    let common = [
        (Kind::Function, "walk", 2),
        (Kind::Class, "Store", 7),
        (Kind::Method, "Store.constructor", 9),
        (Kind::Method, "Store.open", 14),
        (Kind::Method, "Store.handle", 18),
        (Kind::Interface, "Shape", 21),
        (Kind::Type, "Id", 22),
        (Kind::Enum, "Level", 23),
        (Kind::Function, "add", 24),
        (Kind::Variable, "LIMIT", 26),
        (Kind::Function, "Panel", 27),
    ];
    assert_eq!(
        found(ScanLanguage::Script { markup: false }, text),
        of(&common)
    );
    let markup = found(ScanLanguage::Script { markup: true }, text);
    assert_eq!(markup[10], (Kind::Component, "Panel".to_string(), 27));
}

#[test]
fn python_declarations_are_found_outside_docstrings() {
    let text = "\
\"\"\"def quoted():
def quoted_too():
\"\"\"
LIMIT = 3
name = 'x'
class Store(
    Base,
):
    '''One line.'''
    def open(self):
        def inner(): pass
    async def _close(self):
        pass
def main():
    pass
# def commented():
";
    let symbols = found(ScanLanguage::Python, text);
    assert_eq!(symbols[0], (Kind::Variable, "LIMIT".to_string(), 4));
    assert_eq!(symbols[1], (Kind::Class, "Store".to_string(), 6));
    assert_eq!(
        symbols[2..],
        of(&[
            (Kind::Method, "Store.open", 10),
            (Kind::Function, "inner", 11),
            (Kind::Method, "Store._close", 12),
            (Kind::Function, "main", 14),
        ])
    );
}

#[test]
fn the_scanner_is_bounded_and_takes_any_text() {
    let many = "fn a() {}\n".repeat(MAXIMUM_SYMBOLS_PER_FILE + 5);
    assert_eq!(
        scan(ScanLanguage::Rust, &many).len(),
        MAXIMUM_SYMBOLS_PER_FILE
    );
    for text in [
        "",
        "pub",
        "pub(",
        "impl",
        "impl<",
        "impl <",
        "extern \"C",
        "fn ",
        "ção fn é() {}",
        "\u{3000}fn é() {}",
        "class",
        "*",
        "#",
    ] {
        for language in [
            ScanLanguage::Rust,
            ScanLanguage::Script { markup: true },
            ScanLanguage::Python,
        ] {
            scan(language, text);
        }
    }
}

#[test]
fn units_cover_every_line_and_stay_within_their_size() {
    let text = (1..=100)
        .map(|n| format!("linha {n}\n"))
        .collect::<String>();
    let units = text_units(&text);
    let spans: Vec<(i64, i64)> = units.iter().map(|u| (u.start_line, u.end_line)).collect();
    let size = UNIT_LINES as i64;
    assert_eq!(
        spans,
        [(1, size), (size + 1, 2 * size), (2 * size + 1, 100)]
    );

    let long = format!("a\n{}\nb", "é".repeat(MAXIMUM_UNIT_CHARACTERS + 10));
    let units = text_units(&long);
    assert_eq!(units.len(), 4);
    assert_eq!((units[2].start_line, units[2].end_line), (2, 2));
    assert_eq!(units[3].start_line, 3);
    assert!(
        units
            .iter()
            .all(|u| u.text.chars().count() <= MAXIMUM_UNIT_CHARACTERS)
    );
    assert!(text_units(" \n\n\t\n").is_empty());
}

#[test]
fn a_match_is_located_on_its_line_with_a_bounded_excerpt() {
    let unit = "abrir\n    let função = abrir_arquivo();\nfim";
    assert_eq!(
        locate(unit, "FUNCAO abrir"),
        (1, "let função = abrir_arquivo();".to_string())
    );
    assert_eq!(locate("\n  só isto", "ausente"), (1, "só isto".to_string()));

    let long = format!("{} alvo {}", "x".repeat(900), "y".repeat(900));
    let (_, excerpt) = locate(&long, "alvo");
    assert!(excerpt.contains("alvo"));
    assert!(excerpt.chars().count() <= MAXIMUM_EXCERPT_CHARACTERS);
}

#[test]
fn manifests_name_the_stack() {
    let values = |path: &str, text: &str| -> Vec<(&str, i64)> {
        manifest_stack(path, text)
            .into_iter()
            .map(|item| (item.value, item.line))
            .collect()
    };
    assert_eq!(
        values(
            "web/package.json",
            "{\n\"packageManager\": \"pnpm@9\",\n\"dependencies\": {\n\"react\": \"19\" }}"
        ),
        [("Node.js", 1), ("pnpm", 2), ("React", 4)]
    );
    assert!(values("package.json", "{ not json").is_empty());
    assert_eq!(
        values(
            "Cargo.toml",
            "[package]\nname = \"tokio\"\n[dependencies]\ntauri.workspace = true\n[dev-dependencies.criterion]\nversion = \"1\"\n"
        ),
        [("Cargo", 1), ("Tauri", 4), ("Criterion", 5)]
    );
    assert_eq!(
        values("requirements.txt", "Django>=5\nflask-extra\n"),
        [("Python", 1), ("Django", 1)]
    );
    assert!(is_manifest("a/go.mod") && !is_manifest("a/xgo.mod"));
    assert_eq!(file_kind("src/App.TSX").language, "TypeScript");
    assert_eq!(file_kind(".gitignore").extension, "");
}

#[test]
fn a_search_text_is_checked() {
    let query = |text: &str| IndexSearchRequest {
        workspace: "/w".to_string(),
        query: text.to_string(),
    };
    assert_eq!(query("  abrir ").checked_query(), Some("abrir"));
    for refused in ["", "   ", "a\u{0}b", "a\nb", &"x".repeat(201)] {
        assert_eq!(query(refused).checked_query(), None);
    }
}
