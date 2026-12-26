//! Languages of the core. German and English are written in the code next to
//! each other (`l(de, en)`, `Text { de, en }`); every other language comes
//! from the catalog built from `translations/<code>/core_*.json`, looked up by
//! the English text. A text missing in a catalog shows in English.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hasher};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum Language {
    German,
    English,
    Spanish,
    French,
    Portuguese,
    Italian,
    Dutch,
    Polish,
    Czech,
    Russian,
    Ukrainian,
    Turkish,
    Arabic,
    Chinese,
    Japanese,
    Korean,
    Hindi,
    Indonesian,
}

#[derive(Clone, Copy, Debug)]
pub struct LanguageInfo {
    pub id: Language,
    /// ISO 639-1: "de", "en", "zh", ...
    pub code: &'static str,
    /// As the language calls itself.
    pub native_name: &'static str,
    pub right_to_left: bool,
}

const TABLE: [LanguageInfo; 18] = [
    LanguageInfo {
        id: Language::German,
        code: "de",
        native_name: "Deutsch",
        right_to_left: false,
    },
    LanguageInfo {
        id: Language::English,
        code: "en",
        native_name: "English",
        right_to_left: false,
    },
    LanguageInfo {
        id: Language::Spanish,
        code: "es",
        native_name: "Español",
        right_to_left: false,
    },
    LanguageInfo {
        id: Language::French,
        code: "fr",
        native_name: "Français",
        right_to_left: false,
    },
    LanguageInfo {
        id: Language::Portuguese,
        code: "pt",
        native_name: "Português",
        right_to_left: false,
    },
    LanguageInfo {
        id: Language::Italian,
        code: "it",
        native_name: "Italiano",
        right_to_left: false,
    },
    LanguageInfo {
        id: Language::Dutch,
        code: "nl",
        native_name: "Nederlands",
        right_to_left: false,
    },
    LanguageInfo {
        id: Language::Polish,
        code: "pl",
        native_name: "Polski",
        right_to_left: false,
    },
    LanguageInfo {
        id: Language::Czech,
        code: "cs",
        native_name: "Čeština",
        right_to_left: false,
    },
    LanguageInfo {
        id: Language::Russian,
        code: "ru",
        native_name: "Русский",
        right_to_left: false,
    },
    LanguageInfo {
        id: Language::Ukrainian,
        code: "uk",
        native_name: "Українська",
        right_to_left: false,
    },
    LanguageInfo {
        id: Language::Turkish,
        code: "tr",
        native_name: "Türkçe",
        right_to_left: false,
    },
    LanguageInfo {
        id: Language::Arabic,
        code: "ar",
        native_name: "العربية",
        right_to_left: true,
    },
    LanguageInfo {
        id: Language::Chinese,
        code: "zh",
        native_name: "中文",
        right_to_left: false,
    },
    LanguageInfo {
        id: Language::Japanese,
        code: "ja",
        native_name: "日本語",
        right_to_left: false,
    },
    LanguageInfo {
        id: Language::Korean,
        code: "ko",
        native_name: "한국어",
        right_to_left: false,
    },
    LanguageInfo {
        id: Language::Hindi,
        code: "hi",
        native_name: "हिन्दी",
        right_to_left: false,
    },
    LanguageInfo {
        id: Language::Indonesian,
        code: "id",
        native_name: "Bahasa Indonesia",
        right_to_left: false,
    },
];

/// All languages, in the order the settings list them.
pub fn languages() -> &'static [LanguageInfo] {
    &TABLE
}

pub fn language_info(language: Language) -> &'static LanguageInfo {
    &TABLE[language as usize]
}

/// By code ("fr", also "fr_FR" or "pt-BR"); English if the code is unknown.
pub fn language_from_code(code: &str) -> Language {
    let short: String = code
        .chars()
        .take_while(|c| c.is_ascii_alphabetic())
        .collect::<String>()
        .to_ascii_lowercase();
    TABLE
        .iter()
        .find(|i| i.code == short)
        .map(|i| i.id)
        .unwrap_or(Language::English)
}

// German stays the default so the CLI and the tests behave as before unless
// someone asks for another language.
static CURRENT: AtomicU8 = AtomicU8::new(Language::German as u8);

pub fn set_language(language: Language) {
    CURRENT.store(language as u8, Ordering::Relaxed);
}

thread_local! {
    /// The language `with_language` set for this thread only, so a test or
    /// a report in another language never changes what other threads see.
    // It is const already; on Android (emulated thread locals) clippy
    // still asks for it.
    #[allow(clippy::missing_const_for_thread_local)]
    static OVERRIDE: Cell<Option<Language>> = const { Cell::new(None) };
}

