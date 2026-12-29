//! Interface language. The source text (the key) is English; the tables in `lang/*.tsv`
//! ("english<TAB>translation") translate it. Strings with numbers and names are translated by template:
//! `{}` in the table marks an insertion, e.g. the pair "Delete ({})" / its Spanish template translates
//! "Delete (3)" keeping the 3. The window, the CLI and the MCP server share it; English is the default.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

/// Interface languages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lang {
    #[default]
    En,
    Ru,
    Es,
}

impl Lang {
    /// The code used in settings files, `CABINETCRAFT_LANG` and `<html lang>`.
    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Ru => "ru",
            Lang::Es => "es",
        }
    }

    fn from_code(code: &str) -> Lang {
        match code.trim().to_ascii_lowercase().as_str() {
            "ru" => Lang::Ru,
            "es" => Lang::Es,
            _ => Lang::En,
        }
    }

    fn index(self) -> u8 {
        match self {
            Lang::En => 0,
            Lang::Ru => 1,
            Lang::Es => 2,
        }
    }

    fn from_index(i: u8) -> Lang {
        match i {
            1 => Lang::Ru,
            2 => Lang::Es,
            _ => Lang::En,
        }
    }
}

static LANG: AtomicU8 = AtomicU8::new(0);

/// Switch language: "ru" — Russian, "es" — Spanish, anything else — English.
pub fn set_language(lang: &str) {
    LANG.store(Lang::from_code(lang).index(), Ordering::Relaxed);
}

/// The selected language.
pub fn language() -> Lang {
    Lang::from_index(LANG.load(Ordering::Relaxed))
}

/// The selected language as a code ("en", "ru", "es").
pub fn language_code() -> &'static str {
    language().code()
}

pub fn russian() -> bool {
    language() == Lang::Ru
}

pub fn spanish() -> bool {
    language() == Lang::Es
}

/// Numbers are written with a decimal comma (Russian and Spanish).
pub fn decimal_comma() -> bool {
    matches!(language(), Lang::Ru | Lang::Es)
}

/// Language from the `CABINETCRAFT_LANG` environment variable (CLI, MCP); the former `DOWEL_LANG` still
/// works. English when neither is set.
pub fn from_env() {
    if let Ok(l) = std::env::var("CABINETCRAFT_LANG").or_else(|_| std::env::var("DOWEL_LANG")) {
        set_language(&l);
    }
}

/// Translation table: exact strings and templates with `{}`.
struct Table {
    exact: HashMap<&'static str, &'static str>,
    templates: Vec<(Vec<&'static str>, Vec<&'static str>)>,
}

impl Table {
    fn parse(tsv: &'static str) -> Table {
        let mut exact = HashMap::new();
        let mut templates = Vec::new();
        for line in tsv.lines() {
            let Some((en, tr)) = line.split_once('\t') else {
                continue;
            };
            if en.is_empty() || en.starts_with('#') {
                continue;
            }
            if en.contains("{}") {
                // A template of insertions only would match anything and recurse forever.
                if en.split("{}").all(str::is_empty) {
                    continue;
                }
                templates.push((en.split("{}").collect(), tr.split("{}").collect()));
            } else {
                exact.insert(en, tr);
            }
        }
        // Longer templates first: "Delete cabinet ({})" before "Delete ({})".
        templates.sort_by_key(|(en, _): &(Vec<&str>, Vec<&str>)| {
            std::cmp::Reverse(en.iter().map(|p| p.len()).sum::<usize>())
        });
        Table { exact, templates }
    }
}

fn ru_table() -> &'static Table {
    static T: OnceLock<Table> = OnceLock::new();
    T.get_or_init(|| Table::parse(include_str!("../lang/ru.tsv")))
}

fn es_table() -> &'static Table {
    static T: OnceLock<Table> = OnceLock::new();
    T.get_or_init(|| Table::parse(include_str!("../lang/es.tsv")))
}

fn table(lang: Lang) -> Option<&'static Table> {
    match lang {
        Lang::En => None,
        Lang::Ru => Some(ru_table()),
        Lang::Es => Some(es_table()),
    }
}

/// A Bazis compatibility name from `lang/bazis.tsv` (formula aliases "alias.W", the unit "unit.mm", …); "" if unknown.
pub fn bazis(key: &str) -> &'static str {
    static T: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    let t = T.get_or_init(|| {
        include_str!("../lang/bazis.tsv")
            .lines()
            .filter(|l| !l.starts_with('#'))
            .filter_map(|l| l.split_once('\t'))
            .collect()
    });
    t.get(key).copied().unwrap_or("")
}

/// Insertions of template `parts` in `text` (the pieces between `{}`), if the text matches it.
fn fill<'a>(parts: &[&str], text: &'a str) -> Option<Vec<&'a str>> {
    let mut rest = text.strip_prefix(parts[0])?;
    let mut args = Vec::new();
    for (k, lit) in parts.iter().enumerate().skip(1) {
        let last = k == parts.len() - 1;
        let at = if last {
            if !rest.ends_with(lit) || rest.len() < lit.len() {
                return None;
            }
            rest.len() - lit.len()
        } else if lit.is_empty() {
            return None;
        } else {
            rest.find(lit)?
        };
        args.push(&rest[..at]);
        rest = &rest[at + lit.len()..];
    }
    rest.is_empty().then_some(args)
}

