//! Messages that come in English: errors of the other crates, which agents get
//! as they are, those of the system and what is said before the language is
//! known. The window translates them when it shows them, by the patterns in
//! `de/messages.json`.

use super::{Language, fill, get};
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::fmt::Display;
use std::sync::LazyLock;

/// English to German. Both have the same places, such as `{name}`, for what
/// differs. The values of `{n}` and `{id}` are whole numbers; those of
/// `{error}` and `{what}` are messages themselves.
pub(super) const MESSAGES: &str = include_str!("de/messages.json");

/// The patterns with the most fixed text first: they fit best.
static TO_GERMAN: LazyLock<Vec<(String, String)>> = LazyLock::new(|| {
    let table: BTreeMap<String, String> =
        serde_json::from_str(MESSAGES).unwrap_or_else(|e| panic!("messages.json: {e}"));
    let mut table: Vec<_> = table.into_iter().collect();
    table.sort_by_key(|(english, _)| Reverse(shape(english).len()));
    table
});

/// `pattern` with nothing in its places: `cut '{name}'` becomes `cut '{}'`.
fn shape(pattern: &str) -> String {
    let mut parts = pattern.split('{');
    let mut out = parts.next().unwrap_or_default().to_string();
    for part in parts {
        out += "{}";
        out += part.split_once('}').map_or(part, |(_, after)| after);
    }
    out
}

/// `english`, a message such as the error of a Command, in the language of
/// the window. One without a German pattern stays as it is.
pub fn message(english: impl Display) -> String {
    let english = english.to_string();
    match get() {
        Language::English => english,
        Language::German => german(&english).unwrap_or(english),
    }
}

fn german(english: &str) -> Option<String> {
    let known = TO_GERMAN.iter().find_map(|(pattern, german_pattern)| {
        let mut values = Vec::new();
        for (name, value) in values_in(pattern, english)? {
            let nested = matches!(name, "error" | "what");
            let value = nested
                .then(|| german(value))
                .flatten()
                .unwrap_or(value.into());
            values.push((name, value));
        }
        let values: Vec<(&str, &dyn Display)> = (values.iter())
            .map(|(name, value)| (*name, value as &dyn Display))
            .collect();
        Some(fill(german_pattern, &values))
    });
    // What is wrong with a Body is a list: "4 open edges, 1 degenerate face".
    known.or_else(|| {
        let (first, rest) = english.split_once(", ")?;
        Some(format!("{}, {}", german(first)?, german(rest)?))
    })
}

/// What `text` has in the places of `pattern`, if it is made from it.
fn values_in<'a>(pattern: &'a str, text: &'a str) -> Option<Vec<(&'a str, &'a str)>> {
    let Some((before, after)) = pattern.split_once('{') else {
        return (pattern == text).then(Vec::new);
    };
    let text = text.strip_prefix(before)?;
    let (name, after) = after.split_once('}')?;
    let fits =
        |value: &str| !matches!(name, "n" | "id") || value.bytes().all(|b| b.is_ascii_digit());
    if after.is_empty() {
        return fits(text).then(|| vec![(name, text)]);
    }
    let next = after.split('{').next()?;
    let mut ends = text.match_indices(next).map(|(at, _)| at);
    ends.find_map(|at| {
        let mut found = values_in(after, &text[at..]).filter(|_| fits(&text[..at]))?;
        found.insert(0, (name, &text[..at]));
        Some(found)
    })
}