pub fn language() -> Language {
    if let Some(language) = OVERRIDE.with(Cell::get) {
        return language;
    }
    TABLE[CURRENT.load(Ordering::Relaxed) as usize].id
}

/// Texts packed by build.rs: deflate of `len` bytes, each text ended by a
/// zero byte.
struct Packed {
    len: usize,
    bytes: &'static [u8],
}

// TEXTS (how many texts there are), ENGLISH (the English texts, sorted) and
// PACKED (language code and the translations in the order of ENGLISH, empty
// where one is missing).
include!(concat!(env!("OUT_DIR"), "/catalogs.rs"));

/// Unpacked texts, found by their number. They stay in one block for the
/// rest of the run.
struct Texts {
    block: &'static str,
    /// Where each text ends; the next one starts after the zero byte.
    ends: Vec<u32>,
}

impl Texts {
    /// Unpacks into a block of the right size, so nothing grows and moves.
    /// Files that cannot be read give no texts, and everything stays English.
    fn unpack(packed: &Packed) -> Self {
        let mut raw = vec![0; packed.len];
        let input = std::iter::once(packed.bytes);
        let size =
            miniz_oxide::inflate::decompress_slice_iter_to_slice(&mut raw, input, false, true);
        let block = match String::from_utf8(raw) {
            Ok(text) if size == Ok(packed.len) => &*text.leak(),
            _ => "",
        };
        let mut ends = Vec::with_capacity(TEXTS);
        ends.extend(block.match_indices('\0').map(|(at, _)| at as u32));
        Self { block, ends }
    }

    fn get(&self, number: usize) -> Option<&'static str> {
        let end = *self.ends.get(number)? as usize;
        let start = match number {
            0 => 0,
            _ => self.ends[number - 1] as usize + 1,
        };
        Some(&self.block[start..end])
    }
}

/// The English texts and a hash table from a text to its number. The table
/// holds only the numbers: 2 bytes a slot instead of a map of references.
struct Keys {
    texts: Texts,
    slots: Vec<u16>,
}

/// A power of two, at most half full.
const SLOTS: usize = (TEXTS * 2).next_power_of_two();
const FREE: u16 = u16::MAX;

impl Keys {
    fn unpack() -> Self {
        let texts = Texts::unpack(&ENGLISH);
        let mut slots = vec![FREE; SLOTS];
        for number in 0..texts.ends.len() {
            let mut slot = Self::first_slot(texts.get(number).unwrap_or(""));
            while slots[slot] != FREE {
                slot = (slot + 1) % SLOTS;
            }
            slots[slot] = number as u16;
        }
        Self { texts, slots }
    }

    fn first_slot(en: &str) -> usize {
        let mut hasher = DefaultHasher::new();
        hasher.write(en.as_bytes());
        hasher.finish() as usize % SLOTS
    }

    fn number(&self, en: &str) -> Option<usize> {
        let mut slot = Self::first_slot(en);
        while self.slots[slot] != FREE {
            let number = usize::from(self.slots[slot]);
            if self.texts.get(number) == Some(en) {
                return Some(number);
            }
            slot = (slot + 1) % SLOTS;
        }
        None
    }
}

/// The English texts, unpacked once for all languages.
fn keys() -> &'static Keys {
    static KEYS: OnceLock<Keys> = OnceLock::new();
    KEYS.get_or_init(Keys::unpack)
}

/// The catalog of one language, unpacked the first time it is needed; a
/// program that only speaks German or English never unpacks any.
fn catalog(language: Language) -> Option<&'static Texts> {
    static CATALOGS: [OnceLock<Texts>; PACKED.len()] = [const { OnceLock::new() }; PACKED.len()];
    let code = language_info(language).code;
    let index = PACKED.iter().position(|(c, _)| *c == code)?;
    Some(CATALOGS[index].get_or_init(|| Texts::unpack(&PACKED[index].1)))
}

/// The translation of `en`, if the catalog of the language has one.
fn lookup(language: Language, en: &str) -> Option<&'static str> {
    let catalog = catalog(language)?;
    catalog
        .get(keys().number(en)?)
        .filter(|text| !text.is_empty())
}

/// The name of this program, from brand.json in the root of the repository.
pub const BRAND: &str = env!("BRAND_NAME");
/// The name the texts and the catalogs are written with.
const UPSTREAM_NAME: &str = "Caruspex";

