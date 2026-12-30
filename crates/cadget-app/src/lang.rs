//! The language of the window. A text is written in English where it is used,
//! inside [`tr!`], and its translation is in `lang/de/*.json`, English to
//! German. The English text is the key, so what lacks a translation shows in
//! English, and the tests find it.
//!
//! What agents, terminals and files get to see is never translated. Errors of
//! the other crates, which know nothing of languages, arrive in English;
//! [`message`] translates them where the window shows them.

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::LazyLock;

mod messages;
pub use messages::message;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    English,
    German,
}

/// Which language the user picked. `System` follows the desktop.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LanguageChoice {
    #[default]
    System,
    English,
    German,
}

impl LanguageChoice {
    pub const ALL: [LanguageChoice; 3] = [
        LanguageChoice::System,
        LanguageChoice::English,
        LanguageChoice::German,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            LanguageChoice::System => "system",
            LanguageChoice::English => "en",
            LanguageChoice::German => "de",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == s)
    }

    /// Languages go by their own name, so that everyone finds theirs.
    pub fn label(self) -> &'static str {
        match self {
            LanguageChoice::System => tr!("System"),
            LanguageChoice::English => "English",
            LanguageChoice::German => "Deutsch",
        }
    }

    pub fn language(self) -> Language {
        match self {
            LanguageChoice::System => of_locale(&sys_locale::get_locale().unwrap_or_default()),
            LanguageChoice::English => Language::English,
            LanguageChoice::German => Language::German,
        }
    }
}

/// The language for a locale such as `de-AT`; English for all we do not have.
fn of_locale(locale: &str) -> Language {
    let language = locale.split(['-', '_', '.', '@']).next().unwrap_or("");
    if language.eq_ignore_ascii_case("de") {
        Language::German
    } else {
        Language::English
    }
}

#[cfg(not(test))]
mod current {
    use super::Language;
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

    static GERMAN: AtomicBool = AtomicBool::new(false);

    pub fn set(language: Language) {
        GERMAN.store(language == Language::German, Relaxed);
    }

    pub fn get() -> Language {
        match GERMAN.load(Relaxed) {
            true => Language::German,
            false => Language::English,
        }
    }
}

/// Tests run side by side, so each has a language of its own: English,
/// unless it sets another.
#[cfg(test)]
mod current {
    use super::Language;
    use std::cell::Cell;

    thread_local!(static LANGUAGE: Cell<Language> = const { Cell::new(Language::English) });

    pub fn set(language: Language) {
        LANGUAGE.set(language);
    }

    pub fn get() -> Language {
        LANGUAGE.get()
    }
}

pub use current::{get, set};

/// The German texts, a file for each part of the app.
const GERMAN: &[(&str, &str)] = &[
    ("menus.json", include_str!("lang/de/menus.json")),
    ("tools.json", include_str!("lang/de/tools.json")),
    ("cards.json", include_str!("lang/de/cards.json")),
    ("commands.json", include_str!("lang/de/commands.json")),
    ("files.json", include_str!("lang/de/files.json")),
    ("section.json", include_str!("lang/de/section.json")),
    ("hotkeys.json", include_str!("lang/de/hotkeys.json")),
    ("repair.json", include_str!("lang/de/repair.json")),
    ("recent.json", include_str!("lang/de/recent.json")),
    ("updates.json", include_str!("lang/de/updates.json")),
    ("templates.json", include_str!("lang/de/templates.json")),
    ("thread.json", include_str!("lang/de/thread.json")),
    ("edges.json", include_str!("lang/de/edges.json")),
    ("palette.json", include_str!("lang/de/palette.json")),
    ("colors.json", include_str!("lang/de/colors.json")),
];

/// What the German files say, for a test of the fonts.
#[cfg(test)]
pub fn german_files() -> impl Iterator<Item = &'static str> {
    GERMAN
        .iter()
        .map(|(_, text)| *text)
        .chain([messages::MESSAGES])
}

static TO_GERMAN: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    let parse = |(name, text): &(&str, &str)| -> HashMap<String, String> {
        serde_json::from_str(text).unwrap_or_else(|e| panic!("{name}: {e}"))
    };
    GERMAN.iter().flat_map(parse).collect()
});

/// `english` in the language of the window. For texts that come from a
/// table; elsewhere use [`tr!`], whose texts the tests check.
pub fn translate(english: &'static str) -> &'static str {
    match get() {
        Language::English => english,
        Language::German => TO_GERMAN.get(english).map_or(english, String::as_str),
    }
}

/// Puts the `values` into the places `{name}` of `text`. Other braces stay:
/// in hints they stand for keys, see `Hotkeys::fill`.
pub fn fill(text: &str, values: &[(&str, &dyn Display)]) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('{') {
        out += before;
        let value = after.split_once('}').and_then(|(name, after)| {
            let (_, value) = values.iter().find(|(n, _)| *n == name)?;
            Some((value, after))
        });
        rest = match value {
            Some((value, after)) => {
                out += &value.to_string();
                after
            }
            None => {
                out.push('{');
                after
            }
        };
    }
    out + rest
}

