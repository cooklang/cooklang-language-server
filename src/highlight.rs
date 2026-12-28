//! What each part of a recipe's text is, for colouring it.
//!
//! Components, sections and metadata come from the parser's events, so they are
//! coloured exactly where the recipe has them, and a mistake in the text only
//! affects itself. The parser skips comments and does not split front matter,
//! so those two are read here, by the parser's own rules.

use std::ops::Range;

use cooklang::parser::{BlockKind, Event, PullParser, Quantity};
use cooklang::{Extensions, Located, Span};
use unicode_normalization::char::is_combining_mark;

use crate::DocumentKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Enum))]
pub enum HighlightKind {
    /// An ingredient's marker, name and braces.
    Ingredient,
    /// The same of a piece of cookware.
    Cookware,
    /// The same of a timer.
    Timer,
    /// The number in a component's braces.
    Amount,
    /// The unit after `%`.
    Unit,
    /// What a component has in parentheses.
    Note,
    /// A section's whole line.
    Section,
    /// A meal's name in a meal plan, with its colon: `Breakfast:`.
    Meal,
    /// A key of the front matter or of a `>>` line with its colon, and the
    /// `---` fences.
    FrontMatterKey,
    FrontMatterValue,
    Comment,
}

/// A part of the text, in bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Highlight {
    pub range: Range<usize>,
    pub kind: HighlightKind,
}

/// The parts of `text` that mean something, in order and never overlapping.
/// Plain step text has none. A part can run over a line's end.
pub fn highlight(text: &str, document: DocumentKind, extensions: Extensions) -> Vec<Highlight> {
    let front_matter = FrontMatter::find(text);
    let body_start = front_matter.as_ref().map_or(0, |f| f.end);
    let comments = comments(text, body_start);

    let mut parts = Parts {
        text,
        comments: &comments,
        found: Vec::new(),
    };
    if let Some(front_matter) = &front_matter {
        parts.front_matter(front_matter);
    }

    // Where the last event ended: a section with no name has no place of its own.
    let mut last = body_start;
    let mut starts_step = false;
    for event in PullParser::new(text, extensions) {
        let is_first_in_step = std::mem::take(&mut starts_step);
        match event {
            Event::Start(BlockKind::Step) => starts_step = true,
            Event::Ingredient(i) => {
                last = i.span().end();
                let note = i.note.as_ref().map(|n| n.span());
                parts.component(
                    HighlightKind::Ingredient,
                    i.span(),
                    i.quantity.as_ref(),
                    note,
                );
            }
            Event::Cookware(c) => {
                last = c.span().end();
                let note = c.note.as_ref().map(|n| n.span());
                parts.component(HighlightKind::Cookware, c.span(), c.quantity.as_ref(), note);
            }
            Event::Timer(t) => {
                last = t.span().end();
                parts.component(HighlightKind::Timer, t.span(), t.quantity.as_ref(), None);
            }
            Event::Text(t) => {
                last = last.max(t.span().end());
                if is_first_in_step && document == DocumentKind::Menu {
                    if let Some(meal) = meal_name(text, t.span().range()) {
                        parts.add(meal, HighlightKind::Meal);
                    }
                }
            }
            Event::Section { name } => {
                let line = match name {
                    Some(name) => Some(line_at(text, name.span().start())),
                    None => nameless_section(text, last),
                };
                if let Some(line) = line {
                    last = line.end;
                    parts.add(line, HighlightKind::Section);
                }
            }
            Event::Metadata { key, value } => {
                let line = line_at(text, key.span().start());
                last = line.end;
                let end = key.span().end();
                let colon = text[end..line.end].find(':').map_or(0, |at| at + 1);
                parts.add(line.start..end + colon, HighlightKind::FrontMatterKey);
                parts.add(value.span().range(), HighlightKind::FrontMatterValue);
            }
            _ => {}
        }
    }

    let mut found = parts.found;
    found.extend(comments.iter().map(|c| Highlight {
        range: c.range.clone(),
        kind: HighlightKind::Comment,
    }));
    found.sort_by_key(|h| h.range.start);
    found
}

