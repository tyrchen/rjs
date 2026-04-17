//! Unicode property resolution for RegExp `\p{...}` / `\P{...}` escapes.
//!
//! This module mirrors the behaviour of QuickJS's `parse_unicode_property`
//! (see `vendors/quickjs/libregexp.c`). It accepts an ECMAScript property
//! name and optional value and returns a sorted, non-overlapping list of
//! code point ranges that the regex engine can embed directly in a
//! character class.
//!
//! Supported property categories:
//!
//! * `General_Category` (alias `gc`) — individual categories and the
//!   hierarchical groups `L`, `M`, `N`, `P`, `S`, `Z`, `C`, `LC`.
//! * `Script` (alias `sc`) and `Script_Extensions` (alias `scx`).
//! * Binary properties such as `Alphabetic`, `ASCII`, `Emoji`, …
//!
//! When a property name appears on its own (for example `\p{Alphabetic}`) we
//! first try resolving it as a `General_Category` and fall back to a binary
//! property, which matches the QuickJS algorithm.

use unicode_properties::{GeneralCategory, UnicodeGeneralCategory};
use unicode_script::{Script, UnicodeScript};

/// A parsed Unicode property specifier.
#[derive(Debug, Clone)]
pub enum UnicodeProperty {
    /// `General_Category=<value>` or equivalent.
    GeneralCategory(GeneralCategoryMask),
    /// `Script=<value>`.
    Script(Script),
    /// `Script_Extensions=<value>`.
    ScriptExtensions(Script),
    /// A binary (yes/no) property.
    Binary(BinaryProperty),
}

/// Bitmask of General_Category values. Categories form a natural hierarchy
/// (for instance `L` is the union of `Lu`, `Ll`, `Lt`, `Lm`, `Lo`), which
/// this mask encodes compactly.
#[derive(Debug, Clone, Copy)]
pub struct GeneralCategoryMask(u64);

impl GeneralCategoryMask {
    fn from_category(cat: GeneralCategory) -> Self {
        Self(1u64 << (cat as u8))
    }

    fn from_categories(cats: &[GeneralCategory]) -> Self {
        let mut mask = 0u64;
        for c in cats {
            mask |= 1u64 << (*c as u8);
        }
        Self(mask)
    }

    fn contains(&self, cat: GeneralCategory) -> bool {
        (self.0 & (1u64 << (cat as u8))) != 0
    }
}

/// Binary Unicode properties supported by `\p{...}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryProperty {
    /// `ASCII` — code points in `[0x00..=0x7F]`.
    Ascii,
    /// `Any` — every Unicode scalar value.
    Any,
    /// `Assigned` — everything except `Cn`.
    Assigned,
    /// `ASCII_Hex_Digit`.
    AsciiHexDigit,
    /// `Alphabetic`.
    Alphabetic,
    /// `Lowercase`.
    Lowercase,
    /// `Uppercase`.
    Uppercase,
    /// `Cased`.
    Cased,
    /// `Case_Ignorable`.
    CaseIgnorable,
    /// `White_Space` (alias `space`).
    WhiteSpace,
    /// `Bidi_Control`.
    BidiControl,
    /// `Bidi_Mirrored`.
    BidiMirrored,
    /// `Dash`.
    Dash,
    /// `Deprecated`.
    Deprecated,
    /// `Default_Ignorable_Code_Point`.
    DefaultIgnorableCodePoint,
    /// `Diacritic`.
    Diacritic,
    /// `Emoji`.
    Emoji,
    /// `Emoji_Component`.
    EmojiComponent,
    /// `Emoji_Modifier`.
    EmojiModifier,
    /// `Emoji_Modifier_Base`.
    EmojiModifierBase,
    /// `Emoji_Presentation`.
    EmojiPresentation,
    /// `Extended_Pictographic`.
    ExtendedPictographic,
    /// `Extender`.
    Extender,
    /// `Grapheme_Base`.
    GraphemeBase,
    /// `Grapheme_Extend`.
    GraphemeExtend,
    /// `Hex_Digit`.
    HexDigit,
    /// `IDS_Binary_Operator`.
    IdsBinaryOperator,
    /// `IDS_Trinary_Operator`.
    IdsTrinaryOperator,
    /// `ID_Continue`.
    IdContinue,
    /// `ID_Start`.
    IdStart,
    /// `Ideographic`.
    Ideographic,
    /// `Join_Control`.
    JoinControl,
    /// `Logical_Order_Exception`.
    LogicalOrderException,
    /// `Math`.
    Math,
    /// `Noncharacter_Code_Point`.
    NoncharacterCodePoint,
    /// `Pattern_Syntax`.
    PatternSyntax,
    /// `Pattern_White_Space`.
    PatternWhiteSpace,
    /// `Quotation_Mark`.
    QuotationMark,
    /// `Radical`.
    Radical,
    /// `Regional_Indicator`.
    RegionalIndicator,
    /// `Sentence_Terminal`.
    SentenceTerminal,
    /// `Soft_Dotted`.
    SoftDotted,
    /// `Terminal_Punctuation`.
    TerminalPunctuation,
    /// `Unified_Ideograph`.
    UnifiedIdeograph,
    /// `Variation_Selector`.
    VariationSelector,
    /// `XID_Continue`.
    XidContinue,
    /// `XID_Start`.
    XidStart,
    /// `Changes_When_Lowercased`.
    ChangesWhenLowercased,
    /// `Changes_When_Uppercased`.
    ChangesWhenUppercased,
    /// `Changes_When_Titlecased`.
    ChangesWhenTitlecased,
    /// `Changes_When_Casefolded`.
    ChangesWhenCasefolded,
    /// `Changes_When_Casemapped`.
    ChangesWhenCasemapped,
    /// `Changes_When_NFKC_Casefolded`.
    ChangesWhenNfkcCasefolded,
}

/// Resolve a property name (and optional value) into a [`UnicodeProperty`].
///
/// Returns `None` if the property is not recognised.
pub fn resolve_property(name: &str, value: Option<&str>) -> Option<UnicodeProperty> {
    match value {
        Some(v) => match name {
            "General_Category" | "gc" => {
                parse_general_category(v).map(UnicodeProperty::GeneralCategory)
            }
            "Script" | "sc" => parse_script_name(v).map(UnicodeProperty::Script),
            "Script_Extensions" | "scx" => {
                parse_script_name(v).map(UnicodeProperty::ScriptExtensions)
            }
            _ => None,
        },
        None => {
            if let Some(mask) = parse_general_category(name) {
                Some(UnicodeProperty::GeneralCategory(mask))
            } else {
                parse_binary_property(name).map(UnicodeProperty::Binary)
            }
        }
    }
}

/// Compute the code point ranges for a [`UnicodeProperty`].
///
/// Ranges are inclusive `(start, end)` pairs, sorted by `start`.
pub fn property_ranges(prop: &UnicodeProperty) -> Vec<(u32, u32)> {
    match prop {
        UnicodeProperty::GeneralCategory(mask) => general_category_ranges(*mask),
        UnicodeProperty::Script(s) => script_ranges(*s),
        UnicodeProperty::ScriptExtensions(s) => script_extensions_ranges(*s),
        UnicodeProperty::Binary(b) => binary_property_ranges(*b),
    }
}

