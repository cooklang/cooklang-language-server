use tower_lsp::lsp_types::{Hover, HoverContents, HoverParams, MarkupContent, MarkupKind};

use crate::document::Document;
use crate::utils::components::{component_at, scan_components, ComponentKind};
use crate::utils::position::position_to_offset;

pub fn get_hover(doc: &Document, params: &HoverParams) -> Option<Hover> {
    let offset = position_to_offset(
        params.text_document_position_params.position,
        &doc.line_index,
    );

    let content = &doc.content;
    let parse_result = doc.parse_result.as_ref()?;

    // Find what element is at the cursor position
    // Look backwards and forwards to find the element boundaries
    let (element_type, element_text) = find_element_at_offset(content, offset)?;

    let hover_text = match element_type {
        ElementType::Ingredient(index) => {
            let ingredient = parse_result.recipe.ingredients.get(index)?;
            format_ingredient_hover(ingredient, &element_text)
        }
        ElementType::Cookware => {
            let name = extract_name(&element_text);
            for cookware in &parse_result.recipe.cookware {
                if cookware.name.eq_ignore_ascii_case(&name) {
                    return Some(create_hover(format_cookware_hover(cookware)));
                }
            }
            format!("**Cookware:** {}", name)
        }
        ElementType::Timer => {
            // Find matching timer by name or duration
            let name = extract_name(&element_text);
            for timer in &parse_result.recipe.timers {
                let timer_name = timer.name.as_deref().unwrap_or("");
                if timer_name.eq_ignore_ascii_case(&name) || name.is_empty() {
                    return Some(create_hover(format_timer_hover(timer)));
                }
            }
            format!(
                "**Timer:** {}",
                if name.is_empty() { "unnamed" } else { &name }
            )
        }
        ElementType::Section => {
            format!("**Section:** {}", element_text.trim_matches('=').trim())
        }
        ElementType::Metadata => {
            format!(
                "**Metadata:** {}",
                element_text.trim_start_matches('>').trim()
            )
        }
        ElementType::Comment => "**Comment**".to_string(),
    };

    Some(create_hover(hover_text))
}

#[derive(Debug)]
enum ElementType {
    Ingredient(usize),
    Cookware,
    Timer,
    Section,
    Metadata,
    Comment,
}

fn find_element_at_offset(content: &str, offset: usize) -> Option<(ElementType, String)> {
    let len = content.len();

    if offset >= len {
        return None;
    }

    // Find line boundaries (these operations are UTF-8 safe)
    let line_start = content[..offset].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let line_end = content[offset..]
        .find('\n')
        .map(|i| offset + i)
        .unwrap_or(len);
    let line = &content[line_start..line_end];

    // Check if we're on a special line first
    if line.starts_with("--") {
        return Some((ElementType::Comment, line.to_string()));
    }
    if line.starts_with(">>") {
        return Some((ElementType::Metadata, line.to_string()));
    }
    if line.starts_with('=') && line.ends_with('=') && line.len() > 1 {
        return Some((ElementType::Section, line.to_string()));
    }

    // Otherwise, ask the parser which component (if any) is under the cursor.
    let components = scan_components(content);
    let component = component_at(&components, offset)?;
    let elem_type = match component.kind {
        ComponentKind::Ingredient => {
            // Analysis keeps source order but strips directories from recipe names.
            let index = components
                .iter()
                .take_while(|c| c.span.start() < component.span.start())
                .filter(|c| c.kind == ComponentKind::Ingredient)
                .count();
            ElementType::Ingredient(index)
        }
        ComponentKind::Cookware => ElementType::Cookware,
        ComponentKind::Timer => ElementType::Timer,
    };
    Some((elem_type, component.name.clone()))
}

fn extract_name(element: &str) -> String {
    // Remove @ # ~ prefix and extract name before {
    let s = element.trim_start_matches(['@', '#', '~']);
    s.split('{').next().unwrap_or(s).trim().to_string()
}

fn create_hover(text: String) -> Hover {
    Hover {
        contents: HoverContents::Markup(MarkupContent {
            kind: MarkupKind::Markdown,
            value: text,
        }),
        range: None,
    }
}

