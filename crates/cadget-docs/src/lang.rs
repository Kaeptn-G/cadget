//! The two languages of the site. A text of the templates is written in both
//! where it is used ([`Lang::pick`]); names of tools, menus and buttons come
//! from the German texts of the app itself ([`Lang::name`]).

use std::collections::HashMap;
use std::path::Path;

/// English, or German with what the app calls its things, by their English name.
#[derive(Default)]
pub struct Lang {
    german: Option<HashMap<String, String>>,
}

impl Lang {
    pub fn english() -> Self {
        Lang::default()
    }

    /// Reads the names from `app`, the folder with the German texts of the
    /// app, and from the file `more` those the app does not have yet.
    pub fn german(app: &Path, more: &Path) -> Result<Self, String> {
        let mut names = HashMap::new();
        for path in [vec![more.to_path_buf()], crate::files(app, "json")?].concat() {
            let texts: HashMap<String, String> = serde_json::from_str(&crate::read(&path)?)
                .map_err(|e| format!("{}: {e}", path.display()))?;
            names.extend(texts);
        }
        Ok(Self::with(names))
    }

    pub(crate) fn with(names: HashMap<String, String>) -> Self {
        Lang {
            german: Some(names),
        }
    }

    pub fn is_german(&self) -> bool {
        self.german.is_some()
    }

    pub fn code(&self) -> &'static str {
        self.pick("en", "de")
    }

    pub fn pick<T>(&self, english: T, german: T) -> T {
        if self.is_german() { german } else { english }
    }

    /// What the app calls `english`.
    pub fn name(&self, english: &str) -> Result<String, String> {
        match &self.german {
            None => Ok(english.to_string()),
            Some(names) => names
                .get(english)
                .cloned()
                .ok_or_else(|| format!("the app has no German for \"{english}\"")),
        }
    }

    /// Puts names of the app in place of `{{English name}}`.
    pub fn fill(&self, text: &str) -> Result<String, String> {
        let mut parts = text.split("{{");
        let mut out = parts.next().unwrap_or_default().to_string();
        for part in parts {
            let (name, rest) = part.split_once("}}").ok_or("{{ without }}")?;
            out += &self.name(name)?;
            out += rest;
        }
        Ok(out)
    }

    /// Numbers as people write them: German has a comma for the decimals.
    pub fn number(&self, number: &str) -> String {
        self.pick(number.to_string(), number.replace('.', ","))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_those_of_the_app() {
        let german = Lang::with([("Circle".into(), "Kreis".into())].into());
        assert_eq!(german.fill("a {{Circle}}, b").unwrap(), "a Kreis, b");
        assert!(german.fill("{{Square}}").unwrap_err().contains("Square"));
        assert!(german.fill("{{Circle").is_err());
        assert_eq!(german.number("4.5;10"), "4,5;10");
        let english = Lang::english();
        assert_eq!(english.fill("{{Circle}} 1.5").unwrap(), "Circle 1.5");
    }
}