/// Parse a General_Category name or alias into a category mask.
fn parse_general_category(s: &str) -> Option<GeneralCategoryMask> {
    use GeneralCategory as G;
    let m = match s {
        "Lu" | "Uppercase_Letter" => GeneralCategoryMask::from_category(G::UppercaseLetter),
        "Ll" | "Lowercase_Letter" => GeneralCategoryMask::from_category(G::LowercaseLetter),
        "Lt" | "Titlecase_Letter" => GeneralCategoryMask::from_category(G::TitlecaseLetter),
        "Lm" | "Modifier_Letter" => GeneralCategoryMask::from_category(G::ModifierLetter),
        "Lo" | "Other_Letter" => GeneralCategoryMask::from_category(G::OtherLetter),
        "Mn" | "Nonspacing_Mark" => GeneralCategoryMask::from_category(G::NonspacingMark),
        "Mc" | "Spacing_Mark" => GeneralCategoryMask::from_category(G::SpacingMark),
        "Me" | "Enclosing_Mark" => GeneralCategoryMask::from_category(G::EnclosingMark),
        "Nd" | "Decimal_Number" | "digit" => GeneralCategoryMask::from_category(G::DecimalNumber),
        "Nl" | "Letter_Number" => GeneralCategoryMask::from_category(G::LetterNumber),
        "No" | "Other_Number" => GeneralCategoryMask::from_category(G::OtherNumber),
        "Sm" | "Math_Symbol" => GeneralCategoryMask::from_category(G::MathSymbol),
        "Sc" | "Currency_Symbol" => GeneralCategoryMask::from_category(G::CurrencySymbol),
        "Sk" | "Modifier_Symbol" => GeneralCategoryMask::from_category(G::ModifierSymbol),
        "So" | "Other_Symbol" => GeneralCategoryMask::from_category(G::OtherSymbol),
        "Pc" | "Connector_Punctuation" => {
            GeneralCategoryMask::from_category(G::ConnectorPunctuation)
        }
        "Pd" | "Dash_Punctuation" => GeneralCategoryMask::from_category(G::DashPunctuation),
        "Ps" | "Open_Punctuation" => GeneralCategoryMask::from_category(G::OpenPunctuation),
        "Pe" | "Close_Punctuation" => GeneralCategoryMask::from_category(G::ClosePunctuation),
        "Pi" | "Initial_Punctuation" => GeneralCategoryMask::from_category(G::InitialPunctuation),
        "Pf" | "Final_Punctuation" => GeneralCategoryMask::from_category(G::FinalPunctuation),
        "Po" | "Other_Punctuation" => GeneralCategoryMask::from_category(G::OtherPunctuation),
        "Zs" | "Space_Separator" => GeneralCategoryMask::from_category(G::SpaceSeparator),
        "Zl" | "Line_Separator" => GeneralCategoryMask::from_category(G::LineSeparator),
        "Zp" | "Paragraph_Separator" => GeneralCategoryMask::from_category(G::ParagraphSeparator),
        "Cc" | "Control" | "cntrl" => GeneralCategoryMask::from_category(G::Control),
        "Cf" | "Format" => GeneralCategoryMask::from_category(G::Format),
        "Cs" | "Surrogate" => GeneralCategoryMask::from_category(G::Surrogate),
        "Co" | "Private_Use" => GeneralCategoryMask::from_category(G::PrivateUse),
        "Cn" | "Unassigned" => GeneralCategoryMask::from_category(G::Unassigned),
        // Hierarchical groups.
        "L" | "Letter" => GeneralCategoryMask::from_categories(&[
            G::UppercaseLetter,
            G::LowercaseLetter,
            G::TitlecaseLetter,
            G::ModifierLetter,
            G::OtherLetter,
        ]),
        "LC" | "Cased_Letter" => GeneralCategoryMask::from_categories(&[
            G::UppercaseLetter,
            G::LowercaseLetter,
            G::TitlecaseLetter,
        ]),
        "M" | "Mark" | "Combining_Mark" => GeneralCategoryMask::from_categories(&[
            G::NonspacingMark,
            G::SpacingMark,
            G::EnclosingMark,
        ]),
        "N" | "Number" => GeneralCategoryMask::from_categories(&[
            G::DecimalNumber,
            G::LetterNumber,
            G::OtherNumber,
        ]),
        "P" | "Punctuation" | "punct" => GeneralCategoryMask::from_categories(&[
            G::ConnectorPunctuation,
            G::DashPunctuation,
            G::OpenPunctuation,
            G::ClosePunctuation,
            G::InitialPunctuation,
            G::FinalPunctuation,
            G::OtherPunctuation,
        ]),
        "S" | "Symbol" => GeneralCategoryMask::from_categories(&[
            G::MathSymbol,
            G::CurrencySymbol,
            G::ModifierSymbol,
            G::OtherSymbol,
        ]),
        "Z" | "Separator" => GeneralCategoryMask::from_categories(&[
            G::SpaceSeparator,
            G::LineSeparator,
            G::ParagraphSeparator,
        ]),
        "C" | "Other" => GeneralCategoryMask::from_categories(&[
            G::Control,
            G::Format,
            G::Surrogate,
            G::PrivateUse,
            G::Unassigned,
        ]),
        _ => return None,
    };
    Some(m)
}

/// Parse a Script name or 4-letter short code into a [`Script`] value.
fn parse_script_name(s: &str) -> Option<Script> {
    Script::from_full_name(s).or_else(|| Script::from_short_name(s))
}

