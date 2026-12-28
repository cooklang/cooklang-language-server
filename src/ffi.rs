//! What the apps call, through UniFFI.
//!
//! Offsets and lengths count UTF-16 units from the start of the text, as the text
//! views of iOS and Android do.

use std::ops::Range;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;

use cooklang::Extensions;

use crate::highlight::{highlight, HighlightKind};
use crate::suggest::{suggest, Library, SuggestionKind};
use crate::DocumentKind;

/// The library failed. The editor goes on without colours and suggestions.
#[derive(Debug, uniffi::Error)]
pub enum EditorSupportError {
    Internal { reason: String },
}

impl std::fmt::Display for EditorSupportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self::Internal { reason } = self;
        write!(f, "{reason}")
    }
}

impl std::error::Error for EditorSupportError {}

/// A part of the text to colour.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TextHighlight {
    pub start: u32,
    pub length: u32,
    pub kind: HighlightKind,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TextSuggestion {
    pub title: String,
    /// A recipe's folder, a product's aisle.
    pub detail: Option<String>,
    pub kind: SuggestionKind,
    pub insert_text: String,
    /// Where the cursor goes, from the start of `insert_text`.
    pub cursor_offset: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TextSuggestions {
    /// What the chosen one's `insert_text` replaces.
    pub replace_start: u32,
    pub replace_length: u32,
    /// Never empty, the best first.
    pub items: Vec<TextSuggestion>,
}

/// The parts of `text` that mean something, in order, never overlapping.
#[uniffi::export]
pub fn highlight_text(
    text: String,
    document: DocumentKind,
) -> Result<Vec<TextHighlight>, EditorSupportError> {
    guarded(|| {
        let mut units = Units::new(&text);
        highlight(&text, document, Extensions::empty())
            .into_iter()
            .map(|h| {
                let (start, length) = units.range(h.range);
                TextHighlight {
                    start,
                    length,
                    kind: h.kind,
                }
            })
            .collect()
    })
}

/// Suggests names, with what the library holds. Made once for an editor.
#[derive(uniffi::Object)]
pub struct Suggester {
    library: Library,
}

#[uniffi::export]
impl Suggester {
    /// `recipes` are files as paths from the library's top, `Mains/Risotto.cook`.
    /// `aisle_conf` is that file's text; none when it is missing or not known.
    #[uniffi::constructor]
    pub fn new(
        recipes: Vec<String>,
        aisle_conf: Option<String>,
    ) -> Result<Arc<Self>, EditorSupportError> {
        guarded(|| {
            Arc::new(Self {
                library: Library::new(&recipes, aisle_conf.as_deref()),
            })
        })
    }

    /// The suggestions at `cursor`, or none where no name is typed or none fits.
    pub fn suggest(
        &self,
        text: String,
        cursor: u32,
        document: DocumentKind,
    ) -> Result<Option<TextSuggestions>, EditorSupportError> {
        guarded(|| {
            let found = suggest(&text, byte_at(&text, cursor), document, &self.library)?;
            let (replace_start, replace_length) = Units::new(&text).range(found.replace);
            Some(TextSuggestions {
                replace_start,
                replace_length,
                items: found
                    .items
                    .into_iter()
                    .map(|item| TextSuggestion {
                        cursor_offset: units_in(&item.insert[..item.cursor]),
                        title: item.title,
                        detail: item.detail,
                        kind: item.kind,
                        insert_text: item.insert,
                    })
                    .collect(),
            })
        })
    }
}

/// A panic that crossed into the app would close it, and the text being written
/// with it.
fn guarded<T>(work: impl FnOnce() -> T) -> Result<T, EditorSupportError> {
    catch_unwind(AssertUnwindSafe(work)).map_err(|panic| {
        let reason = panic
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| panic.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "unknown panic".to_string());
        EditorSupportError::Internal { reason }
    })
}

fn units_in(text: &str) -> u32 {
    text.encode_utf16().count() as u32
}

/// The byte where the UTF-16 unit `offset` is, or the start of its character
/// when it is the second of a pair.
fn byte_at(text: &str, offset: u32) -> usize {
    let mut units = 0;
    for (byte, c) in text.char_indices() {
        units += c.len_utf16() as u32;
        if units > offset {
            return byte;
        }
    }
    text.len()
}

/// Turns byte ranges, given in order, into UTF-16 ones in one pass.
struct Units<'a> {
    text: &'a str,
    byte: usize,
    unit: u32,
}

impl<'a> Units<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            byte: 0,
            unit: 0,
        }
    }

    fn range(&mut self, range: Range<usize>) -> (u32, u32) {
        self.unit += units_in(&self.text[self.byte..range.start]);
        let start = self.unit;
        let length = units_in(&self.text[range.clone()]);
        self.unit += length;
        self.byte = range.end;
        (start, length)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(text: &str, start: u32, length: u32) -> String {
        let units: Vec<u16> = text.encode_utf16().collect();
        String::from_utf16(&units[start as usize..(start + length) as usize]).unwrap()
    }

    #[test]
    fn highlights_count_utf16() {
        let text = "Щи 🍲:\nд🍅 @лук{1%кг}";
        let parts: Vec<_> = highlight_text(text.to_string(), DocumentKind::Recipe)
            .unwrap()
            .iter()
            .map(|h| part(text, h.start, h.length))
            .collect();
        assert_eq!(parts, ["@лук{", "1", "%", "кг", "}"]);
    }

    #[test]
    fn suggestions_count_utf16() {
        let suggester = Suggester::new(vec!["Супы/Борщ 🍲.cook".to_string()], None).unwrap();
        let text = "🍅 - @бо и 🍅";
        let cursor = units_in("🍅 - @бо");
        let found = suggester
            .suggest(text.to_string(), cursor, DocumentKind::Menu)
            .unwrap()
            .unwrap();
        assert_eq!(part(text, found.replace_start, found.replace_length), "бо");
        let item = &found.items[0];
        assert_eq!(item.insert_text, "./Супы/Борщ 🍲{}");
        assert_eq!(
            part(&item.insert_text, 0, item.cursor_offset),
            "./Супы/Борщ 🍲{"
        );
        assert_eq!(item.detail.as_deref(), Some("Супы"));
    }

    #[test]
    fn an_offset_inside_a_pair_or_past_the_end_is_safe() {
        assert_eq!(byte_at("a🍅b", 2), 1);
        assert_eq!(byte_at("a🍅b", 3), 5);
        assert_eq!(byte_at("a🍅b", 99), 6);
    }

    #[test]
    fn a_panic_becomes_an_error() {
        let failed: Result<(), _> = guarded(|| panic!("at {}", 7));
        assert_eq!(failed.unwrap_err().to_string(), "at 7");
    }
}
