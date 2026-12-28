use cooklang::error::SourceDiag;
use cooklang::{Converter, CooklangParser, Extensions, Recipe};
use tower_lsp::lsp_types::Url;

use crate::utils::line_index::LineIndex;
use crate::DocumentKind;

/// Represents a parsed Cooklang document
#[derive(Debug)]
pub struct Document {
    pub uri: Url,
    pub version: i32,
    pub content: String,
    pub line_index: LineIndex,
    pub parse_result: Option<ParseResult>,
    /// Errors from parsing, stored even if parse completely failed
    pub parse_errors: Vec<SourceDiag>,
    /// Warnings from parsing
    pub parse_warnings: Vec<SourceDiag>,
}

#[derive(Debug, Clone)]
pub struct ParseResult {
    pub recipe: Recipe,
}

/// A parser that knows no units.
///
/// `ADVANCED_UNITS` checks units against the converter's table. Ours is empty
/// (see `bundled_units` in Cargo.toml), so with it every timer unit would be
/// an error. The empty converter is explicit because `Converter::default()`
/// has units whenever another crate in the build enables `bundled_units`.
fn parser() -> CooklangParser {
    CooklangParser::new(
        Extensions::all() - Extensions::ADVANCED_UNITS,
        Converter::empty(),
    )
}

impl Document {
    pub fn new(uri: Url, version: i32, content: String) -> Self {
        let line_index = LineIndex::new(&content);
        let mut doc = Self {
            uri,
            version,
            content,
            line_index,
            parse_result: None,
            parse_errors: Vec::new(),
            parse_warnings: Vec::new(),
        };
        doc.reparse();
        doc
    }

    pub fn kind(&self) -> DocumentKind {
        if self.uri.path().ends_with(".menu") {
            DocumentKind::Menu
        } else {
            DocumentKind::Recipe
        }
    }

    pub fn update(&mut self, version: i32, content: String) {
        self.version = version;
        self.content = content;
        self.line_index = LineIndex::new(&self.content);
        self.reparse();
    }

    fn reparse(&mut self) {
        let result = parser().parse(&self.content);

        // Get errors and warnings from the report
        let report = result.report();
        self.parse_errors = report.errors().cloned().collect();
        self.parse_warnings = report.warnings().cloned().collect();

        // Get the recipe output if available
        self.parse_result = result
            .output()
            .cloned()
            .map(|recipe| ParseResult { recipe });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problems(content: &str) -> Vec<String> {
        let uri = Url::parse("file:///recipe.cook").unwrap();
        let doc = Document::new(uri, 1, content.to_string());
        doc.parse_errors
            .iter()
            .chain(&doc.parse_warnings)
            .map(|diag| diag.message.to_string())
            .collect()
    }

    #[test]
    fn timer_units_are_not_reported_as_unknown() {
        for unit in ["minutes", "min", "hours", "seconds", "days", "heures"] {
            let content = format!("Bake for ~{{20%{unit}}}.\n");
            assert_eq!(problems(&content), Vec::<String>::new(), "{unit}");
        }
        assert_eq!(
            problems("Boil @pasta{1%kg} for ~pasta{8-10%minutes}.\n"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn real_mistakes_are_still_reported() {
        assert!(!problems("Rest for ~{}.\n").is_empty());
        assert!(!problems("Add @salt{1%}.\n").is_empty());
    }
}