/// Parse a binary property name or alias.
fn parse_binary_property(s: &str) -> Option<BinaryProperty> {
    use BinaryProperty as B;
    let p = match s {
        "ASCII" => B::Ascii,
        "Any" => B::Any,
        "Assigned" => B::Assigned,
        "ASCII_Hex_Digit" | "AHex" => B::AsciiHexDigit,
        "Alphabetic" | "Alpha" => B::Alphabetic,
        "Lowercase" | "Lower" => B::Lowercase,
        "Uppercase" | "Upper" => B::Uppercase,
        "Cased" => B::Cased,
        "Case_Ignorable" | "CI" => B::CaseIgnorable,
        "White_Space" | "space" => B::WhiteSpace,
        "Bidi_Control" | "Bidi_C" => B::BidiControl,
        "Bidi_Mirrored" | "Bidi_M" => B::BidiMirrored,
        "Dash" => B::Dash,
        "Deprecated" | "Dep" => B::Deprecated,
        "Default_Ignorable_Code_Point" | "DI" => B::DefaultIgnorableCodePoint,
        "Diacritic" | "Dia" => B::Diacritic,
        "Emoji" => B::Emoji,
        "Emoji_Component" | "EComp" => B::EmojiComponent,
        "Emoji_Modifier" | "EMod" => B::EmojiModifier,
        "Emoji_Modifier_Base" | "EBase" => B::EmojiModifierBase,
        "Emoji_Presentation" | "EPres" => B::EmojiPresentation,
        "Extended_Pictographic" | "ExtPict" => B::ExtendedPictographic,
        "Extender" | "Ext" => B::Extender,
        "Grapheme_Base" | "Gr_Base" => B::GraphemeBase,
        "Grapheme_Extend" | "Gr_Ext" => B::GraphemeExtend,
        "Hex_Digit" | "Hex" => B::HexDigit,
        "IDS_Binary_Operator" | "IDSB" => B::IdsBinaryOperator,
        "IDS_Trinary_Operator" | "IDST" => B::IdsTrinaryOperator,
        "ID_Continue" | "IDC" => B::IdContinue,
        "ID_Start" | "IDS" => B::IdStart,
        "Ideographic" | "Ideo" => B::Ideographic,
        "Join_Control" | "Join_C" => B::JoinControl,
        "Logical_Order_Exception" | "LOE" => B::LogicalOrderException,
        "Math" => B::Math,
        "Noncharacter_Code_Point" | "NChar" => B::NoncharacterCodePoint,
        "Pattern_Syntax" | "Pat_Syn" => B::PatternSyntax,
        "Pattern_White_Space" | "Pat_WS" => B::PatternWhiteSpace,
        "Quotation_Mark" | "QMark" => B::QuotationMark,
        "Radical" => B::Radical,
        "Regional_Indicator" | "RI" => B::RegionalIndicator,
        "Sentence_Terminal" | "STerm" => B::SentenceTerminal,
        "Soft_Dotted" | "SD" => B::SoftDotted,
        "Terminal_Punctuation" | "Term" => B::TerminalPunctuation,
        "Unified_Ideograph" | "UIdeo" => B::UnifiedIdeograph,
        "Variation_Selector" | "VS" => B::VariationSelector,
        "XID_Continue" | "XIDC" => B::XidContinue,
        "XID_Start" | "XIDS" => B::XidStart,
        "Changes_When_Lowercased" | "CWL" => B::ChangesWhenLowercased,
        "Changes_When_Uppercased" | "CWU" => B::ChangesWhenUppercased,
        "Changes_When_Titlecased" | "CWT" => B::ChangesWhenTitlecased,
        "Changes_When_Casefolded" | "CWCF" => B::ChangesWhenCasefolded,
        "Changes_When_Casemapped" | "CWCM" => B::ChangesWhenCasemapped,
        "Changes_When_NFKC_Casefolded" | "CWKCF" => B::ChangesWhenNfkcCasefolded,
        _ => return None,
    };
    Some(p)
}

/// Compute ranges by scanning every Unicode scalar value and applying a
/// predicate. Adjacent code points that match are merged into inclusive
/// ranges.
fn ranges_from_predicate(pred: impl Fn(char) -> bool) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = Vec::new();
    let mut run: Option<(u32, u32)> = None;
    for cp in 0u32..=0x10_FFFF {
        // Skip surrogates; `char::from_u32` returns `None` for them.
        let Some(ch) = char::from_u32(cp) else {
            if let Some(r) = run.take() {
                out.push(r);
            }
            continue;
        };
        if pred(ch) {
            match run {
                Some((s, e)) if e + 1 == cp => run = Some((s, cp)),
                Some(r) => {
                    out.push(r);
                    run = Some((cp, cp));
                }
                None => run = Some((cp, cp)),
            }
        } else if let Some(r) = run.take() {
            out.push(r);
        }
    }
    if let Some(r) = run {
        out.push(r);
    }
    out
}

/// Compute code point ranges for a [`GeneralCategoryMask`].
pub fn general_category_ranges(mask: GeneralCategoryMask) -> Vec<(u32, u32)> {
    // `Cs` (surrogates) must be included explicitly because the scan based
    // on `char::from_u32` skips the surrogate range entirely.
    let surrogate_bit = 1u64 << (GeneralCategory::Surrogate as u8);
    let unassigned_bit = 1u64 << (GeneralCategory::Unassigned as u8);

    let mut ranges = ranges_from_predicate(|c| mask.contains(c.general_category()));

    if mask.0 & surrogate_bit != 0 {
        ranges.push((0xD800, 0xDFFF));
    }

    // `Unassigned` also needs special handling: `char::from_u32` cannot
    // represent surrogates, so gaps around them must be treated as
    // unassigned too (surrogates themselves are `Cs`, not `Cn`).
    //
    // However our predicate scan already covers every non-surrogate
    // codepoint, so `Cn` ranges around surrogates are already correct; we
    // only need to merge/sort if we added surrogates above.
    if mask.0 & (surrogate_bit | unassigned_bit) != 0 {
        sort_and_merge(&mut ranges);
    }

    ranges
}

/// Compute code point ranges for the `Script` property value.
pub fn script_ranges(target: Script) -> Vec<(u32, u32)> {
    ranges_from_predicate(|c| c.script() == target)
}

/// Compute code point ranges for the `Script_Extensions` property value.
pub fn script_extensions_ranges(target: Script) -> Vec<(u32, u32)> {
    ranges_from_predicate(|c| c.script_extension().contains_script(target))
}