/// Whether the byte `offset` is in the front matter or in a comment, where
/// `@`, `#` and `~` are only characters.
pub fn is_plain(text: &str, offset: usize) -> bool {
    let front_matter = FrontMatter::find(text);
    if let Some(f) = &front_matter {
        if f.opening.start <= offset && offset <= f.closing.end {
            return true;
        }
    }
    comments(text, front_matter.map_or(0, |f| f.end))
        .iter()
        .any(|c| {
            let inside = c.range.start < offset && offset < c.range.end;
            inside || (c.goes_on && offset == c.range.end)
        })
}

struct FrontMatter {
    opening: Range<usize>,
    yaml: Range<usize>,
    closing: Range<usize>,
    /// Where the recipe starts.
    end: usize,
}

impl FrontMatter {
    fn find(text: &str) -> Option<Self> {
        let first = PullParser::new(text, Extensions::empty()).next()?;
        let Event::YAMLFrontMatter(yaml) = first else {
            return None;
        };
        let yaml = yaml.span().range();
        let opening = text[..yaml.start].rfind("---")?;
        let closing = line_at(text, yaml.end);
        let end = text[closing.end..]
            .find('\n')
            .map_or(text.len(), |i| closing.end + i + 1);
        Some(Self {
            opening: opening..opening + 3,
            yaml,
            closing,
            end,
        })
    }
}

struct Comment {
    range: Range<usize>,
    /// What is typed at its end is still the comment: a line comment, or a
    /// block comment that is not closed.
    goes_on: bool,
}

/// The comments from the byte `from` on: `--` to the line's end and `[- -]`,
/// anywhere but after a `\`, as the parser's lexer reads them.
fn comments(text: &str, from: usize) -> Vec<Comment> {
    let mut found = Vec::new();
    let mut at = from;
    while let Some(c) = text[at..].chars().next() {
        let rest = &text[at..];
        if c == '\\' {
            at += 1 + rest[1..].chars().next().map_or(0, char::len_utf8);
        } else if rest.starts_with("--") {
            let line = rest.split('\n').next().unwrap_or(rest);
            found.push(Comment {
                range: at..at + line.trim_end_matches('\r').len(),
                goes_on: true,
            });
            at += line.len();
        } else if let Some(inside) = rest.strip_prefix("[-") {
            let close = inside.find("-]").map(|i| 2 + i + 2);
            let end = at + close.unwrap_or(rest.len());
            found.push(Comment {
                range: at..end,
                goes_on: close.is_none(),
            });
            at = end;
        } else {
            at += c.len_utf8();
        }
    }
    found
}

/// The line holding `offset`, without the white space around it.
fn line_at(text: &str, offset: usize) -> Range<usize> {
    let start = text[..offset].rfind('\n').map_or(0, |i| i + 1);
    let end = text[offset..].find('\n').map_or(text.len(), |i| offset + i);
    trimmed(text, start..end)
}

fn trimmed(text: &str, range: Range<usize>) -> Range<usize> {
    let part = &text[range.clone()];
    let start = range.start + (part.len() - part.trim_start().len());
    start..start + part.trim().len()
}

/// The first line from `from` on that starts with `=`.
fn nameless_section(text: &str, from: usize) -> Option<Range<usize>> {
    let mut at = from;
    while at < text.len() {
        let line = line_at(text, at);
        if text[line.clone()].starts_with('=') {
            return Some(line);
        }
        at = text[at..].find('\n').map_or(text.len(), |i| at + i + 1);
    }
    None
}

