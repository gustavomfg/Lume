//! The `.gitignore` rules of a project, for the automatic context. No I/O: the app layer reads each `.gitignore` it meets
//! while it walks the project and adds its text with the folder it sits in.
//!
//! Supported, as git reads them: blank lines and `#` comments, `\#` and `\!` escapes, `!` to re-include, a trailing `/`
//! for folders only, a pattern with a `/` anchored to its `.gitignore` folder (a leading `/` is dropped), a pattern
//! without one matched against the name at any depth below that folder, `*` and `?` within one name, `**` across folders,
//! and `[...]` classes with ranges and `!`/`^` negation. The last matching rule wins, and a deeper `.gitignore` is added
//! after the ones above it, so it overrides them. A file inside an ignored folder is never reached, since the walk does not
//! enter the folder, which is also git's rule that a file cannot be re-included below an excluded folder.
//! Not supported: `.git/info/exclude`, the global excludes file, and trailing spaces escaped with `\`.

/// One rule of a `.gitignore`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Rule {
    /// The folder of the `.gitignore`, relative to the project, without a trailing `/`; empty for the root.
    base: String,
    pattern: Vec<char>,
    negated: bool,
    directory_only: bool,
    /// Whether the pattern is matched against the path below `base` (it had a `/`) or against the name alone.
    anchored: bool,
}

/// The rules of the `.gitignore` files read so far.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IgnoreRules {
    rules: Vec<Rule>,
}

impl IgnoreRules {
    /// Adds the rules of the `.gitignore` in `base` (relative to the project, empty for the root).
    pub fn add(&mut self, base: &str, text: &str) {
        let base = base.trim_matches('/').to_string();
        for line in text.lines() {
            let line = line.trim_end_matches(['\r', ' ', '\t']);
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (negated, line) = match line.strip_prefix('!') {
                Some(rest) => (true, rest),
                None => (false, line),
            };
            let line = line
                .strip_prefix('\\')
                .filter(|rest| rest.starts_with('#') || rest.starts_with('!'))
                .unwrap_or(line);
            let (directory_only, line) = match line.strip_suffix('/') {
                Some(rest) => (true, rest),
                None => (false, line),
            };
            if line.is_empty() {
                continue;
            }
            let anchored = line.contains('/');
            let pattern = line.trim_start_matches('/');
            if pattern.is_empty() {
                continue;
            }
            self.rules.push(Rule {
                base: base.clone(),
                pattern: pattern.chars().collect(),
                negated,
                directory_only,
                anchored,
            });
        }
    }

    /// Whether the rules ignore the path (relative to the project, `/` separated). `is_dir` says whether it is a folder.
    pub fn is_ignored(&self, path: &str, is_dir: bool) -> bool {
        let mut ignored = false;
        for rule in &self.rules {
            if rule.directory_only && !is_dir {
                continue;
            }
            let below = if rule.base.is_empty() {
                path
            } else {
                match path
                    .strip_prefix(rule.base.as_str())
                    .and_then(|rest| rest.strip_prefix('/'))
                {
                    Some(rest) => rest,
                    None => continue,
                }
            };
            let subject: Vec<char> = if rule.anchored {
                below.chars().collect()
            } else {
                below.rsplit('/').next().unwrap_or(below).chars().collect()
            };
            if glob(&rule.pattern, &subject) {
                ignored = !rule.negated;
            }
        }
        ignored
    }

    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }
}

/// Matches a gitignore glob against a path. `*` and `?` stay within one name; `**` crosses folders.
fn glob(pattern: &[char], text: &[char]) -> bool {
    match pattern.first() {
        None => text.is_empty(),
        Some('*') if pattern.get(1) == Some(&'*') => {
            let mut rest = &pattern[2..];
            while rest.first() == Some(&'*') {
                rest = &rest[1..];
            }
            if rest.is_empty() {
                return true;
            }
            if rest.first() == Some(&'/') {
                // `**/` matches no folder or any number of folders.
                let after = &rest[1..];
                if glob(after, text) {
                    return true;
                }
                return text.iter().enumerate().any(|(index, character)| {
                    *character == '/' && glob(after, &text[index + 1..])
                });
            }
            (0..=text.len()).any(|index| glob(rest, &text[index..]))
        }
        Some('*') => {
            let rest = &pattern[1..];
            for index in 0..=text.len() {
                if glob(rest, &text[index..]) {
                    return true;
                }
                if text.get(index) == Some(&'/') {
                    break;
                }
            }
            false
        }
        Some('?') => {
            text.first().is_some_and(|character| *character != '/')
                && glob(&pattern[1..], &text[1..])
        }
        Some('[') => match class(&pattern[1..], text.first().copied()) {
            Some((true, used)) => glob(&pattern[1 + used..], &text[1..]),
            Some((false, _)) => false,
            // An unclosed `[` is a plain character.
            None => text.first() == Some(&'[') && glob(&pattern[1..], &text[1..]),
        },
        Some('\\') if pattern.len() > 1 => {
            text.first() == Some(&pattern[1]) && glob(&pattern[2..], &text[1..])
        }
        Some(character) => text.first() == Some(character) && glob(&pattern[1..], &text[1..]),
    }
}