/// The text with the own name in it. Each text with the name is kept once for
/// the rest of the run; there are about a hundred of them.
fn branded(text: &'static str) -> &'static str {
    static TEXTS: Mutex<BTreeMap<&'static str, &'static str>> = Mutex::new(BTreeMap::new());
    if BRAND == UPSTREAM_NAME || !text.contains(UPSTREAM_NAME) {
        return text;
    }
    let mut texts = TEXTS.lock().unwrap_or_else(PoisonError::into_inner);
    texts
        .entry(text)
        .or_insert_with(|| text.replace(UPSTREAM_NAME, BRAND).leak())
}

/// The catalog text of `en` in the given language, `en` itself if there is none.
pub fn translate_core(language: Language, en: &'static str) -> &'static str {
    branded(match language {
        Language::German | Language::English => en,
        other => lookup(other, en).unwrap_or(en),
    })
}

/// Same lookup for a text built at run time (owned strings).
pub fn translate_core_owned(language: Language, en: &str) -> String {
    let text = match language {
        Language::German | Language::English => en,
        other => lookup(other, en).unwrap_or(en),
    };
    text.replace(UPSTREAM_NAME, BRAND)
}

/// Picks the text for the active language.
pub fn l(de: &'static str, en: &'static str) -> &'static str {
    match language() {
        Language::German => branded(de),
        other => translate_core(other, en),
    }
}

/// A text in both languages, for tables of static data.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Text {
    pub de: &'static str,
    pub en: &'static str,
}

impl Text {
    pub const fn new(de: &'static str, en: &'static str) -> Self {
        Self { de, en }
    }
    pub fn get(&self) -> &'static str {
        l(self.de, self.en)
    }
    pub fn is_empty(&self) -> bool {
        self.de.is_empty() && self.en.is_empty()
    }
}

/// Runs `f` with another active language and switches back afterwards.
/// For tests and for rendering a report in a chosen language. Only the
/// calling thread sees the other language; tests run in parallel and the
/// interface keeps its language meanwhile.
pub fn with_language<R>(language: Language, f: impl FnOnce() -> R) -> R {
    // Restores the previous state even if `f` panics.
    struct Restore(Option<Language>);
    impl Drop for Restore {
        fn drop(&mut self) {
            OVERRIDE.with(|o| o.set(self.0));
        }
    }
    let _restore = Restore(OVERRIDE.with(|o| o.replace(Some(language))));
    f()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_and_fallback() {
        assert_eq!(language_from_code("pt-BR"), Language::Portuguese);
        assert_eq!(language_from_code("fr_FR"), Language::French);
        assert_eq!(language_from_code("xx"), Language::English);
        assert_eq!(languages().len(), 18);
        assert!(language_info(Language::Arabic).right_to_left);
    }

    #[test]
    fn catalog_has_every_language() {
        for info in languages().iter().skip(2) {
            // One text, or an empty one, for every English text: a catalog
            // of another length would show the wrong translations.
            let texts = catalog(info.id).unwrap();
            assert_eq!(texts.ends.len(), TEXTS, "{}", info.code);
            let translated = (0..TEXTS).filter(|&n| texts.get(n) != Some("")).count();
            assert!(translated > 3000, "{}: {translated}", info.code);
        }
        assert!(catalog(Language::German).is_none());
        let text = Text::new("Zündkerzen", "Spark plugs");
        assert_eq!(with_language(Language::German, || text.get()), "Zündkerzen");
        assert_eq!(
            with_language(Language::English, || text.get()),
            "Spark plugs"
        );
        assert_eq!(
            translate_core(Language::Spanish, "no such text 123"),
            "no such text 123"
        );
    }

    #[test]
    fn texts_show_the_own_name() {
        let text = Text::new("Caruspex Demo-Auto", "Caruspex demo car");
        for info in languages() {
            let shown = with_language(info.id, || text.get());
            assert!(shown.contains(BRAND), "{}: {shown}", info.code);
            assert_eq!(shown, with_language(info.id, || text.get()));
        }
        assert_eq!(
            translate_core(Language::English, "Spark plugs"),
            "Spark plugs"
        );
    }

    #[test]
    fn every_english_text_is_found() {
        let keys = keys();
        assert_eq!(keys.texts.ends.len(), TEXTS);
        for number in 0..TEXTS {
            let en = keys.texts.get(number).unwrap();
            assert_eq!(keys.number(en), Some(number), "{en}");
        }
        assert_eq!(keys.number(""), None);
        assert_eq!(keys.texts.get(TEXTS), None);
    }

    #[test]
    fn catalogs_are_packed() {
        // About 11.2 MB of texts as JSON; packed, with the English texts
        // stored once, they must stay far below (2.11 MB in December 2026).
        let packed = ENGLISH.bytes.len() + PACKED.iter().map(|(_, p)| p.bytes.len()).sum::<usize>();
        assert!(packed > 100_000 && packed < 2_200_000, "{packed}");
        assert_eq!(translate_core(Language::Spanish, "unknown"), "desconocido");
        assert_ne!(
            translate_core(Language::Japanese, "unknown"),
            "unknown",
            "Japanese has the word"
        );
    }
}