/// The meal's name a step's first text starts with, by the rule the Cook apps
/// read a plan with: letters and spaces up to a colon, with hyphens and
/// apostrophes only between letters. So "Petit-déjeuner:" is one, and
/// "On day 2:" and "- Breakfast:" are not.
fn meal_name(text: &str, step_text: Range<usize>) -> Option<Range<usize>> {
    let colon = step_text.start + text[step_text.clone()].find(':')?;
    let name = trimmed(text, step_text.start..colon);
    let is_name = !name.is_empty()
        && text[name.clone()]
            .split(' ')
            .filter(|word| !word.is_empty())
            .flat_map(|word| word.split(['-', '\u{2010}', '\u{2011}', '\'', '\u{2019}']))
            .all(|part| {
                part.starts_with(char::is_alphabetic)
                    && part
                        .chars()
                        .all(|c| c.is_alphabetic() || is_combining_mark(c))
            });
    is_name.then_some(name.start..colon + 1)
}

struct Parts<'a> {
    text: &'a str,
    comments: &'a [Comment],
    found: Vec<Highlight>,
}

impl Parts<'_> {
    /// Adds what of `range` is not a comment.
    fn add(&mut self, range: Range<usize>, kind: HighlightKind) {
        let mut start = range.start;
        for comment in self.comments {
            if comment.range.end <= start {
                continue;
            }
            if comment.range.start >= range.end {
                break;
            }
            self.push(start..comment.range.start, kind);
            start = comment.range.end;
        }
        self.push(start..range.end, kind);
    }

    fn push(&mut self, range: Range<usize>, kind: HighlightKind) {
        if range.start >= range.end {
            return;
        }
        let range = trimmed(self.text, range);
        if !range.is_empty() {
            self.found.push(Highlight { range, kind });
        }
    }

    /// The whole component in its own kind, but for its amount, unit and note.
    fn component(
        &mut self,
        kind: HighlightKind,
        span: Span,
        quantity: Option<&Located<Quantity>>,
        note: Option<Span>,
    ) {
        let amount = quantity.map(|q| q.value.span());
        let unit = quantity.and_then(|q| q.unit.as_ref()).map(|u| u.span());
        let details = [
            (amount, HighlightKind::Amount),
            (unit, HighlightKind::Unit),
            (note, HighlightKind::Note),
        ];
        let mut start = span.start();
        for (detail, detail_kind) in details {
            let Some(detail) = detail.map(|d| d.range()) else {
                continue;
            };
            if detail.is_empty() || detail.start < start || detail.end > span.end() {
                continue;
            }
            self.add(start..detail.start, kind);
            self.add(detail.clone(), detail_kind);
            start = detail.end;
        }
        self.add(start..span.end(), kind);
    }

    /// The fences, and each line as `key: value`, a list's item or a comment.
    fn front_matter(&mut self, front_matter: &FrontMatter) {
        self.push(front_matter.opening.clone(), HighlightKind::FrontMatterKey);
        let mut at = front_matter.yaml.start;
        for line in self.text[front_matter.yaml.clone()].split_inclusive('\n') {
            let range = trimmed(self.text, at..at + line.len());
            at += line.len();
            let content = &self.text[range.clone()];
            if content.starts_with('#') {
                self.push(range, HighlightKind::Comment);
                continue;
            }
            // A colon in a value, as in a link, has no space after it.
            let colon = content
                .find(": ")
                .or_else(|| content.ends_with(':').then(|| content.len() - 1));
            match colon {
                Some(colon) => {
                    let value = range.start + colon + 1;
                    self.push(range.start..value, HighlightKind::FrontMatterKey);
                    self.push(value..range.end, HighlightKind::FrontMatterValue);
                }
                None => self.push(range, HighlightKind::FrontMatterValue),
            }
        }
        self.push(front_matter.closing.clone(), HighlightKind::FrontMatterKey);
    }
}

#[cfg(test)]
mod tests {
    use super::HighlightKind::*;
    use super::*;

    fn parts(text: &str) -> Vec<(&str, HighlightKind)> {
        parts_of(text, DocumentKind::Recipe, Extensions::all())
    }

