use tower_lsp::lsp_types::{
    SemanticToken, SemanticTokenModifier, SemanticTokenType, SemanticTokensFullOptions,
    SemanticTokensLegend, SemanticTokensOptions, SemanticTokensServerCapabilities,
};

use cooklang::Extensions;

use crate::document::Document;
use crate::highlight::{highlight, Highlight, HighlightKind};

// Token type indices
const TOKEN_INGREDIENT: u32 = 0;
const TOKEN_COOKWARE: u32 = 1;
const TOKEN_TIMER: u32 = 2;
const TOKEN_QUANTITY: u32 = 3;
const TOKEN_UNIT: u32 = 4;
const TOKEN_COMMENT: u32 = 5;
const TOKEN_METADATA_KEY: u32 = 6;
const TOKEN_METADATA_VALUE: u32 = 7;
const TOKEN_SECTION: u32 = 8;

pub const TOKEN_TYPES: &[SemanticTokenType] = &[
    SemanticTokenType::VARIABLE,  // 0: Ingredients (@)
    SemanticTokenType::CLASS,     // 1: Cookware (#)
    SemanticTokenType::FUNCTION,  // 2: Timers (~)
    SemanticTokenType::NUMBER,    // 3: Quantities
    SemanticTokenType::STRING,    // 4: Units
    SemanticTokenType::COMMENT,   // 5: Comments
    SemanticTokenType::KEYWORD,   // 6: Metadata keys
    SemanticTokenType::PROPERTY,  // 7: Metadata values
    SemanticTokenType::NAMESPACE, // 8: Sections
];

pub const TOKEN_MODIFIERS: &[SemanticTokenModifier] = &[];

pub fn legend() -> SemanticTokensLegend {
    SemanticTokensLegend {
        token_types: TOKEN_TYPES.to_vec(),
        token_modifiers: TOKEN_MODIFIERS.to_vec(),
    }
}

pub fn capabilities() -> SemanticTokensServerCapabilities {
    SemanticTokensServerCapabilities::SemanticTokensOptions(SemanticTokensOptions {
        legend: legend(),
        full: Some(SemanticTokensFullOptions::Bool(true)),
        range: Some(false),
        work_done_progress_options: Default::default(),
    })
}

struct TokenBuilder {
    tokens: Vec<SemanticToken>,
    prev_line: u32,
    prev_start: u32,
}

impl TokenBuilder {
    fn new() -> Self {
        Self {
            tokens: Vec::new(),
            prev_line: 0,
            prev_start: 0,
        }
    }

    fn push(&mut self, line: u32, start: u32, length: u32, token_type: u32) {
        if length == 0 {
            return;
        }

        let delta_line = line - self.prev_line;
        let delta_start = if delta_line == 0 {
            start.saturating_sub(self.prev_start)
        } else {
            start
        };

        self.tokens.push(SemanticToken {
            delta_line,
            delta_start,
            length,
            token_type,
            token_modifiers_bitset: 0,
        });

        self.prev_line = line;
        self.prev_start = start;
    }

    fn build(self) -> Vec<SemanticToken> {
        self.tokens
    }
}

fn token_type(kind: HighlightKind) -> u32 {
    match kind {
        HighlightKind::Ingredient => TOKEN_INGREDIENT,
        HighlightKind::Cookware => TOKEN_COOKWARE,
        HighlightKind::Timer => TOKEN_TIMER,
        HighlightKind::Amount => TOKEN_QUANTITY,
        HighlightKind::Unit => TOKEN_UNIT,
        HighlightKind::Note | HighlightKind::Comment => TOKEN_COMMENT,
        HighlightKind::Section | HighlightKind::Meal => TOKEN_SECTION,
        HighlightKind::FrontMatterKey => TOKEN_METADATA_KEY,
        HighlightKind::FrontMatterValue => TOKEN_METADATA_VALUE,
    }
}