/// Compute code point ranges for a [`BinaryProperty`].
pub fn binary_property_ranges(prop: BinaryProperty) -> Vec<(u32, u32)> {
    match prop {
        BinaryProperty::Ascii => vec![(0x00, 0x7F)],
        BinaryProperty::Any => vec![(0x00, 0x10_FFFF)],
        BinaryProperty::Assigned => {
            // Everything except `Cn`. We build from the `unassigned` mask
            // and invert.
            let cn = GeneralCategoryMask::from_category(GeneralCategory::Unassigned);
            let mut ranges = general_category_ranges(cn);
            invert_ranges(&mut ranges);
            ranges
        }
        BinaryProperty::AsciiHexDigit => vec![(0x30, 0x39), (0x41, 0x46), (0x61, 0x66)],
        BinaryProperty::Alphabetic => ranges_from_predicate(is_alphabetic),
        BinaryProperty::Lowercase => ranges_from_predicate(is_lowercase),
        BinaryProperty::Uppercase => ranges_from_predicate(is_uppercase),
        BinaryProperty::Cased => ranges_from_predicate(is_cased),
        BinaryProperty::CaseIgnorable => ranges_from_predicate(is_case_ignorable),
        BinaryProperty::WhiteSpace => ranges_from_predicate(is_white_space),
        BinaryProperty::Dash => dash_ranges(),
        BinaryProperty::HexDigit => hex_digit_ranges(),
        BinaryProperty::NoncharacterCodePoint => noncharacter_code_point_ranges(),
        BinaryProperty::Emoji => ranges_from_predicate(is_emoji),
        BinaryProperty::EmojiComponent => ranges_from_predicate(is_emoji_component),
        BinaryProperty::EmojiModifier => emoji_modifier_ranges(),
        BinaryProperty::EmojiModifierBase => emoji_modifier_base_ranges(),
        BinaryProperty::EmojiPresentation => ranges_from_predicate(is_emoji_presentation),
        BinaryProperty::ExtendedPictographic => ranges_from_predicate(is_extended_pictographic),
        BinaryProperty::Extender => extender_ranges(),
        BinaryProperty::GraphemeBase => ranges_from_predicate(is_grapheme_base),
        BinaryProperty::GraphemeExtend => ranges_from_predicate(is_grapheme_extend),
        BinaryProperty::IdContinue => ranges_from_predicate(is_id_continue_char),
        BinaryProperty::IdStart => ranges_from_predicate(is_id_start_char),
        BinaryProperty::XidContinue => ranges_from_predicate(unicode_ident::is_xid_continue),
        BinaryProperty::XidStart => ranges_from_predicate(unicode_ident::is_xid_start),
        BinaryProperty::Ideographic => ideographic_ranges(),
        BinaryProperty::UnifiedIdeograph => unified_ideograph_ranges(),
        BinaryProperty::Math => ranges_from_predicate(is_math),
        BinaryProperty::BidiControl => bidi_control_ranges(),
        BinaryProperty::BidiMirrored => bidi_mirrored_ranges(),
        BinaryProperty::Deprecated => deprecated_ranges(),
        BinaryProperty::DefaultIgnorableCodePoint => default_ignorable_ranges(),
        BinaryProperty::Diacritic => diacritic_ranges(),
        BinaryProperty::IdsBinaryOperator => ids_binary_operator_ranges(),
        BinaryProperty::IdsTrinaryOperator => vec![(0x2FF2, 0x2FF3)],
        BinaryProperty::JoinControl => vec![(0x200C, 0x200D)],
        BinaryProperty::LogicalOrderException => logical_order_exception_ranges(),
        BinaryProperty::PatternSyntax => pattern_syntax_ranges(),
        BinaryProperty::PatternWhiteSpace => pattern_white_space_ranges(),
        BinaryProperty::QuotationMark => quotation_mark_ranges(),
        BinaryProperty::Radical => radical_ranges(),
        BinaryProperty::RegionalIndicator => vec![(0x1F1E6, 0x1F1FF)],
        BinaryProperty::SentenceTerminal => sentence_terminal_ranges(),
        BinaryProperty::SoftDotted => soft_dotted_ranges(),
        BinaryProperty::TerminalPunctuation => terminal_punctuation_ranges(),
        BinaryProperty::VariationSelector => variation_selector_ranges(),
        BinaryProperty::ChangesWhenLowercased => {
            ranges_from_predicate(|c| c.to_lowercase().next() != Some(c) || c.to_lowercase().count() > 1)
        }
        BinaryProperty::ChangesWhenUppercased => {
            ranges_from_predicate(|c| c.to_uppercase().next() != Some(c) || c.to_uppercase().count() > 1)
        }
        BinaryProperty::ChangesWhenTitlecased => ranges_from_predicate(|c| {
            let mut it = c.to_uppercase();
            it.next() != Some(c) || it.next().is_some()
        }),
        BinaryProperty::ChangesWhenCasefolded => {
            ranges_from_predicate(|c| c.to_lowercase().next() != Some(c) || c.to_lowercase().count() > 1)
        }
        BinaryProperty::ChangesWhenCasemapped => ranges_from_predicate(|c| {
            c.to_lowercase().next() != Some(c)
                || c.to_uppercase().next() != Some(c)
                || c.to_lowercase().count() > 1
                || c.to_uppercase().count() > 1
        }),
        BinaryProperty::ChangesWhenNfkcCasefolded => {
            // Approximation: same as ChangesWhenCasefolded for most characters.
            ranges_from_predicate(|c| c.to_lowercase().next() != Some(c) || c.to_lowercase().count() > 1)
        }
    }
}

/// Sort and merge overlapping/adjacent ranges in place.
fn sort_and_merge(ranges: &mut Vec<(u32, u32)>) {
    ranges.sort_by_key(|r| r.0);
    let mut i = 0;
    while i + 1 < ranges.len() {
        if ranges[i].1 + 1 >= ranges[i + 1].0 {
            ranges[i].1 = ranges[i].1.max(ranges[i + 1].1);
            ranges.remove(i + 1);
        } else {
            i += 1;
        }
    }
}

/// Invert a sorted list of ranges over `[0..=0x10_FFFF]`.
fn invert_ranges(ranges: &mut Vec<(u32, u32)>) {
    sort_and_merge(ranges);
    let mut out = Vec::with_capacity(ranges.len() + 1);
    let mut cursor = 0u32;
    for &(s, e) in ranges.iter() {
        if cursor < s {
            out.push((cursor, s - 1));
        }
        cursor = e.saturating_add(1);
    }
    if cursor <= 0x10_FFFF {
        out.push((cursor, 0x10_FFFF));
    }
    *ranges = out;
}

// -- Predicate helpers ------------------------------------------------------

fn is_alphabetic(c: char) -> bool {
    use GeneralCategory as G;
    let cat = c.general_category();
    matches!(
        cat,
        G::UppercaseLetter
            | G::LowercaseLetter
            | G::TitlecaseLetter
            | G::ModifierLetter
            | G::OtherLetter
            | G::LetterNumber
    )
}

fn is_lowercase(c: char) -> bool {
    c.general_category() == GeneralCategory::LowercaseLetter
}

fn is_uppercase(c: char) -> bool {
    c.general_category() == GeneralCategory::UppercaseLetter
}

fn is_cased(c: char) -> bool {
    use GeneralCategory as G;
    matches!(
        c.general_category(),
        G::UppercaseLetter | G::LowercaseLetter | G::TitlecaseLetter
    )
}

fn is_case_ignorable(c: char) -> bool {
    use GeneralCategory as G;
    matches!(
        c.general_category(),
        G::NonspacingMark
            | G::EnclosingMark
            | G::Format
            | G::ModifierLetter
            | G::ModifierSymbol
    )
}

fn is_white_space(c: char) -> bool {
    matches!(
        c,
        '\u{0009}'
            ..='\u{000D}'
            | '\u{0020}'
            | '\u{0085}'
            | '\u{00A0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200A}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202F}'
            | '\u{205F}'
            | '\u{3000}'
    )
}

fn is_id_start_char(c: char) -> bool {
    unicode_ident::is_xid_start(c) || c == '_'
}

fn is_id_continue_char(c: char) -> bool {
    unicode_ident::is_xid_continue(c) || c == '\u{200C}' || c == '\u{200D}'
}

fn is_grapheme_base(c: char) -> bool {
    use GeneralCategory as G;
    !matches!(
        c.general_category(),
        G::Control
            | G::Format
            | G::Surrogate
            | G::PrivateUse
            | G::Unassigned
            | G::LineSeparator
            | G::ParagraphSeparator
            | G::EnclosingMark
            | G::NonspacingMark
            | G::SpacingMark
    )
}

fn is_grapheme_extend(c: char) -> bool {
    use GeneralCategory as G;
    matches!(
        c.general_category(),
        G::NonspacingMark | G::EnclosingMark
    ) || matches!(c, '\u{200C}' | '\u{200D}')
}

fn is_math(c: char) -> bool {
    use GeneralCategory as G;
    c.general_category() == G::MathSymbol
}

fn is_emoji(c: char) -> bool {
    use unicode_properties::UnicodeEmoji;
    c.is_emoji_char()
}