/// A text in the language of the window: `tr!("Undo")` is a `&'static str`,
/// `tr!("{n} copied", n = ids.len())` a `String`. Every value is named; format
/// numbers before, as in `size = format!("{size:.2}")`.
macro_rules! tr {
    ($text:literal $(,)?) => {
        $crate::lang::translate($text)
    };
    ($text:literal, $($name:ident = $value:expr),+ $(,)?) => {
        $crate::lang::fill(
            $crate::lang::translate($text),
            &[$((stringify!($name), &$value as &dyn std::fmt::Display)),+],
        )
    };
}
pub(crate) use tr;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hotkeys::{Action, Group};
    use cadget_core::Command;
    use std::collections::BTreeSet;
    use std::path::Path;

    /// The texts of all `tr!("…")` in the sources, tests left out.
    fn used(dir: &Path, found: &mut BTreeSet<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                used(&path, found);
            } else if path.extension().is_some_and(|e| e == "rs") {
                // Git on Windows ends lines with \r\n.
                let source = std::fs::read_to_string(&path)
                    .unwrap()
                    .replace("\r\n", "\n");
                let source = source.split("#[cfg(test)]\nmod tests").next().unwrap();
                let code = source.lines().filter(|l| !l.trim_start().starts_with("//"));
                let code = code.collect::<Vec<_>>().join("\n");
                for (at, call) in code.match_indices("tr!(") {
                    // Not `include_str!(`.
                    let whole = !code[..at].ends_with(|c: char| c == '_' || c.is_alphanumeric());
                    let text = code[at + call.len()..].trim_start().strip_prefix('"');
                    if let Some(text) = text.filter(|_| whole) {
                        found.insert(literal(text));
                    }
                }
            }
        }
    }

    /// The string literal that `code` starts with, after its opening quote.
    fn literal(code: &str) -> String {
        let mut out = String::new();
        let mut chars = code.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '"' => return out,
                '\\' => match chars.next().unwrap() {
                    'n' => out.push('\n'),
                    '\n' => while chars.next_if(|c| c.is_whitespace()).is_some() {},
                    c @ ('"' | '\\') => out.push(c),
                    c => panic!("\\{c} in a text for tr!"),
                },
                c => out.push(c),
            }
        }
        panic!("a string without an end");
    }

    /// The English texts of the tables: names of actions and the like.
    pub fn table() -> impl Iterator<Item = String> {
        TO_GERMAN.keys().cloned()
    }

    /// What stands in braces in `text`: values and keys.
    fn places(text: &str) -> BTreeSet<&str> {
        let ends = text.split('{').skip(1);
        ends.filter_map(|p| Some(p.split_once('}')?.0)).collect()
    }

    #[test]
    fn every_text_is_translated_once_and_none_is_left_over() {
        let mut texts = BTreeSet::new();
        used(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut texts,
        );
        texts.extend(Action::all().map(|a| a.name().to_string()));
        texts.extend(Group::ALL.map(|g| g.name().to_string()));
        texts.extend(Command::specs().into_iter().map(|c| c.name.to_string()));
        texts.extend(messages::snaps());
        assert!(texts.contains("Undo") && texts.contains("System"));

        let missing: Vec<_> = (texts.iter())
            .filter(|t| !TO_GERMAN.contains_key(*t))
            .collect();
        assert!(missing.is_empty(), "no German for {missing:#?}");
        let unused: Vec<_> = TO_GERMAN.keys().filter(|t| !texts.contains(*t)).collect();
        assert!(unused.is_empty(), "nothing says {unused:#?}");
        let count = |(_, text): &(&str, &str)| {
            let table: serde_json::Map<String, serde_json::Value> =
                serde_json::from_str(text).unwrap();
            table.len()
        };
        let total: usize = GERMAN.iter().map(count).sum();
        assert_eq!(total, TO_GERMAN.len(), "a text is in two files");
    }

    #[test]
    fn translations_keep_values_and_keys() {
        for (english, german) in TO_GERMAN.iter() {
            assert!(!german.trim().is_empty(), "{english}");
            assert_eq!(places(english), places(german), "{english}");
        }
    }

    #[test]
    fn values_go_to_their_places() {
        let filled = fill(
            "{n} of {all}[ · {move} moves]",
            &[("all", &"{n}"), ("n", &2)],
        );
        assert_eq!(filled, "2 of {n}[ · {move} moves]");
        assert_eq!(fill("a { b", &[("b", &1)]), "a { b");
    }

    #[test]
    fn the_language_follows_the_choice() {
        for german in ["de", "de-DE", "de_AT.UTF-8", "DE-ch"] {
            assert_eq!(of_locale(german), Language::German, "{german}");
        }
        for other in ["", "C", "en-US", "den", "fr"] {
            assert_eq!(of_locale(other), Language::English, "{other}");
        }
        for choice in LanguageChoice::ALL {
            assert_eq!(LanguageChoice::parse(choice.as_str()), Some(choice));
        }
        assert_eq!(tr!("Undo"), "Undo");
        set(Language::German);
        assert_eq!(tr!("Undo"), "Rückgängig");
        assert_eq!(translate("not a text of the app"), "not a text of the app");
    }
}