    fn parts_of(
        text: &str,
        document: DocumentKind,
        extensions: Extensions,
    ) -> Vec<(&str, HighlightKind)> {
        highlight(text, document, extensions)
            .into_iter()
            .map(|h| (&text[h.range], h.kind))
            .collect()
    }

    #[test]
    fn a_component_is_split_into_its_parts() {
        assert_eq!(
            parts("Add @sea salt{5%g}(fine) now"),
            [
                ("@sea salt{", Ingredient),
                ("5", Amount),
                ("%", Ingredient),
                ("g", Unit),
                ("}(", Ingredient),
                ("fine", Note),
                (")", Ingredient),
            ]
        );
        assert_eq!(
            parts("#pan and ~rest{2-3%minutes}"),
            [
                ("#pan", Cookware),
                ("~rest{", Timer),
                ("2-3", Amount),
                ("%", Timer),
                ("minutes", Unit),
                ("}", Timer),
            ]
        );
    }

    #[test]
    fn a_section_is_its_whole_line() {
        for line in ["==Monday (2026-12-28)==", "= Dough", "== Dough", "==", "="] {
            let text = format!("Mix.\n\n{line}\n\nBake.\n");
            assert_eq!(parts(&text), [(line, Section)], "{line}");
        }
        assert_eq!(
            parts("== Dough == -- soft\n"),
            [("== Dough ==", Section), ("-- soft", Comment)]
        );
    }

    #[test]
    fn comments_follow_the_parser() {
        assert_eq!(parts("Mix -- not @salt\n"), [("-- not @salt", Comment)]);
        assert_eq!(parts("Mix -- so\r\nBake"), [("-- so", Comment)]);
        assert_eq!(
            parts("Mix [- a\n@b -] @c"),
            [("[- a\n@b -]", Comment), ("@c", Ingredient)]
        );
        // Escaped, so it is text and the ingredient counts.
        assert_eq!(parts("Mix \\-- @salt"), [("@salt", Ingredient)]);
    }

    #[test]
    fn a_comment_inside_a_component_stays_a_comment() {
        let found = parts("@salt{5[- or 6 -]%g}");
        assert!(found.contains(&("[- or 6 -]", Comment)), "{found:?}");
        assert!(found.contains(&("5", Amount)), "{found:?}");
        assert!(found.contains(&("g", Unit)), "{found:?}");
    }

    #[test]
    fn front_matter_has_keys_and_values() {
        assert_eq!(
            parts(
                "---\ntitle: Week @home\n# mine\ntags:\n  - quick\nsource: https://a.b\n---\n@salt"
            ),
            [
                ("---", FrontMatterKey),
                ("title:", FrontMatterKey),
                ("Week @home", FrontMatterValue),
                ("# mine", Comment),
                ("tags:", FrontMatterKey),
                ("- quick", FrontMatterValue),
                ("source:", FrontMatterKey),
                ("https://a.b", FrontMatterValue),
                ("---", FrontMatterKey),
                ("@salt", Ingredient),
            ]
        );
    }

    #[test]
    fn a_missing_brace_shows() {
        // As the parser reads it: up to the next brace, or the first word alone.
        assert_eq!(
            parts("Heat a #large pan{ for ~{5%min}")[0],
            ("#large pan{", Cookware)
        );
        assert_eq!(
            parts("Heat a #large pan{ for a while"),
            [("#large", Cookware)]
        );
    }

    #[test]
    fn old_metadata_lines_have_keys_and_values() {
        assert_eq!(
            parts(">> servings: 4\n"),
            [(">> servings:", FrontMatterKey), ("4", FrontMatterValue)]
        );
    }

    #[test]
    fn a_mistake_leaves_the_rest_coloured() {
        let found = parts("Add @{} then ~{} and @oil{1%tbsp}");
        assert!(found.contains(&("@oil{", Ingredient)), "{found:?}");
        assert!(found.contains(&("tbsp", Unit)), "{found:?}");
    }