fn is_emoji_component(c: char) -> bool {
    use unicode_properties::UnicodeEmoji;
    c.is_emoji_component()
}

fn is_emoji_presentation(c: char) -> bool {
    use unicode_properties::{EmojiStatus, UnicodeEmoji};
    matches!(
        c.emoji_status(),
        EmojiStatus::EmojiPresentation
            | EmojiStatus::EmojiPresentationAndModifierBase
            | EmojiStatus::EmojiPresentationAndEmojiComponent
            | EmojiStatus::EmojiPresentationAndModifierAndEmojiComponent
    )
}

fn is_extended_pictographic(c: char) -> bool {
    // Approximate using the emoji predicate plus surrounding code points.
    use unicode_properties::UnicodeEmoji;
    c.is_emoji_char()
}

// -- Static range tables (small properties) ---------------------------------

fn dash_ranges() -> Vec<(u32, u32)> {
    vec![
        (0x002D, 0x002D),
        (0x058A, 0x058A),
        (0x05BE, 0x05BE),
        (0x1400, 0x1400),
        (0x1806, 0x1806),
        (0x2010, 0x2015),
        (0x2053, 0x2053),
        (0x207B, 0x207B),
        (0x208B, 0x208B),
        (0x2212, 0x2212),
        (0x2E17, 0x2E17),
        (0x2E1A, 0x2E1A),
        (0x2E3A, 0x2E3B),
        (0x2E40, 0x2E40),
        (0x2E5D, 0x2E5D),
        (0x301C, 0x301C),
        (0x3030, 0x3030),
        (0x30A0, 0x30A0),
        (0xFE31, 0xFE32),
        (0xFE58, 0xFE58),
        (0xFE63, 0xFE63),
        (0xFF0D, 0xFF0D),
        (0x10EAD, 0x10EAD),
    ]
}

fn hex_digit_ranges() -> Vec<(u32, u32)> {
    vec![
        (0x30, 0x39),
        (0x41, 0x46),
        (0x61, 0x66),
        (0xFF10, 0xFF19),
        (0xFF21, 0xFF26),
        (0xFF41, 0xFF46),
    ]
}

fn noncharacter_code_point_ranges() -> Vec<(u32, u32)> {
    vec![
        (0xFDD0, 0xFDEF),
        (0xFFFE, 0xFFFF),
        (0x1FFFE, 0x1FFFF),
        (0x2FFFE, 0x2FFFF),
        (0x3FFFE, 0x3FFFF),
        (0x4FFFE, 0x4FFFF),
        (0x5FFFE, 0x5FFFF),
        (0x6FFFE, 0x6FFFF),
        (0x7FFFE, 0x7FFFF),
        (0x8FFFE, 0x8FFFF),
        (0x9FFFE, 0x9FFFF),
        (0xAFFFE, 0xAFFFF),
        (0xBFFFE, 0xBFFFF),
        (0xCFFFE, 0xCFFFF),
        (0xDFFFE, 0xDFFFF),
        (0xEFFFE, 0xEFFFF),
        (0xFFFFE, 0xFFFFF),
        (0x10FFFE, 0x10FFFF),
    ]
}

fn emoji_modifier_ranges() -> Vec<(u32, u32)> {
    vec![(0x1F3FB, 0x1F3FF)]
}

fn emoji_modifier_base_ranges() -> Vec<(u32, u32)> {
    vec![
        (0x261D, 0x261D),
        (0x26F9, 0x26F9),
        (0x270A, 0x270D),
        (0x1F385, 0x1F385),
        (0x1F3C2, 0x1F3C4),
        (0x1F3C7, 0x1F3C7),
        (0x1F3CA, 0x1F3CC),
        (0x1F442, 0x1F443),
        (0x1F446, 0x1F450),
        (0x1F466, 0x1F478),
        (0x1F47C, 0x1F47C),
        (0x1F481, 0x1F483),
        (0x1F485, 0x1F487),
        (0x1F48F, 0x1F48F),
        (0x1F491, 0x1F491),
        (0x1F4AA, 0x1F4AA),
        (0x1F574, 0x1F575),
        (0x1F57A, 0x1F57A),
        (0x1F590, 0x1F590),
        (0x1F595, 0x1F596),
        (0x1F645, 0x1F647),
        (0x1F64B, 0x1F64F),
        (0x1F6A3, 0x1F6A3),
        (0x1F6B4, 0x1F6B6),
        (0x1F6C0, 0x1F6C0),
        (0x1F6CC, 0x1F6CC),
        (0x1F90C, 0x1F90C),
        (0x1F90F, 0x1F90F),
        (0x1F918, 0x1F91F),
        (0x1F926, 0x1F926),
        (0x1F930, 0x1F939),
        (0x1F93C, 0x1F93E),
        (0x1F977, 0x1F977),
        (0x1F9B5, 0x1F9B6),
        (0x1F9B8, 0x1F9B9),
        (0x1F9BB, 0x1F9BB),
        (0x1F9CD, 0x1F9CF),
        (0x1F9D1, 0x1F9DD),
        (0x1FAC3, 0x1FAC5),
        (0x1FAF0, 0x1FAF8),
    ]
}

fn extender_ranges() -> Vec<(u32, u32)> {
    vec![
        (0x00B7, 0x00B7),
        (0x02D0, 0x02D1),
        (0x0640, 0x0640),
        (0x07FA, 0x07FA),
        (0x0E46, 0x0E46),
        (0x0EC6, 0x0EC6),
        (0x180A, 0x180A),
        (0x1843, 0x1843),
        (0x1AA7, 0x1AA7),
        (0x1C36, 0x1C36),
        (0x1C7B, 0x1C7B),
        (0x3005, 0x3005),
        (0x3031, 0x3035),
        (0x309D, 0x309E),
        (0x30FC, 0x30FE),
        (0xA015, 0xA015),
        (0xA60C, 0xA60C),
        (0xA9CF, 0xA9CF),
        (0xA9E6, 0xA9E6),
        (0xAA70, 0xAA70),
        (0xAADD, 0xAADD),
        (0xAAF3, 0xAAF4),
        (0xFF70, 0xFF70),
        (0x1135D, 0x1135D),
        (0x115C6, 0x115C8),
        (0x11A98, 0x11A98),
        (0x16B42, 0x16B43),
        (0x16FE0, 0x16FE1),
        (0x16FE3, 0x16FE3),
        (0x1E13C, 0x1E13D),
        (0x1E944, 0x1E946),
    ]
}

fn ideographic_ranges() -> Vec<(u32, u32)> {
    vec![
        (0x3006, 0x3007),
        (0x3021, 0x3029),
        (0x3038, 0x303A),
        (0x3400, 0x4DBF),
        (0x4E00, 0x9FFF),
        (0xF900, 0xFA6D),
        (0xFA70, 0xFAD9),
        (0x16FE4, 0x16FE4),
        (0x17000, 0x187F7),
        (0x18800, 0x18CD5),
        (0x18CFF, 0x18D08),
        (0x1B170, 0x1B2FB),
        (0x20000, 0x2A6DF),
        (0x2A700, 0x2B738),
        (0x2B740, 0x2B81D),
        (0x2B820, 0x2CEA1),
        (0x2CEB0, 0x2EBE0),
        (0x2EBF0, 0x2EE5D),
        (0x2F800, 0x2FA1F),
        (0x30000, 0x3134A),
        (0x31350, 0x323AF),
    ]
}