pub fn get_semantic_tokens(doc: &Document) -> Vec<SemanticToken> {
    let mut builder = TokenBuilder::new();
    for Highlight { range, kind } in highlight(&doc.content, doc.kind(), Extensions::all()) {
        // A token may not run over a line's end.
        let mut start = range.start;
        for part in doc.content[range].split_inclusive('\n') {
            let end = start + part.trim_end_matches(['\r', '\n']).len();
            let (line, column) = doc.line_index.line_utf16_col(start as u32);
            let length = doc.line_index.utf16_len(start, end);
            builder.push(line, column, length, token_type(kind));
            start += part.len();
        }
    }
    builder.build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Document;
    use tower_lsp::lsp_types::Url;

    fn tokens(content: &str) -> Vec<SemanticToken> {
        let doc = Document::new(
            Url::parse("file:///test.cook").unwrap(),
            1,
            content.to_string(),
        );
        get_semantic_tokens(&doc)
    }

    /// Each token as its text and type, read back the way an editor does.
    fn read(content: &str) -> Vec<(String, u32)> {
        let lines: Vec<Vec<u16>> = content
            .split('\n')
            .map(|l| l.encode_utf16().collect())
            .collect();
        let (mut line, mut start) = (0, 0);
        tokens(content)
            .iter()
            .map(|t| {
                if t.delta_line > 0 {
                    start = 0;
                }
                line += t.delta_line as usize;
                start += t.delta_start as usize;
                let text = &lines[line][start..start + t.length as usize];
                (String::from_utf16(text).unwrap(), t.token_type)
            })
            .collect()
    }

    fn own(tokens: &[(&str, u32)]) -> Vec<(String, u32)> {
        tokens.iter().map(|(s, t)| (s.to_string(), *t)).collect()
    }

    #[test]
    fn multi_word_ingredient_is_highlighted_to_its_end() {
        // Regression for cooklang/CookVSCode#10: the highlight must span the
        // whole `@heavy whipping cream{1%cup}`, not stop at `@heavy`.
        assert_eq!(
            read("Chill @heavy whipping cream{1%cup}."),
            own(&[
                ("@heavy whipping cream{", TOKEN_INGREDIENT),
                ("1", TOKEN_QUANTITY),
                ("%", TOKEN_INGREDIENT),
                ("cup", TOKEN_UNIT),
                ("}", TOKEN_INGREDIENT),
            ])
        );
    }

    #[test]
    fn lookahead_stops_at_next_marker() {
        // `@multi` is single-word; the `{}` belongs to `#tool`.
        assert_eq!(
            read("@multi word #tool{} end."),
            own(&[("@multi", TOKEN_INGREDIENT), ("#tool{}", TOKEN_COOKWARE)])
        );
    }

    #[test]
    fn tokens_start_at_the_marker_after_non_ascii_text() {
        assert_eq!(
            read("- 🍅 @toast{}"),
            own(&[("@toast{}", TOKEN_INGREDIENT)])
        );
        assert_eq!(read("Жарить @лук{}"), own(&[("@лук{}", TOKEN_INGREDIENT)]));
        assert_eq!(read("Crème, @sel{}"), own(&[("@sel{}", TOKEN_INGREDIENT)]));
    }

    #[test]
    fn a_section_is_one_token() {
        assert_eq!(
            read("==Monday (2026-12-28)==\n"),
            own(&[("==Monday (2026-12-28)==", TOKEN_SECTION)])
        );
    }

    #[test]
    fn a_comment_over_lines_has_a_token_on_each() {
        assert_eq!(
            read("Mix [- one\r\n\r\n  two -] @salt"),
            own(&[
                ("[- one", TOKEN_COMMENT),
                ("  two -]", TOKEN_COMMENT),
                ("@salt", TOKEN_INGREDIENT),
            ])
        );
    }

    #[test]
    fn front_matter_is_highlighted() {
        assert_eq!(
            read("---\ntitle: Щи\n---\n"),
            own(&[
                ("---", TOKEN_METADATA_KEY),
                ("title:", TOKEN_METADATA_KEY),
                ("Щи", TOKEN_METADATA_VALUE),
                ("---", TOKEN_METADATA_KEY),
            ])
        );
    }
}
