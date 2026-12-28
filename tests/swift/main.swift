// Calls the library through its Swift bindings, as an app does. Run by
// `scripts/build-swift.sh --test`.

import Foundation

func check(_ condition: Bool, _ what: String) {
    guard !condition else { return }
    print("FAILED: \(what)")
    exit(1)
}

let text = "==Понедельник==\n\nBreakfast: \\\n- 🍅 @toast{2%slices}\n- @ris"
let string = text as NSString

let colours = try highlightText(text: text, document: .menu)
let parts = colours.map { string.substring(with: NSRange(location: Int($0.start), length: Int($0.length))) }
check(
    parts == ["==Понедельник==", "Breakfast:", "@toast{", "2", "%", "slices", "}", "@ris"],
    "highlights: \(parts)"
)
check(colours[1].kind == .meal, "a meal's name")

let suggester = try Suggester(recipes: ["Mains/Risotto.cook"], aisleConf: "[dry]\nrice\n")
let found = try suggester.suggest(text: text, cursor: UInt32(string.length), document: .menu)
check(found?.items.first?.insertText == "./Mains/Risotto{}", "a recipe: \(String(describing: found))")
let edited = string.replacingCharacters(
    in: NSRange(location: Int(found!.replaceStart), length: Int(found!.replaceLength)),
    with: found!.items[0].insertText
)
check(edited.hasSuffix("\n- @./Mains/Risotto{}"), "the edited text: \(edited)")
check(try suggester.suggest(text: "plain", cursor: 5, document: .recipe) == nil, "nothing to suggest")

print("The Swift bindings work.")