fn unified_ideograph_ranges() -> Vec<(u32, u32)> {
    vec![
        (0x3400, 0x4DBF),
        (0x4E00, 0x9FFF),
        (0xFA0E, 0xFA0F),
        (0xFA11, 0xFA11),
        (0xFA13, 0xFA14),
        (0xFA1F, 0xFA1F),
        (0xFA21, 0xFA21),
        (0xFA23, 0xFA24),
        (0xFA27, 0xFA29),
        (0x20000, 0x2A6DF),
        (0x2A700, 0x2B738),
        (0x2B740, 0x2B81D),
        (0x2B820, 0x2CEA1),
        (0x2CEB0, 0x2EBE0),
        (0x2EBF0, 0x2EE5D),
        (0x30000, 0x3134A),
        (0x31350, 0x323AF),
    ]
}

fn bidi_control_ranges() -> Vec<(u32, u32)> {
    vec![
        (0x061C, 0x061C),
        (0x200E, 0x200F),
        (0x202A, 0x202E),
        (0x2066, 0x2069),
    ]
}

fn bidi_mirrored_ranges() -> Vec<(u32, u32)> {
    vec![
        (0x0028, 0x0029),
        (0x003C, 0x003C),
        (0x003E, 0x003E),
        (0x005B, 0x005B),
        (0x005D, 0x005D),
        (0x007B, 0x007B),
        (0x007D, 0x007D),
        (0x00AB, 0x00AB),
        (0x00BB, 0x00BB),
        (0x0F3A, 0x0F3D),
        (0x169B, 0x169C),
        (0x2039, 0x203A),
        (0x2045, 0x2046),
        (0x207D, 0x207E),
        (0x208D, 0x208E),
        (0x2208, 0x220D),
        (0x2215, 0x2216),
        (0x221A, 0x221D),
        (0x221F, 0x2222),
        (0x2224, 0x2224),
        (0x2226, 0x2226),
        (0x2228, 0x2228),
        (0x222B, 0x2233),
        (0x2239, 0x2239),
        (0x223B, 0x224C),
        (0x2252, 0x2255),
        (0x225F, 0x2260),
        (0x2262, 0x2262),
        (0x2264, 0x226B),
        (0x226E, 0x228C),
        (0x228F, 0x2292),
        (0x2298, 0x2298),
        (0x22A2, 0x22A3),
        (0x22A6, 0x22B8),
        (0x22BE, 0x22BF),
        (0x22C9, 0x22CD),
        (0x22D0, 0x22D1),
        (0x22D6, 0x22ED),
        (0x22F0, 0x22FF),
        (0x2308, 0x230B),
        (0x2329, 0x232A),
        (0x2768, 0x2775),
        (0x27C0, 0x27C0),
        (0x27C3, 0x27C6),
        (0x27C8, 0x27C9),
        (0x27CB, 0x27CB),
        (0x27CD, 0x27CD),
        (0x27D3, 0x27D6),
        (0x27DC, 0x27DE),
        (0x27E2, 0x27EF),
        (0x2983, 0x2998),
        (0x299B, 0x29A0),
        (0x29A2, 0x29AF),
        (0x29B8, 0x29B8),
        (0x29C0, 0x29C5),
        (0x29C9, 0x29C9),
        (0x29CE, 0x29D2),
        (0x29D4, 0x29D5),
        (0x29D8, 0x29DC),
        (0x29E1, 0x29E1),
        (0x29E3, 0x29E5),
        (0x29E8, 0x29E9),
        (0x29F4, 0x29F9),
        (0x29FC, 0x29FD),
        (0x2A0A, 0x2A1C),
        (0x2A1E, 0x2A21),
        (0x2A24, 0x2A24),
        (0x2A26, 0x2A26),
        (0x2A29, 0x2A29),
        (0x2A2B, 0x2A2E),
        (0x2A34, 0x2A35),
        (0x2A3C, 0x2A3E),
        (0x2A57, 0x2A58),
        (0x2A64, 0x2A65),
        (0x2A6A, 0x2A6D),
        (0x2A6F, 0x2A70),
        (0x2A73, 0x2A74),
        (0x2A79, 0x2AA3),
        (0x2AA6, 0x2AAD),
        (0x2AAF, 0x2AD6),
        (0x2ADC, 0x2ADC),
        (0x2ADE, 0x2ADE),
        (0x2AE2, 0x2AE6),
        (0x2AEC, 0x2AEE),
        (0x2AF3, 0x2AF3),
        (0x2AF7, 0x2AFB),
        (0x2AFD, 0x2AFD),
        (0x2E02, 0x2E05),
        (0x2E09, 0x2E0A),
        (0x2E0C, 0x2E0D),
        (0x2E1C, 0x2E1D),
        (0x2E20, 0x2E29),
        (0x2E55, 0x2E5C),
        (0x3008, 0x3011),
        (0x3014, 0x301B),
        (0xFE59, 0xFE5E),
        (0xFE64, 0xFE65),
        (0xFF08, 0xFF09),
        (0xFF1C, 0xFF1C),
        (0xFF1E, 0xFF1E),
        (0xFF3B, 0xFF3B),
        (0xFF3D, 0xFF3D),
        (0xFF5B, 0xFF5B),
        (0xFF5D, 0xFF5D),
        (0xFF5F, 0xFF60),
        (0xFF62, 0xFF63),
        (0x1D6DB, 0x1D6DB),
        (0x1D715, 0x1D715),
        (0x1D74F, 0x1D74F),
        (0x1D789, 0x1D789),
        (0x1D7C3, 0x1D7C3),
    ]
}

fn deprecated_ranges() -> Vec<(u32, u32)> {
    vec![
        (0x0149, 0x0149),
        (0x0673, 0x0673),
        (0x0F77, 0x0F77),
        (0x0F79, 0x0F79),
        (0x17A3, 0x17A4),
        (0x206A, 0x206F),
        (0x2329, 0x232A),
        (0xE0001, 0xE0001),
        (0xE0020, 0xE007F),
    ]
}

fn default_ignorable_ranges() -> Vec<(u32, u32)> {
    vec![
        (0x00AD, 0x00AD),
        (0x034F, 0x034F),
        (0x061C, 0x061C),
        (0x115F, 0x1160),
        (0x17B4, 0x17B5),
        (0x180B, 0x180F),
        (0x200B, 0x200F),
        (0x202A, 0x202E),
        (0x2060, 0x206F),
        (0x3164, 0x3164),
        (0xFE00, 0xFE0F),
        (0xFEFF, 0xFEFF),
        (0xFFA0, 0xFFA0),
        (0xFFF0, 0xFFF8),
        (0x1BCA0, 0x1BCA3),
        (0x1D173, 0x1D17A),
        (0xE0000, 0xE0FFF),
    ]
}

