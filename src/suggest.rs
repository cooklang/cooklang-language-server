//! Names to offer while a person types an ingredient, cookware or a linked
//! recipe.
//!
//! Nothing here reads the disk: the app gives the library's recipes and the text
//! of `aisle.conf`, since only the app knows whether a file is missing or not
//! downloaded yet.

use std::collections::HashSet;
use std::ops::Range;

use cooklang::Extensions;
use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

use crate::aisle::AisleConfig;
use crate::components::{names_in, scan, ComponentKind};
use crate::highlight::is_plain;
use crate::DocumentKind;

/// The most suggestions given at once.
pub const LIMIT: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Enum))]
pub enum SuggestionKind {
    /// A name the text already uses.
    Ingredient,
    /// A product of `aisle.conf`.
    Product,
    Cookware,
    /// A recipe of the library, written as a link.
    Recipe,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub title: String,
    /// A recipe's folder, a product's aisle.
    pub detail: Option<String>,
    pub kind: SuggestionKind,
    /// What goes in the place of [`Suggestions::replace`].
    pub insert: String,
    /// Where the cursor goes, in bytes of `insert`: between the braces.
    pub cursor: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestions {
    /// The typed name, without its marker, in bytes of the text.
    pub replace: Range<usize>,
    /// Never empty, the best first.
    pub items: Vec<Suggestion>,
}

/// What can be suggested besides the names in the text.
#[derive(Debug, Default)]
pub struct Library {
    recipes: Vec<Recipe>,
    products: Vec<Product>,
}

#[derive(Debug)]
struct Recipe {
    /// From the library's top, without the extension.
    path: String,
    name: String,
    folder: String,
    folded_name: String,
    folded_folders: Vec<String>,
}

#[derive(Debug)]
struct Product {
    name: String,
    aisle: String,
    folded: String,
}

impl Library {
    /// `recipes` are files as paths from the library's top:
    /// `Mains/Risotto.cook`. `aisle_conf` is that file's text, if it was read.
    pub fn new(recipes: &[String], aisle_conf: Option<&str>) -> Self {
        let mut recipes: Vec<Recipe> = recipes.iter().map(|path| Recipe::new(path)).collect();
        recipes.sort_by(|a, b| (&a.folded_name, &a.path).cmp(&(&b.folded_name, &b.path)));
        let products = aisle_conf
            .and_then(AisleConfig::parse)
            .map(|config| config.ingredients)
            .unwrap_or_default()
            .into_iter()
            .map(|product| Product {
                folded: folded(&product.name),
                name: product.name,
                aisle: product.category,
            })
            .collect();
        Self { recipes, products }
    }
}

impl Recipe {
    fn new(file: &str) -> Self {
        let path = [".cook", ".menu"]
            .iter()
            .find_map(|extension| file.strip_suffix(extension))
            .unwrap_or(file);
        let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
        Self {
            folded_name: folded(name),
            folded_folders: folder
                .split('/')
                .filter(|f| !f.is_empty())
                .map(folded)
                .collect(),
            name: name.to_string(),
            folder: folder.to_string(),
            path: path.to_string(),
        }
    }

    /// How well it fits what was typed: a name, or `folder/name`.
    fn rank(&self, typed: &str) -> Option<u8> {
        let mut folders: Vec<&str> = typed.split('/').collect();
        let name = folders.pop().unwrap_or_default();
        let is_there = folders.len() <= self.folded_folders.len()
            && folders
                .iter()
                .zip(&self.folded_folders)
                .all(|(typed, folder)| folder.starts_with(typed));
        if !is_there {
            return None;
        }
        rank(&self.folded_name, name)
    }
}

/// The suggestions for the name being typed at the byte `cursor`, or `None`
/// where no name is typed or nothing fits.
pub fn suggest(
    text: &str,
    cursor: usize,
    document: DocumentKind,
    library: &Library,
) -> Option<Suggestions> {
    let cursor = text.floor_char_boundary(cursor);
    if is_plain(text, cursor) {
        return None;
    }
    let typed = Typed::at(text, cursor)?;
    let has_braces = text[typed.replace.end..].starts_with('{');
    let mut found = Found {
        marker: typed.marker,
        has_braces,
        seen: HashSet::new(),
        items: Vec::new(),
    };

    match typed.marker {
        '#' => {
            let names = names_in(
                text,
                Extensions::empty(),
                ComponentKind::Cookware,
                Some(cursor),
            );
            found.add_names(names, SuggestionKind::Cookware, &folded(typed.name));
        }
        _ if typed.name.starts_with('.') => {
            // `.` and `./` are the library's top. The apps look nowhere else, so
            // there is nothing for `../`.
            let path = typed.name[1..].strip_prefix('/');
            if path.is_none() && typed.name != "." {
                return None;
            }
            found.add_recipes(library, &folded(path.unwrap_or_default()));
        }
        _ => {
            let name = folded(typed.name);
            if document == DocumentKind::Menu {
                found.add_recipes(library, &name);
            }
            let names = names_in(
                text,
                Extensions::empty(),
                ComponentKind::Ingredient,
                Some(cursor),
            );
            found.add_names(names, SuggestionKind::Ingredient, &name);
            found.add_products(library, &name);
        }
    }

    (!found.items.is_empty()).then_some(Suggestions {
        replace: typed.replace,
        items: found.items,
    })
}

/// The name being typed.
struct Typed<'a> {
    marker: char,
    /// From the marker to the cursor.
    name: &'a str,
    replace: Range<usize>,
}