/// Reads a class after its `[`. Returns whether `character` matches and how many pattern characters the class used,
/// including its `]`; `None` when the class is not closed.
fn class(pattern: &[char], character: Option<char>) -> Option<(bool, usize)> {
    let mut index = 0;
    let negated = matches!(pattern.first(), Some('!' | '^'));
    if negated {
        index += 1;
    }
    let mut matched = false;
    let mut first = true;
    while index < pattern.len() {
        let current = pattern[index];
        if current == ']' && !first {
            let found = character.is_some_and(|value| value != '/') && (matched != negated);
            return Some((found, index + 1));
        }
        first = false;
        if pattern.get(index + 1) == Some(&'-')
            && pattern.get(index + 2).is_some_and(|end| *end != ']')
        {
            let end = pattern[index + 2];
            if character.is_some_and(|value| current <= value && value <= end) {
                matched = true;
            }
            index += 3;
        } else {
            if character == Some(current) {
                matched = true;
            }
            index += 1;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(text: &str) -> IgnoreRules {
        let mut rules = IgnoreRules::default();
        rules.add("", text);
        rules
    }

    #[test]
    fn names_match_at_any_depth_and_anchored_paths_only_from_their_folder() {
        let rules = rules("*.log\n/secret-notes.txt\ndocs/generated/\n");
        assert!(rules.is_ignored("debug.log", false));
        assert!(rules.is_ignored("src/deep/trace.log", false));
        assert!(rules.is_ignored("secret-notes.txt", false));
        assert!(!rules.is_ignored("src/secret-notes.txt", false));
        assert!(rules.is_ignored("docs/generated", true));
        assert!(
            !rules.is_ignored("docs/generated", false),
            "a folder rule does not match a file"
        );
        assert!(!rules.is_ignored("src/main.rs", false));
    }

    #[test]
    fn the_last_rule_wins_and_negation_re_includes() {
        let rules = rules("*.md\n!README.md\n# comment\n\n\\#hash\n");
        assert!(rules.is_ignored("notes.md", false));
        assert!(!rules.is_ignored("README.md", false));
        assert!(rules.is_ignored("#hash", false));
    }

    #[test]
    fn double_star_crosses_folders_and_single_star_does_not() {
        let rules = rules("a/**/z.txt\nlogs/*\n**/cache\nb/*.tmp\n");
        assert!(rules.is_ignored("a/z.txt", false));
        assert!(rules.is_ignored("a/b/c/z.txt", false));
        assert!(rules.is_ignored("logs/x", false));
        assert!(rules.is_ignored("deep/cache", true));
        assert!(rules.is_ignored("b/x.tmp", false));
        assert!(!rules.is_ignored("b/c/x.tmp", false));
    }

    #[test]
    fn classes_and_question_marks() {
        let rules = rules("file[0-9].txt\nv?.bin\n[!a]x\n");
        assert!(rules.is_ignored("file3.txt", false));
        assert!(!rules.is_ignored("filex.txt", false));
        assert!(rules.is_ignored("v1.bin", false));
        assert!(rules.is_ignored("bx", false));
        assert!(!rules.is_ignored("ax", false));
    }

    #[test]
    fn a_nested_gitignore_applies_below_its_folder_and_overrides_the_root() {
        let mut rules = IgnoreRules::default();
        rules.add("", "*.gen\n");
        rules.add("app", "!keep.gen\nlocal.txt\n");
        assert!(rules.is_ignored("x.gen", false));
        assert!(!rules.is_ignored("app/keep.gen", false));
        assert!(rules.is_ignored("app/local.txt", false));
        assert!(
            !rules.is_ignored("other/local.txt", false),
            "a rule stays in its folder"
        );
    }
}
