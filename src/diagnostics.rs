use cooklang::error::{Severity, SourceDiag};
use tower_lsp::lsp_types::{Diagnostic, DiagnosticSeverity};

use crate::document::Document;
use crate::utils::position::span_to_range;

pub fn get_diagnostics(doc: &Document) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();

    // Always use document-level errors/warnings (available even when parse fails)
    for error in &doc.parse_errors {
        if let Some(diag) = convert_source_diag(error, &doc.line_index) {
            diagnostics.push(diag);
        }
    }

    for warning in &doc.parse_warnings {
        if let Some(diag) = convert_source_diag(warning, &doc.line_index) {
            diagnostics.push(diag);
        }
    }

    // If no parse result and no specific errors, show a generic message
    if doc.parse_result.is_none() && diagnostics.is_empty() {
        diagnostics.push(Diagnostic {
            range: tower_lsp::lsp_types::Range::default(),
            severity: Some(DiagnosticSeverity::ERROR),
            source: Some("cooklang".into()),
            message: "Failed to parse recipe".into(),
            ..Default::default()
        });
    }

    diagnostics
}

fn convert_source_diag(
    diag: &SourceDiag,
    line_index: &crate::utils::line_index::LineIndex,
) -> Option<Diagnostic> {
    // Get the primary span from the first label
    let range = diag
        .labels
        .first()
        .map(|(span, _)| span_to_range(span.start(), span.end(), line_index))
        .unwrap_or_default();

    let severity = match diag.severity {
        Severity::Error => DiagnosticSeverity::ERROR,
        Severity::Warning => DiagnosticSeverity::WARNING,
    };

    Some(Diagnostic {
        range,
        severity: Some(severity),
        source: Some("cooklang".into()),
        message: diag.message.to_string(),
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tower_lsp::lsp_types::Url;

    #[test]
    fn columns_count_utf16_after_non_ascii_text() {
        let text = "Жарить @{}\n";
        let uri = Url::parse("file:///test.cook").unwrap();
        let doc = Document::new(uri, 1, text.to_string());
        let columns: Vec<_> = get_diagnostics(&doc)
            .iter()
            .map(|d| (d.range.start.character, d.range.end.character))
            .collect();
        assert!(!columns.is_empty());
        for (start, end) in columns {
            // "@{}" is columns 7 to 10; in bytes it would be 13 to 16.
            assert!((7..=10).contains(&start), "start {start}");
            assert!((7..=10).contains(&end), "end {end}");
        }
    }
}