    /// The same cases as the apps' own tests of the rule.
    #[test]
    fn meal_names() {
        for (text, name) in [
            ("Breakfast: \\\n- @egg{}", "Breakfast:"),
            ("Petit-déjeuner: \\\n- @egg{}", "Petit-déjeuner:"),
            ("Farmer’s lunch:", "Farmer’s lunch:"),
            ("Завтрак: @яйцо{}", "Завтрак:"),
        ] {
            let found = parts_of(text, DocumentKind::Menu, Extensions::empty());
            assert_eq!(found[0], (name, Meal), "{text}");
            assert!(!parts(text).contains(&(name, Meal)), "only in a meal plan");
        }
        for text in [
            "It is your first day.",
            "On day 2: do X",
            "- Breakfast: eggs",
            "Leftovers - from Monday: soup",
            ": eggs",
            "@egg{} Breakfast: x",
        ] {
            let found = parts_of(text, DocumentKind::Menu, Extensions::empty());
            assert!(!found.iter().any(|(_, k)| *k == Meal), "{text}: {found:?}");
        }
    }

    /// What the apps show: their parser has no extensions.
    #[test]
    fn a_meal_plan_as_the_apps_read_it() {
        let text = "---\ntitle: Week\n---\n\n==Monday (2026-12-28)==\n\n\
            Breakfast: \\\n-- a note\n- @./Mains/Risotto{2%servings}\n- @toast{}(dry)\n\nDinner:\n";
        assert_eq!(
            parts_of(text, DocumentKind::Menu, Extensions::empty()),
            [
                ("---", FrontMatterKey),
                ("title:", FrontMatterKey),
                ("Week", FrontMatterValue),
                ("---", FrontMatterKey),
                ("==Monday (2026-12-28)==", Section),
                ("Breakfast:", Meal),
                ("-- a note", Comment),
                ("@./Mains/Risotto{", Ingredient),
                ("2", Amount),
                ("%", Ingredient),
                ("servings", Unit),
                ("}", Ingredient),
                ("@toast{}(", Ingredient),
                ("dry", Note),
                (")", Ingredient),
                ("Dinner:", Meal),
            ]
        );
    }

    #[test]
    fn plain_places() {
        let text = "---\ntitle: a@b\n---\n@salt -- see @x\n[- @y -] @z";
        let plain = |part: &str| is_plain(text, text.find(part).unwrap() + part.len());
        assert!(plain("a@b"));
        assert!(plain("see @x"));
        assert!(plain("[- @y"));
        assert!(!plain("@salt"));
        assert!(!plain("[- @y -]"));
        assert!(!plain("@z"));
        assert!(is_plain("Mix [- @y", 9));
    }

    /// While a person types, the text is every beginning of what it will be.
    #[test]
    fn any_beginning_of_a_text_gives_sound_ranges() {
        let text = "---\ntitle: Щи 🍲\ntags:\n  - суп\n---\n\n==Понедельник (2026-12-28)==\n\nBreakfast: \\\n-- add\n\
            - @./Soups/Borschtsch{2%servings}\n- 🍅 @&(=1)томат|tomat{1 1/2%кг}(crème)\r\n\n> Note *x*\n\n\
            ==\n[- a\nb -] #pot{} ~{5–6%min} \\@ \\-- @{} @salt{%g} ~{}\n>> key: value\n= End";
        for (end, _) in text.char_indices().chain([(text.len(), ' ')]) {
            let start = &text[..end];
            for extensions in [Extensions::all(), Extensions::empty()] {
                let mut last = 0;
                for h in highlight(start, DocumentKind::Menu, extensions) {
                    assert!(
                        h.range.start >= last && !h.range.is_empty(),
                        "{start:?} {h:?}"
                    );
                    assert!(start.get(h.range.clone()).is_some(), "{start:?} {h:?}");
                    last = h.range.end;
                }
            }
            is_plain(start, end);
        }
    }
}