/// Translate a string into `lang`; a string that is not in the table stays as it is.
fn translate(tb: &Table, text: &str) -> String {
    if let Some(tr) = tb.exact.get(text) {
        return (*tr).to_string();
    }
    for (en, tr) in &tb.templates {
        if let Some(args) = fill(en, text) {
            let mut out = String::from(tr[0]);
            for (k, piece) in tr.iter().enumerate().skip(1) {
                // An insertion may itself be a phrase from the table.
                out.push_str(
                    &args
                        .get(k - 1)
                        .map(|a| translate(tb, a))
                        .unwrap_or_default(),
                );
                out.push_str(piece);
            }
            return out;
        }
    }
    text.to_string()
}

/// Translate a string into the current language (no translation — as is).
pub fn t(text: impl AsRef<str>) -> String {
    let text = text.as_ref();
    match table(language()) {
        Some(tb) => translate(tb, text),
        None => text.to_string(),
    }
}

/// Translate into Russian regardless of the selected language.
pub fn ru(text: &str) -> String {
    translate(ru_table(), text)
}

/// Translate into Spanish regardless of the selected language.
pub fn es(text: &str) -> String {
    translate(es_table(), text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translates_exact_and_templates() {
        // Without the global language switch: tests run in parallel.
        assert_ne!(ru("New project"), "New project");
        assert_ne!(es("New project"), "New project");
        assert_eq!(
            ru("a line that is not in the table"),
            "a line that is not in the table"
        );
        // A template: the number is kept, the words are translated.
        assert!(ru("Delete (3)").ends_with("(3)") && ru("Delete (3)") != "Delete (3)");
        assert!(es("Delete (3)").ends_with("(3)") && es("Delete (3)") != "Delete (3)");
    }

    #[test]
    fn languages_have_codes_and_flags() {
        for (code, lang) in [
            ("en", Lang::En),
            ("ru", Lang::Ru),
            ("es", Lang::Es),
            ("ES", Lang::Es),
            ("xx", Lang::En),
        ] {
            assert_eq!(Lang::from_code(code), lang);
            assert_eq!(
                lang.code(),
                match lang {
                    Lang::En => "en",
                    Lang::Ru => "ru",
                    Lang::Es => "es",
                }
            );
            assert_eq!(Lang::from_index(lang.index()), lang);
        }
        assert!(!decimal_comma() || matches!(language(), Lang::Ru | Lang::Es));
    }

    #[test]
    fn bazis_names_are_there() {
        for k in [
            "alias.W", "alias.H", "alias.D", "alias.P", "alias.T", "alias.L", "alias.WZ", "unit.mm",
        ] {
            assert!(!bazis(k).is_empty(), "{k}");
        }
        assert_eq!(bazis("no.such.key"), "");
    }

    /// Every table: a tab on every line, some text in each template, the same number of insertions.
    #[test]
    fn tables_are_well_formed() {
        for (name, tsv) in [
            ("ru", include_str!("../lang/ru.tsv")),
            ("es", include_str!("../lang/es.tsv")),
        ] {
            for line in tsv.lines().filter(|l| !l.starts_with('#') && !l.is_empty()) {
                let (en, tr) = line
                    .split_once('\t')
                    .unwrap_or_else(|| panic!("{name}: no tab: {line}"));
                assert_eq!(
                    en.matches("{}").count(),
                    tr.matches("{}").count(),
                    "{name}: {line}"
                );
                assert!(!tr.trim().is_empty(), "{name}: empty translation: {line}");
                assert!(
                    !en.contains("{}") || !en.split("{}").all(str::is_empty),
                    "{name}: {line}"
                );
            }
        }
    }

    /// The manufacturing-method editor labels shown in the window read Spanish in the Spanish UI.
    #[test]
    fn method_editor_labels_are_translated_in_spanish() {
        for (en, expected) in [
            ("sides", "laterales"),
            ("top and bottom", "superior e inferior"),
            ("top", "arriba"),
            ("bottom", "abajo"),
            ("strip", "listón"),
            ("lip", "labio"),
            ("setback", "retroceso"),
            ("gap", "separación"),
            ("Rear rail, mm", "Listón trasero, mm"),
        ] {
            assert_eq!(es(en), expected, "{en}");
        }
    }

    #[test]
    fn template_matching() {
        assert_eq!(fill(&["Delete (", ")"], "Delete (12)"), Some(vec!["12"]));
        assert_eq!(
            fill(&["", " × ", " mm"], "600 × 400 mm"),
            Some(vec!["600", "400"])
        );
        assert_eq!(fill(&["Delete (", ")"], "Delete cabinet"), None);
    }
}