impl<'a> Typed<'a> {
    fn at(text: &'a str, cursor: usize) -> Option<Self> {
        let line_start = text[..cursor].rfind('\n').map_or(0, |i| i + 1);
        let line = &text[line_start..cursor];
        let at = line.rfind(['@', '#', '~', '{', '}', '(', ')', '%'])?;
        let marker = line[at..].chars().next().filter(|c| "@#".contains(*c))?;
        let before = &line[..at];
        // Escaped, or in the middle of a word as in an e-mail address.
        let slashes = before.len() - before.trim_end_matches('\\').len();
        if slashes % 2 == 1 || before.ends_with(|c: char| c.is_ascii_alphanumeric()) {
            return None;
        }
        let name = &line[at + 1..];
        if name.starts_with(char::is_whitespace) {
            return None;
        }

        // In the middle of a word an existing name is being changed, and all of
        // it goes. At a word's end what follows may be only the next words.
        let start = line_start + at;
        let is_in_word = text[cursor..].starts_with(char::is_alphanumeric);
        let end = scan(text, Extensions::empty())
            .iter()
            .find(|c| is_in_word && c.span.start() == start)
            .map_or(cursor, |c| c.name_span.end().max(cursor));
        Some(Self {
            marker,
            name,
            replace: start + 1..end,
        })
    }
}

struct Found {
    marker: char,
    has_braces: bool,
    seen: HashSet<String>,
    items: Vec<Suggestion>,
}

impl Found {
    fn add_names(&mut self, names: Vec<String>, kind: SuggestionKind, typed: &str) {
        let ranked = names
            .into_iter()
            .filter_map(|name| Some((rank(&folded(&name), typed)?, name)));
        for name in best_first(ranked) {
            self.add(name.clone(), None, kind, name);
        }
    }

    fn add_products(&mut self, library: &Library, typed: &str) {
        let ranked = library
            .products
            .iter()
            .filter_map(|product| Some((rank(&product.folded, typed)?, product)));
        for product in best_first(ranked) {
            self.add(
                product.name.clone(),
                Some(product.aisle.clone()),
                SuggestionKind::Product,
                product.name.clone(),
            );
        }
    }

    fn add_recipes(&mut self, library: &Library, typed: &str) {
        let ranked = library
            .recipes
            .iter()
            .filter_map(|recipe| Some((recipe.rank(typed)?, recipe)));
        for recipe in best_first(ranked) {
            self.add(
                recipe.name.clone(),
                (!recipe.folder.is_empty()).then(|| recipe.folder.clone()),
                SuggestionKind::Recipe,
                format!("./{}", recipe.path),
            );
        }
    }

    fn add(&mut self, title: String, detail: Option<String>, kind: SuggestionKind, name: String) {
        if self.items.len() >= LIMIT
            || !reads_back(self.marker, &name)
            || !self.seen.insert(name.to_lowercase())
        {
            return;
        }
        let cursor = name.len() + usize::from(!self.has_braces);
        let insert = if self.has_braces { name } else { name + "{}" };
        self.items.push(Suggestion {
            title,
            detail,
            kind,
            insert,
            cursor,
        });
    }
}

/// Whether the parser reads `name` as written: a file name may hold `{`, `--`
/// or another marker, and would become something else.
fn reads_back(marker: char, name: &str) -> bool {
    let text = format!("{marker}{name}{{}}");
    let components = scan(&text, Extensions::empty());
    components.len() == 1
        && components[0].name == name
        && components[0].span.range() == (0..text.len())
}