fn format_ingredient_hover(ingredient: &cooklang::model::Ingredient, name: &str) -> String {
    let mut parts = Vec::new();

    let label = if ingredient.reference.is_some() || ingredient.modifiers().is_recipe() {
        "Recipe"
    } else {
        "Ingredient"
    };
    parts.push(format!("**{label}:** {name}"));

    if let Some(ref quantity) = ingredient.quantity {
        parts.push(format!("**Quantity:** {}", quantity));
    }

    if let Some(ref note) = ingredient.note {
        parts.push(format!("**Note:** {}", note));
    }

    parts.join("\n\n")
}

fn format_cookware_hover(cookware: &cooklang::model::Cookware) -> String {
    let mut parts = Vec::new();

    parts.push(format!("**Cookware:** {}", cookware.name));

    if let Some(ref quantity) = cookware.quantity {
        parts.push(format!("**Quantity:** {}", quantity));
    }

    if let Some(ref note) = cookware.note {
        parts.push(format!("**Note:** {}", note));
    }

    parts.join("\n\n")
}

fn format_timer_hover(timer: &cooklang::model::Timer) -> String {
    let mut parts = Vec::new();

    if let Some(ref name) = timer.name {
        parts.push(format!("**Timer:** {}", name));
    } else {
        parts.push("**Timer**".to_string());
    }

    if let Some(ref quantity) = timer.quantity {
        parts.push(format!("**Duration:** {}", quantity));
    }

    parts.join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Document;
    use tower_lsp::lsp_types::{Position, TextDocumentIdentifier, TextDocumentPositionParams, Url};

    fn hover_at(content: &str, cursor: usize) -> String {
        hover_in("file:///test.cook", content, cursor)
    }

    fn hover_in(uri: &str, content: &str, cursor: usize) -> String {
        let doc = Document::new(Url::parse(uri).unwrap(), 1, content.to_string());
        let line_index = &doc.line_index;
        let (line, character) = line_index.line_col(cursor as u32);
        let params = HoverParams {
            text_document_position_params: TextDocumentPositionParams {
                text_document: TextDocumentIdentifier {
                    uri: doc.uri.clone(),
                },
                position: Position { line, character },
            },
            work_done_progress_params: Default::default(),
        };
        match get_hover(&doc, &params).unwrap().contents {
            HoverContents::Markup(m) => m.value,
            _ => panic!("expected markup hover"),
        }
    }

    #[test]
    fn hover_recipe_reference_in_menu_and_cook() {
        for uri in ["file:///week.menu", "file:///test.cook"] {
            assert_eq!(
                hover_in(uri, "@./mains/red soup{}", 4),
                "**Recipe:** ./mains/red soup",
                "{uri}"
            );
        }
    }

    #[test]
    fn hover_distinguishes_references_from_same_named_ingredients() {
        let content = "@stock{1%cup} in #pot{} with @@stock{2%cup} and @./stock{3%cup}";
        assert_eq!(
            hover_at(content, content.find("@@").unwrap()),
            "**Recipe:** stock\n\n**Quantity:** 2 cup"
        );
        assert_eq!(
            hover_at(content, content.find("@./").unwrap()),
            "**Recipe:** ./stock\n\n**Quantity:** 3 cup"
        );
    }

    #[test]
    fn hover_preserves_quantity_and_note() {
        assert_eq!(
            hover_at("@salt{1%tsp}(fine)", 2),
            "**Ingredient:** salt\n\n**Quantity:** 1 tsp\n\n**Note:** fine"
        );
        assert_eq!(
            hover_at("@../stock{2%cup}(warm)", 4),
            "**Recipe:** ../stock\n\n**Quantity:** 2 cup\n\n**Note:** warm"
        );
    }

    #[test]
    fn hover_multi_word_ingredient_shows_full_name_and_quantity() {
        // Regression for cooklang/CookVSCode#10: hovering anywhere on a
        // multi-word ingredient must report the whole name and quantity.
        let content = "Chill @heavy whipping cream{1%cup}.";
        let cursor = content.find("whipping").unwrap(); // cursor on the 2nd word
        let hover = hover_at(content, cursor);
        assert!(
            hover.contains("**Ingredient:** heavy whipping cream"),
            "got: {hover}"
        );
        assert!(hover.contains("**Quantity:** 1 cup"), "got: {hover}");
    }

    #[test]
    fn hover_ingredient_with_apostrophe_and_space() {
        let content = "Add @lady's fingers{20}.";
        let cursor = content.find("fingers").unwrap();
        let hover = hover_at(content, cursor);
        assert!(
            hover.contains("**Ingredient:** lady's fingers"),
            "got: {hover}"
        );
    }
}