#[cfg(test)]
pub(super) use tests::snaps;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::{set, tr};
    use cadget_core::boolean::BooleanOp;
    use cadget_core::command::{Boolean, Cut, PushPull};
    use cadget_core::mesh::ManifoldReport;
    use cadget_core::{Command, Document, EntityId};
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};

    /// Messages of the system and of libraries, which no scan can find.
    const FOREIGN: &[&str] = &[
        "No such file or directory (os error {code})",
        "Permission denied (os error {code})",
        "Operation not permitted (os error {code})",
        "File exists (os error {code})",
        "Not a directory (os error {code})",
        "Is a directory (os error {code})",
        "No space left on device (os error {code})",
        "Read-only file system (os error {code})",
        "File name too long (os error {code})",
        "Input/output error (os error {code})",
        "Address already in use (os error {code})",
        "Connection refused (os error {code})",
        "Network is unreachable (os error {code})",
        "failed to fill whole buffer",
        "stream did not contain valid UTF-8",
        "invalid Zip archive: {error}",
        "unsupported Zip archive: {error}",
        "specified file not found in archive",
        "io: {error}",
        "http status: {code}",
        "timeout: {step}",
        "host not found",
        "connection failed",
    ];

    /// Said with a number before it, see [`counts_of_all_kinds`], and the
    /// sizes of an outline, which are identifiers.
    const WORDS: &[&str] = &[
        "1 open edge",
        "{n} open edges",
        "1 edge shared by more than two faces",
        "{n} edges shared by more than two faces",
        "1 edge between faces facing opposite ways",
        "{n} edges between faces facing opposite ways",
        "1 degenerate face",
        "{n} degenerate faces",
        "1 place where the surface passes through itself",
        "{n} places where the surface passes through itself",
        "across_flats",
        "width",
        "length",
        "radius",
        "diameter",
        "head",
        "slot",
        "flat",
    ];

    /// Not shown in the window, or a name that is stored in the project.
    const NOT_SHOWN: &[&str] = &[
        "base displaycolor=",
        "m:color color=",
        // Names.
        "3MF, STL",
        "Body {}",
        "Group {}",
        "Pin {}",
        "Pin ",
        "Thread {}",
        "{} cut",
        "{} copy",
        "Imported body",
        // Counted in WORDS.
        "open edge",
        "open edges",
        "edge shared by more than two faces",
        "edges shared by more than two faces",
        "edge between faces facing opposite ways",
        "edges between faces facing opposite ways",
        "degenerate face",
        "degenerate faces",
        "place where the surface passes through itself",
        "places where the surface passes through itself",
        // For a terminal, a file or another program.
        "files cannot be dropped into the window",
        "pinching on a touchpad does nothing",
        "claude mcp add --transport http cadget {} --header \"Authorization: Bearer {}\"",
        "installed amd64",
        "installed arm64",
        "/i \"{}\" APPLICATIONFOLDER={} {}",
        "the files were not named in time",
        "template {}",
        "Bearer ",
        "Cadget: {} copied",
        "-f=${} ${}",
        "mMcCiInN\" ",
        "template menu",
        // The same in every language.
        "Cadget: Copyright 2026 Kaeptn-G, Apache License 2.0",
        "{}hotkeys.json: {}",
        "hotkeys.json: {}",
        "r {}",
        "{} (Δ {}; {}; {})",
        "{} mm",
        " mm",
        "{} × {} × {} mm",
        "{}{} mm³",
        "{}  Ctrl+C",
        "{}  Ctrl+V",
        "x {}  y {}  z {}",
        // Of the pictures in the program itself.
        "unsupported path command {}",
        "number without a command at {}",
        "expected a number at {}",
    ];

    /// Files of the app that only speak to a terminal.
    const TERMINAL: &[&str] = &["main.rs", "bench.rs", "console.rs", "devshot.rs"];

    /// What stands before a literal that is not for the user.
    const INTERNAL: &[&str] = &[
        "expect(",
        "panic!(",
        "assert!(steps >= n,",
        "eprintln!(",
        "writeln!(w,",
        "writeln!( w,",
        "let tag = b",
        "ignore =",
        ".name(",
        ".name(format!(",
        "tr!(",
    ];

    fn crates() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
    }

    fn sources(dir: &Path, found: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap();
            // Tests in files of their own.
            if ["flows.rs", "german.rs", "testing.rs"].contains(&name) {
                continue;
            }
            if path.is_dir() {
                sources(&path, found);
            } else if name.ends_with(".rs") {
                found.push(path);
            }
        }
    }

    /// The string literals of a file without its tests, raw ones left out,
    /// each with the code before it.
    fn literals(path: &Path) -> Vec<(String, String)> {
        let source = std::fs::read_to_string(path).unwrap();
        let source = source.replace("\r\n", "\n");
        let tests = ["#[cfg(test)]\nmod tests", "#[cfg(test)]\npub mod fake"];
        let end = tests.iter().filter_map(|t| source.find(t)).min();
        let mut rest = &source[..end.unwrap_or(source.len())];
        let (mut found, mut code) = (Vec::new(), String::new());
        while let Some(c) = rest.chars().next() {
            if rest.starts_with("//") {
                rest = &rest[rest.find('\n').unwrap_or(rest.len())..];
            } else if rest.starts_with("r\"") || rest.starts_with("r#\"") {
                let end = if rest.starts_with("r#") { "\"#" } else { "\"" };
                let from = 1 + end.len();
                rest = &rest[from + rest[from..].find(end).unwrap() + end.len()..];
            } else if rest.starts_with("'\"'") {
                rest = &rest[3..];
            } else if c == '"' {
                let mut escaped = false;
                let end = rest[1..].find(|c| {
                    let end = c == '"' && !escaped;
                    escaped = c == '\\' && !escaped;
                    end
                });
                let (text, after) = rest[1..].split_at(end.unwrap());
                let before = code.split_whitespace().collect::<Vec<_>>().join(" ");
                found.push((before, unescaped(text)));
                code.clear();
                rest = &after[1..];
            } else {
                code.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
        found
    }

    /// `text` as the program has it, as far as texts for people need it.
    fn unescaped(text: &str) -> String {
        let mut lines = text.split("\\\n");
        let first = lines.next().unwrap_or_default().to_string();
        let text = lines.fold(first, |all, line| all + line.trim_start());
        text.replace("\\\"", "\"")
    }

    /// Whether `text` is more than an identifier: words with a space.
    fn is_text(text: &str) -> bool {
        let words = shape(text).replace("{}", "");
        words.contains(' ') && words.contains(char::is_alphabetic)
    }

    /// What the inference says beside the cursor: a table in cadget-core.
    pub fn snaps() -> Vec<String> {
        let found = literals(&crates().join("cadget-core/src/inference.rs"));
        let found = found
            .into_iter()
            .filter(|(before, _)| before.ends_with("=>"));
        found.map(|(_, text)| text).collect()
    }

    #[test]
    fn every_message_has_german_and_none_is_left_over() {
        let mut files = Vec::new();
        for dir in ["cadget-core", "cadget-io", "cadget-app"] {
            sources(&crates().join(dir).join("src"), &mut files);
        }
        files.push(crates().join("cadget-agent/src/http.rs"));
        let mut texts = BTreeSet::new();
        for file in files {
            let name = file.file_name().unwrap().to_str().unwrap();
            if TERMINAL.contains(&name) {
                continue;
            }
            for (before, text) in literals(&file) {
                let internal = INTERNAL.iter().any(|i| before.ends_with(i));
                // Identifiers of cards and threads begin with the name.
                if is_text(&text) && !internal && !text.to_lowercase().starts_with("cadget ") {
                    texts.insert(shape(&text));
                }
            }
        }
        // The rest of cadget-agent only speaks to agents, but for this.
        let agent = literals(&crates().join("cadget-agent/src/tools.rs"));
        let meanwhile = agent
            .iter()
            .find(|(before, _)| before.contains("const ANOTHER"));
        texts.insert(meanwhile.unwrap().1.clone());

        let known: BTreeSet<String> = TO_GERMAN.iter().map(|(e, _)| shape(e)).collect();
        let elsewhere: BTreeSet<String> = (NOT_SHOWN.iter().map(|t| t.to_string()))
            .chain(snaps())
            .chain(crate::lang::tests::table())
            .collect();
        let missing: Vec<_> = (texts.iter())
            .filter(|t| !known.contains(*t) && !elsewhere.contains(*t))
            .collect();
        assert!(missing.is_empty(), "no German for {missing:#?}");
        let gone: Vec<_> = NOT_SHOWN.iter().filter(|t| !texts.contains(**t)).collect();
        assert!(gone.is_empty(), "nothing says {gone:#?}");
        texts.extend(FOREIGN.iter().chain(WORDS).map(|t| shape(t)));
        // A place and another: too short to count as a text.
        texts.insert("{}: {}".into());
        let unused: Vec<_> = known.iter().filter(|t| !texts.contains(*t)).collect();
        assert!(unused.is_empty(), "nothing says {unused:#?}");
    }

    #[test]
    fn translations_keep_their_places() {
        let places = |text: &str| -> BTreeSet<String> {
            let parts = text.split('{').skip(1);
            parts.map(|p| p.split_once('}').unwrap().0.into()).collect()
        };
        for (english, german) in TO_GERMAN.iter() {
            assert!(!german.trim().is_empty(), "{english}");
            assert_eq!(places(english), places(german), "{english}");
        }
    }

    #[test]
    fn counts_of_all_kinds() {
        set(Language::German);
        for n in [1, 23] {
            let zero = ManifoldReport::default();
            for report in [
                ManifoldReport {
                    open_edges: n,
                    ..zero
                },
                ManifoldReport {
                    overshared_edges: n,
                    ..zero
                },
                ManifoldReport {
                    flipped_edges: n,
                    ..zero
                },
                ManifoldReport {
                    degenerate_faces: n,
                    ..zero
                },
                ManifoldReport {
                    crossings: n,
                    ..zero
                },
            ] {
                let english = report.describe().unwrap();
                let german = message(&english);
                assert_ne!(german, english);
                assert!(german.starts_with(&format!("{n} ")), "{german}");
            }
        }
        let all = ManifoldReport {
            open_edges: 4,
            overshared_edges: 1,
            flipped_edges: 2,
            degenerate_faces: 1,
            crossings: 3,
        };
        assert_eq!(
            message(all.describe().unwrap()),
            "4 offene Kanten, 1 Kante mit mehr als zwei Flächen, \
             2 Kanten zwischen gegenläufigen Flächen, 1 entartete Fläche, \
             3 Stellen, an denen die Oberfläche durch sich selbst geht"
        );
    }

    #[test]
    fn errors_of_commands_with_names_and_reasons() {
        let mut doc = Document::new();
        let mut fail = |cmd| doc.execute(&cmd).unwrap_err();
        let pull = fail(Command::PushPull(PushPull {
            face: EntityId(7),
            distance: 1.0,
        }));
        let same = fail(Command::Boolean(Boolean {
            op: BooleanOp::Union,
            target: EntityId(1),
            tool: EntityId(1),
            also: Vec::new(),
            keep_tool: false,
            colors: Default::default(),
        }));
        let cut = fail(Command::Cut(Cut {
            ids: Vec::new(),
            point: [0.0; 3],
            normal: None,
            pins: None,
        }));
        assert_eq!(message(&cut), cut.to_string(), "English stays");
        set(Language::German);
        for (error, german) in [
            (pull.to_string(), "es gibt nichts mit der Id EntityId(7)"),
            (
                same.to_string(),
                "Ziel und Werkzeug müssen verschiedene Körper sein",
            ),
            (cut.to_string(), "die Ebene geht durch keinen Körper"),
            (
                "invalid: cannot cut 'lid: it's 1, 2': a part would not be manifold: \
                 edge 1-2 is open or shared by more than two faces"
                    .into(),
                "„lid: it's 1, 2“ lässt sich nicht schneiden: ein Teil wäre nicht manifold: \
                 die Kante 1-2 ist offen oder hat mehr als zwei Flächen",
            ),
            (
                "body 'the result is empty' is not manifold: 1 open edge, 2 degenerate faces"
                    .into(),
                "der Körper „the result is empty“ ist nicht manifold: \
                 1 offene Kante, 2 entartete Flächen",
            ),
            (
                "invalid file: sketch face 3: a direction does not have length 1".into(),
                "ungültige Datei: Skizzenfläche 3: eine Richtung hat nicht die Länge 1",
            ),
        ] {
            assert_eq!(message(&error), german, "{error}");
        }
    }

    #[test]
    fn what_is_not_known_stays() {
        set(Language::German);
        assert_eq!(message("some new error, 1"), "some new error, 1");
        assert_eq!(message("4 odd edges"), "4 odd edges");
        assert_eq!(
            message("invalid file: expected value at line 1"),
            "ungültige Datei: expected value at line 1"
        );
        assert_eq!(message(""), "");
        assert_eq!(tr!("Undo"), "Rückgängig");
    }
}