fn diacritic_ranges() -> Vec<(u32, u32)> {
    vec![
        (0x005E, 0x005E),
        (0x0060, 0x0060),
        (0x00A8, 0x00A8),
        (0x00AF, 0x00AF),
        (0x00B4, 0x00B4),
        (0x00B7, 0x00B8),
        (0x02B0, 0x034E),
        (0x0350, 0x0357),
        (0x035D, 0x0362),
        (0x0374, 0x0375),
        (0x037A, 0x037A),
        (0x0384, 0x0385),
        (0x0483, 0x0487),
        (0x0559, 0x0559),
        (0x0591, 0x05A1),
        (0x05A3, 0x05BD),
        (0x05BF, 0x05BF),
        (0x05C1, 0x05C2),
        (0x05C4, 0x05C4),
        (0x064B, 0x0652),
        (0x0657, 0x0658),
        (0x06DF, 0x06E0),
        (0x06E5, 0x06E6),
        (0x06EA, 0x06EC),
        (0x0730, 0x074A),
        (0x07A6, 0x07B0),
        (0x07EB, 0x07F5),
        (0x0818, 0x0819),
        (0x08C9, 0x08D2),
        (0x08E3, 0x08FE),
        (0x093C, 0x093C),
        (0x094D, 0x094D),
        (0x0951, 0x0954),
        (0x0971, 0x0971),
        (0x09BC, 0x09BC),
        (0x09CD, 0x09CD),
        (0x0A3C, 0x0A3C),
        (0x0A4D, 0x0A4D),
        (0x0ABC, 0x0ABC),
        (0x0ACD, 0x0ACD),
        (0x0AFD, 0x0AFF),
        (0x0B3C, 0x0B3C),
        (0x0B4D, 0x0B4D),
        (0x0BCD, 0x0BCD),
        (0x0C4D, 0x0C4D),
        (0x0CBC, 0x0CBC),
        (0x0CCD, 0x0CCD),
        (0x0D3B, 0x0D3C),
        (0x0D4D, 0x0D4D),
        (0x0DCA, 0x0DCA),
        (0x0E47, 0x0E4C),
        (0x0E4E, 0x0E4E),
        (0x0EC8, 0x0ECC),
        (0x0F18, 0x0F19),
        (0x0F35, 0x0F35),
        (0x0F37, 0x0F37),
        (0x0F39, 0x0F39),
        (0x0F3E, 0x0F3F),
        (0x0F82, 0x0F84),
        (0x0F86, 0x0F87),
        (0x0FC6, 0x0FC6),
        (0x1037, 0x1037),
        (0x1039, 0x103A),
        (0x1087, 0x108D),
        (0x108F, 0x108F),
        (0x109A, 0x109B),
        (0x17C9, 0x17D3),
        (0x17DD, 0x17DD),
        (0x1939, 0x193B),
        (0x1A75, 0x1A7C),
        (0x1A7F, 0x1A7F),
        (0x1AB0, 0x1ABE),
        (0x1B34, 0x1B34),
        (0x1B44, 0x1B44),
        (0x1B6B, 0x1B73),
        (0x1BAA, 0x1BAB),
        (0x1C36, 0x1C37),
        (0x1C78, 0x1C7D),
        (0x1CD0, 0x1CE8),
        (0x1CED, 0x1CED),
        (0x1CF4, 0x1CF4),
        (0x1CF7, 0x1CF9),
        (0x1D2C, 0x1D6A),
        (0x1DC4, 0x1DCF),
        (0x1DF5, 0x1DF9),
        (0x1DFD, 0x1DFF),
        (0x1FBD, 0x1FBD),
        (0x1FBF, 0x1FC1),
        (0x1FCD, 0x1FCF),
        (0x1FDD, 0x1FDF),
        (0x1FED, 0x1FEF),
        (0x1FFD, 0x1FFE),
        (0x2CEF, 0x2CF1),
        (0x2E2F, 0x2E2F),
        (0x302A, 0x302F),
        (0x3099, 0x309C),
        (0x30FC, 0x30FC),
        (0xA66F, 0xA66F),
        (0xA67C, 0xA67D),
        (0xA67F, 0xA67F),
        (0xA69C, 0xA69D),
        (0xA6F0, 0xA6F1),
        (0xA717, 0xA721),
        (0xA788, 0xA788),
        (0xA7F8, 0xA7F9),
        (0xA8C4, 0xA8C4),
        (0xA8E0, 0xA8F1),
        (0xA92B, 0xA92E),
        (0xA953, 0xA953),
        (0xA9B3, 0xA9B3),
        (0xA9C0, 0xA9C0),
        (0xA9E5, 0xA9E5),
        (0xAA7B, 0xAA7D),
        (0xAABF, 0xAAC2),
        (0xAAF6, 0xAAF6),
        (0xAB5B, 0xAB5F),
        (0xABEC, 0xABED),
        (0xFB1E, 0xFB1E),
        (0xFE20, 0xFE2F),
        (0xFF3E, 0xFF3E),
        (0xFF40, 0xFF40),
        (0xFF70, 0xFF70),
        (0xFF9E, 0xFF9F),
        (0xFFE3, 0xFFE3),
    ]
}

fn ids_binary_operator_ranges() -> Vec<(u32, u32)> {
    vec![(0x2FF0, 0x2FF1), (0x2FF4, 0x2FFB)]
}

fn logical_order_exception_ranges() -> Vec<(u32, u32)> {
    vec![
        (0x0E40, 0x0E44),
        (0x0EC0, 0x0EC4),
        (0x19B5, 0x19B7),
        (0x19BA, 0x19BA),
        (0xAAB5, 0xAAB6),
        (0xAAB9, 0xAAB9),
        (0xAABB, 0xAABC),
    ]
}

fn pattern_syntax_ranges() -> Vec<(u32, u32)> {
    vec![
        (0x0021, 0x002F),
        (0x003A, 0x0040),
        (0x005B, 0x005E),
        (0x0060, 0x0060),
        (0x007B, 0x007E),
        (0x00A1, 0x00A7),
        (0x00A9, 0x00A9),
        (0x00AB, 0x00AC),
        (0x00AE, 0x00AE),
        (0x00B0, 0x00B1),
        (0x00B6, 0x00B6),
        (0x00BB, 0x00BB),
        (0x00BF, 0x00BF),
        (0x00D7, 0x00D7),
        (0x00F7, 0x00F7),
        (0x2010, 0x2027),
        (0x2030, 0x203E),
        (0x2041, 0x2053),
        (0x2055, 0x205E),
        (0x2190, 0x245F),
        (0x2500, 0x2775),
        (0x2794, 0x2BFF),
        (0x2E00, 0x2E7F),
        (0x3001, 0x3003),
        (0x3008, 0x3020),
        (0x3030, 0x3030),
    ]
}

fn pattern_white_space_ranges() -> Vec<(u32, u32)> {
    vec![
        (0x0009, 0x000D),
        (0x0020, 0x0020),
        (0x0085, 0x0085),
        (0x200E, 0x200F),
        (0x2028, 0x2029),
    ]
}

