import { faults, type RustFault } from "./fault.ts";

type Changes = Parameters<typeof faults>[2];
const inLibrary = (file: string, changes: Changes) => faults("library", `uncut-core/src/library/${file}`, changes);

/** What someone who looks for a sound, or copies the credits, would notice. */
export const LIBRARY_FAULTS: ReadonlyArray<RustFault> = [
  ...inLibrary("search.rs", [
    ["a held letter makes another word", "if !letter.is_ascii_lowercase() || !squashed.ends_with(letter) {", "if true || !squashed.ends_with(letter) {"],
    ["accents split a word", ".filter(|letter| !matches!(letter, '\\u{300}'..='\\u{36f}'));", ".filter(|_| true);"],
    ["a sound in the public domain doesn't come first", "const PUBLIC_DOMAIN: f64 = 1.5;", "const PUBLIC_DOMAIN: f64 = 0.0;"],
    ["a word that finds nothing costs nothing", "missing += 1.0;", "missing += 0.0;"],
    ["a clip nobody may give away isn't said to be one", "self.alias.filter(|alias| alias.is_clip)?;", "self.alias.filter(|alias| !alias.is_clip)?;"],
  ]),
  ...inLibrary("pack.rs", [["the sounds that answer a name come in any order", "20.0 - 5.0 * place as f64", "20.0 + 5.0 * place as f64"]]),
  ...inLibrary("files.rs", [
    ["a file isn't found by the name in another spelling", "query.matches(&by_words) || query.is_named_in(file.name)", "query.matches(&by_words)"],
  ]),
  ...inLibrary("credits.rs", [
    ["a sound used twice is named twice", "if !seen.insert(credit.library_id.clone()) {", "if false && !seen.insert(credit.library_id.clone()) {"],
    ["a sound under CC BY is thanked only", "Licence::By => credits.attribution.push(credit),", "Licence::By => credits.public_domain.push(credit),"],
    ["a sound with another licence gets a credit", 'Licence::parse(text("license")?)?', 'Licence::parse(text("license")?).unwrap_or(Licence::By)'],
  ]),
];