/// In the order of the ranks, and as they came within one.
fn best_first<T>(ranked: impl Iterator<Item = (u8, T)>) -> impl Iterator<Item = T> {
    let mut ranked: Vec<(u8, T)> = ranked.collect();
    ranked.sort_by_key(|(rank, _)| *rank);
    ranked.into_iter().map(|(_, item)| item)
}

/// 0 when `name` starts with `typed`, 1 when a word in it does. Both folded.
fn rank(name: &str, typed: &str) -> Option<u8> {
    if name.starts_with(typed) {
        return Some(0);
    }
    let mut after_letter = true;
    for (i, c) in name.char_indices() {
        let is_letter = c.is_alphanumeric();
        if is_letter && !after_letter && name[i..].starts_with(typed) {
            return Some(1);
        }
        after_letter = is_letter;
    }
    None
}

/// Lower case, without accents, and with the spellings a keyboard and a file
/// name differ in evened out.
fn folded(text: &str) -> String {
    let mut folded = String::with_capacity(text.len());
    for c in text.nfd().filter(|c| !is_combining_mark(*c)) {
        for c in c.to_lowercase() {
            match c {
                '’' | '‘' | 'ʼ' => folded.push('\''),
                'œ' => folded.push_str("oe"),
                'æ' => folded.push_str("ae"),
                'ß' => folded.push_str("ss"),
                'ø' => folded.push('o'),
                'ł' => folded.push('l'),
                c => folded.push(c),
            }
        }
    }
    folded
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library() -> Library {
        let recipes = [
            "Mains/Risotto.cook",
            "Desserts/Rice pudding.cook",
            "Soups/Crème Brûlée soup.cook",
            "Борщ.cook",
            "Odd/Half {1}.cook",
            "Odd/Rice -- draft.cook",
        ];
        Library::new(
            &recipes.map(String::from),
            Some("[produce]\nspring onion|green onion\nrice\n\n[dairy]\ncrème fraîche\n"),
        )
    }

    /// Each title with its detail, for the cursor at `|`.
    fn offered(text: &str, document: DocumentKind) -> Vec<String> {
        let cursor = text.find('|').expect("a cursor");
        let text = text.replacen('|', "", 1);
        suggest(&text, cursor, document, &library())
            .map(|s| s.items)
            .unwrap_or_default()
            .into_iter()
            .map(|i| match i.detail {
                Some(detail) => format!("{} · {}", i.title, detail),
                None => i.title,
            })
            .collect()
    }

    fn in_recipe(text: &str) -> Vec<String> {
        offered(text, DocumentKind::Recipe)
    }

    fn in_menu(text: &str) -> Vec<String> {
        offered(text, DocumentKind::Menu)
    }

    /// The text once the first suggestion is taken, with the cursor as `|`.
    fn accepted(text: &str, document: DocumentKind) -> String {
        let cursor = text.find('|').expect("a cursor");
        let mut text = text.replacen('|', "", 1);
        let found = suggest(&text, cursor, document, &library()).expect("suggestions");
        let mut insert = found.items[0].insert.clone();
        insert.insert(found.items[0].cursor, '|');
        text.replace_range(found.replace, &insert);
        text
    }

    const NOTHING: [&str; 0] = [];

    #[test]
    fn names_in_the_text_come_before_products() {
        assert_eq!(
            in_recipe("Boil @rice noodles{}. Add @ri|"),
            ["rice noodles", "rice · produce"]
        );
        assert_eq!(in_recipe("#rice cooker{} and @{} in #ri|"), ["rice cooker"]);
    }

    #[test]
    fn a_word_inside_a_name_fits_after_its_start() {
        assert_eq!(
            in_recipe("Add @on|"),
            ["spring onion · produce", "green onion · produce"]
        );
        assert_eq!(
            in_recipe("@red rice{} @ricotta{} @ri|"),
            ["ricotta", "red rice", "rice · produce"]
        );
        assert_eq!(in_recipe("Add @nion|"), NOTHING);
    }

    #[test]
    fn accents_and_case_do_not_matter() {
        assert_eq!(in_recipe("Add @CREME f|"), ["crème fraîche · dairy"]);
        assert_eq!(in_menu("- @brulee|"), ["Crème Brûlée soup · Soups"]);
        assert_eq!(in_menu("- @бор|"), ["Борщ"]);
    }

    #[test]
    fn a_meal_plan_offers_recipes_first() {
        assert_eq!(
            in_menu("- @ri|"),
            [
                "Rice pudding · Desserts",
                "Risotto · Mains",
                "rice · produce"
            ]
        );
        assert_eq!(in_recipe("Add @ris|"), NOTHING);
    }

    #[test]
    fn a_path_offers_recipes_in_either() {
        for offered in [in_recipe, in_menu] {
            assert_eq!(
                offered("@./ri|"),
                ["Rice pudding · Desserts", "Risotto · Mains"]
            );
            assert_eq!(offered("@./ma|"), NOTHING);
            assert_eq!(offered("@./ma/|"), ["Risotto · Mains"]);
            assert_eq!(offered("@./Mains/r|"), ["Risotto · Mains"]);
            assert_eq!(offered("@./|").len(), 4);
            assert_eq!(offered("@.|").len(), 4);
            assert_eq!(offered("@../|"), NOTHING);
        }
    }

    #[test]
    fn a_name_the_parser_would_not_read_back_is_not_offered() {
        assert_eq!(in_menu("- @half|"), NOTHING);
        assert!(!in_menu("- @|").iter().any(|t| t.contains("draft")));
    }

    #[test]
    fn a_bare_marker_offers_what_there_is() {
        assert_eq!(in_recipe("Add @|").len(), 4);
        assert_eq!(in_recipe("#pot{} #|"), ["pot"]);
        assert_eq!(in_recipe("Heat #|"), NOTHING);
    }

    #[test]
    fn nothing_where_no_name_is_typed() {
        for text in [
            "Add rice|",
            "Add @ rice|",
            "Add @rice{|",
            "Add @rice{5%g|}",
            "Add @rice{}|",
            "Add @rice and stir|",
            "Rest ~ri|",
            "Mail me@ri|",
            "Mail \\@ri|",
            "-- @ri|",
            "[- @ri|",
            "---\ntitle: @ri|\n---\n",
            "@\nri|",
        ] {
            assert_eq!(in_recipe(text), NOTHING, "{text}");
        }
    }

    #[test]
    fn accepting_leaves_the_cursor_between_the_braces() {
        use DocumentKind::*;
        assert_eq!(
            accepted("Add @spri| now", Recipe),
            "Add @spring onion{|} now"
        );
        assert_eq!(accepted("- @riso|", Menu), "- @./Mains/Risotto{|}");
        assert_eq!(accepted("- @./riso|", Menu), "- @./Mains/Risotto{|}");
        assert_eq!(accepted("Щи с @рис{} @ри|", Recipe), "Щи с @рис{} @рис{|}");
    }

    #[test]
    fn accepting_keeps_the_braces_that_are_there() {
        use DocumentKind::*;
        assert_eq!(
            accepted("Add @spri|{2} now", Recipe),
            "Add @spring onion|{2} now"
        );
        // The cursor went back into a name: all of it is replaced.
        assert_eq!(
            accepted("Add @gr|een things{2}", Recipe),
            "Add @green onion|{2}"
        );
        assert_eq!(
            accepted("Add @spr|in #pot{}", Recipe),
            "Add @spring onion{|} #pot{}"
        );
    }

    #[test]
    fn no_more_than_the_limit_and_each_once() {
        let recipes: Vec<String> = (0..50).map(|i| format!("Rice {i}.cook")).collect();
        let library = Library::new(&recipes, Some("[a]\nRice\n"));
        let text = "- @rice{} @Rice{} @ri";
        let found = suggest(text, text.len(), DocumentKind::Menu, &library).unwrap();
        assert_eq!(found.items.len(), LIMIT);
        let found = suggest(text, text.len(), DocumentKind::Recipe, &library).unwrap();
        assert_eq!(found.items.len(), 1);
    }

    #[test]
    fn any_cursor_in_any_beginning_is_safe() {
        let text = "---\ntitle: Щи 🍲\n---\n==Пн==\nBreakfast: \\\n- @./Mains/Ri{2%servings}\n\
            - 🍅 @creme|x{1 1/2%кг}(é)\r\n[- a -] #pot{} ~{5%min} \\@ @{} @";
        let library = library();
        for (end, _) in text.char_indices().chain([(text.len(), ' ')]) {
            let start = &text[..end];
            for cursor in 0..=end + 1 {
                for document in [DocumentKind::Recipe, DocumentKind::Menu] {
                    if let Some(found) = suggest(start, cursor, document, &library) {
                        assert!(start.get(found.replace.clone()).is_some());
                        assert!(!found.items.is_empty());
                        for item in found.items {
                            assert!(item.insert.is_char_boundary(item.cursor));
                        }
                    }
                }
            }
        }
    }
}