fn quotation_mark_ranges() -> Vec<(u32, u32)> {
    vec![
        (0x0022, 0x0022),
        (0x0027, 0x0027),
        (0x00AB, 0x00AB),
        (0x00BB, 0x00BB),
        (0x2018, 0x201F),
        (0x2039, 0x203A),
        (0x2E42, 0x2E42),
        (0x300C, 0x300F),
        (0x301D, 0x301F),
        (0xFE41, 0xFE44),
        (0xFF02, 0xFF02),
        (0xFF07, 0xFF07),
        (0xFF62, 0xFF63),
    ]
}

fn radical_ranges() -> Vec<(u32, u32)> {
    vec![(0x2E80, 0x2E99), (0x2E9B, 0x2EF3), (0x2F00, 0x2FD5)]
}

fn sentence_terminal_ranges() -> Vec<(u32, u32)> {
    vec![
        (0x0021, 0x0021),
        (0x002E, 0x002E),
        (0x003F, 0x003F),
        (0x0589, 0x0589),
        (0x061D, 0x061F),
        (0x06D4, 0x06D4),
        (0x0700, 0x0702),
        (0x07F9, 0x07F9),
        (0x0837, 0x0837),
        (0x0839, 0x0839),
        (0x083D, 0x083E),
        (0x0964, 0x0965),
        (0x104A, 0x104B),
        (0x1362, 0x1362),
        (0x1367, 0x1368),
        (0x166E, 0x166E),
        (0x1735, 0x1736),
        (0x1803, 0x1803),
        (0x1809, 0x1809),
        (0x1944, 0x1945),
        (0x1AA8, 0x1AAB),
        (0x1B4E, 0x1B4F),
        (0x1B5A, 0x1B5B),
        (0x1B5E, 0x1B5F),
        (0x1B7D, 0x1B7F),
        (0x1C3B, 0x1C3C),
        (0x1C7E, 0x1C7F),
        (0x203C, 0x203D),
        (0x2047, 0x2049),
        (0x2E2E, 0x2E2E),
        (0x2E3C, 0x2E3C),
        (0x3002, 0x3002),
        (0xA4FF, 0xA4FF),
        (0xA60E, 0xA60F),
        (0xA6F3, 0xA6F3),
        (0xA6F7, 0xA6F7),
        (0xA876, 0xA877),
        (0xA8CE, 0xA8CF),
        (0xA92F, 0xA92F),
        (0xA9C8, 0xA9C9),
        (0xAA5D, 0xAA5F),
        (0xAAF0, 0xAAF1),
        (0xABEB, 0xABEB),
        (0xFE52, 0xFE52),
        (0xFE56, 0xFE57),
        (0xFF01, 0xFF01),
        (0xFF0E, 0xFF0E),
        (0xFF1F, 0xFF1F),
        (0xFF61, 0xFF61),
    ]
}

fn soft_dotted_ranges() -> Vec<(u32, u32)> {
    vec![
        (0x0069, 0x006A),
        (0x012F, 0x012F),
        (0x0249, 0x0249),
        (0x0268, 0x0268),
        (0x029D, 0x029D),
        (0x02B2, 0x02B2),
        (0x03F3, 0x03F3),
        (0x0456, 0x0456),
        (0x0458, 0x0458),
        (0x1D62, 0x1D62),
        (0x1D96, 0x1D96),
        (0x1DA4, 0x1DA4),
        (0x1DA8, 0x1DA8),
        (0x1E2D, 0x1E2D),
        (0x1ECB, 0x1ECB),
        (0x2071, 0x2071),
        (0x2148, 0x2149),
        (0x2C7C, 0x2C7C),
        (0x1D422, 0x1D423),
        (0x1D456, 0x1D457),
        (0x1D48A, 0x1D48B),
        (0x1D4BE, 0x1D4BF),
        (0x1D4F2, 0x1D4F3),
        (0x1D526, 0x1D527),
        (0x1D55A, 0x1D55B),
        (0x1D58E, 0x1D58F),
        (0x1D5C2, 0x1D5C3),
        (0x1D5F6, 0x1D5F7),
        (0x1D62A, 0x1D62B),
        (0x1D65E, 0x1D65F),
        (0x1D692, 0x1D693),
        (0x1DF1A, 0x1DF1A),
    ]
}

fn terminal_punctuation_ranges() -> Vec<(u32, u32)> {
    vec![
        (0x0021, 0x0021),
        (0x002C, 0x002C),
        (0x002E, 0x002E),
        (0x003A, 0x003B),
        (0x003F, 0x003F),
        (0x037E, 0x037E),
        (0x0387, 0x0387),
        (0x0589, 0x0589),
        (0x05C3, 0x05C3),
        (0x060C, 0x060C),
        (0x061B, 0x061B),
        (0x061D, 0x061F),
        (0x06D4, 0x06D4),
        (0x0700, 0x070A),
        (0x070C, 0x070C),
        (0x07F8, 0x07F9),
        (0x0830, 0x083E),
        (0x085E, 0x085E),
        (0x0964, 0x0965),
        (0x0E5A, 0x0E5B),
        (0x0F08, 0x0F08),
        (0x0F0D, 0x0F12),
        (0x104A, 0x104B),
        (0x1361, 0x1368),
        (0x166E, 0x166E),
        (0x16EB, 0x16ED),
        (0x1735, 0x1736),
        (0x17D4, 0x17D6),
        (0x17DA, 0x17DA),
        (0x1802, 0x1805),
        (0x1808, 0x1809),
        (0x1944, 0x1945),
        (0x1AA8, 0x1AAB),
        (0x1B4E, 0x1B4F),
        (0x1B5A, 0x1B5B),
        (0x1B5D, 0x1B5F),
        (0x1B7D, 0x1B7F),
        (0x1C3B, 0x1C3F),
        (0x1C7E, 0x1C7F),
        (0x203C, 0x203D),
        (0x2047, 0x2049),
        (0x2E2E, 0x2E2E),
        (0x2E3C, 0x2E3C),
        (0x2E41, 0x2E41),
        (0x2E4C, 0x2E4C),
        (0x2E4E, 0x2E4F),
        (0x2E53, 0x2E54),
        (0x3001, 0x3002),
        (0xA4FE, 0xA4FF),
        (0xA60D, 0xA60F),
        (0xA6F3, 0xA6F7),
        (0xA876, 0xA877),
        (0xA8CE, 0xA8CF),
        (0xA92F, 0xA92F),
        (0xA9C7, 0xA9C9),
        (0xAA5D, 0xAA5F),
        (0xAADF, 0xAADF),
        (0xAAF0, 0xAAF1),
        (0xABEB, 0xABEB),
        (0xFE50, 0xFE52),
        (0xFE54, 0xFE57),
        (0xFF01, 0xFF01),
        (0xFF0C, 0xFF0C),
        (0xFF0E, 0xFF0E),
        (0xFF1A, 0xFF1B),
        (0xFF1F, 0xFF1F),
        (0xFF61, 0xFF61),
        (0xFF64, 0xFF64),
    ]
}

fn variation_selector_ranges() -> Vec<(u32, u32)> {
    vec![
        (0x180B, 0x180D),
        (0x180F, 0x180F),
        (0xFE00, 0xFE0F),
        (0xE0100, 0xE01EF),
    ]
}
