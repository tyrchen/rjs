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
//! * `General_Category` (alias `gc`) — individual categories and the hierarchical groups `L`, `M`,
//!   `N`, `P`, `S`, `Z`, `C`, `LC`.
//! * `Script` (alias `sc`) and `Script_Extensions` (alias `scx`).
//! * Binary properties such as `Alphabetic`, `ASCII`, `Emoji`, …
//!
//! When a property name appears on its own (for example `\p{Alphabetic}`) we
//! first try resolving it as a `General_Category` and fall back to a binary
//! property, which matches the QuickJS algorithm.

use icu_properties::props::Script;
use unicode_properties::{GeneralCategory, UnicodeGeneralCategory};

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
    icu_properties::PropertyParser::<Script>::new().get_strict(s)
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
    use icu_properties::CodePointMapData;
    CodePointMapData::<Script>::new()
        .iter_ranges_for_value(target)
        .map(|r| (*r.start(), *r.end()))
        .collect()
}

/// Compute code point ranges for the `Script_Extensions` property value.
pub fn script_extensions_ranges(target: Script) -> Vec<(u32, u32)> {
    use icu_properties::script::ScriptWithExtensions;
    ScriptWithExtensions::new()
        .get_script_extensions_ranges(target)
        .map(|r| (*r.start(), *r.end()))
        .collect()
}

/// Compute code point ranges for a [`BinaryProperty`].
///
/// Values are drawn from `icu_properties`'s baked Unicode 17 tables where
/// available, falling back to derived sets for properties like `Any` and
/// `Assigned` that aren't exposed directly.
pub fn binary_property_ranges(prop: BinaryProperty) -> Vec<(u32, u32)> {
    use icu_properties::{
        CodePointSetData,
        props::{
            Alphabetic, AsciiHexDigit, BidiControl, BidiMirrored, CaseIgnorable, Cased,
            ChangesWhenCasefolded, ChangesWhenCasemapped, ChangesWhenLowercased,
            ChangesWhenNfkcCasefolded, ChangesWhenTitlecased, ChangesWhenUppercased, Dash,
            DefaultIgnorableCodePoint, Deprecated, Diacritic, Emoji, EmojiComponent, EmojiModifier,
            EmojiModifierBase, EmojiPresentation, ExtendedPictographic, Extender, GraphemeBase,
            GraphemeExtend, HexDigit, IdContinue, IdStart, Ideographic, IdsBinaryOperator,
            IdsTrinaryOperator, JoinControl, LogicalOrderException, Lowercase, Math,
            NoncharacterCodePoint, PatternSyntax, PatternWhiteSpace, QuotationMark, Radical,
            RegionalIndicator, SentenceTerminal, SoftDotted, TerminalPunctuation, UnifiedIdeograph,
            Uppercase, VariationSelector, WhiteSpace, XidContinue, XidStart,
        },
    };

    fn collect<P: icu_properties::props::BinaryProperty>() -> Vec<(u32, u32)> {
        CodePointSetData::new::<P>()
            .iter_ranges()
            .map(|r| (*r.start(), *r.end()))
            .collect()
    }

    match prop {
        BinaryProperty::Ascii => vec![(0x00, 0x7F)],
        BinaryProperty::Any => vec![(0x00, 0x10_FFFF)],
        BinaryProperty::Assigned => {
            let cn = GeneralCategoryMask::from_category(GeneralCategory::Unassigned);
            let mut ranges = general_category_ranges(cn);
            invert_ranges(&mut ranges);
            ranges
        }
        BinaryProperty::AsciiHexDigit => collect::<AsciiHexDigit>(),
        BinaryProperty::Alphabetic => collect::<Alphabetic>(),
        BinaryProperty::Lowercase => collect::<Lowercase>(),
        BinaryProperty::Uppercase => collect::<Uppercase>(),
        BinaryProperty::Cased => collect::<Cased>(),
        BinaryProperty::CaseIgnorable => collect::<CaseIgnorable>(),
        BinaryProperty::WhiteSpace => collect::<WhiteSpace>(),
        BinaryProperty::Dash => collect::<Dash>(),
        BinaryProperty::HexDigit => collect::<HexDigit>(),
        BinaryProperty::NoncharacterCodePoint => collect::<NoncharacterCodePoint>(),
        BinaryProperty::Emoji => collect::<Emoji>(),
        BinaryProperty::EmojiComponent => collect::<EmojiComponent>(),
        BinaryProperty::EmojiModifier => collect::<EmojiModifier>(),
        BinaryProperty::EmojiModifierBase => collect::<EmojiModifierBase>(),
        BinaryProperty::EmojiPresentation => collect::<EmojiPresentation>(),
        BinaryProperty::ExtendedPictographic => collect::<ExtendedPictographic>(),
        BinaryProperty::Extender => collect::<Extender>(),
        BinaryProperty::GraphemeBase => collect::<GraphemeBase>(),
        BinaryProperty::GraphemeExtend => collect::<GraphemeExtend>(),
        BinaryProperty::IdContinue => collect::<IdContinue>(),
        BinaryProperty::IdStart => collect::<IdStart>(),
        BinaryProperty::XidContinue => collect::<XidContinue>(),
        BinaryProperty::XidStart => collect::<XidStart>(),
        BinaryProperty::Ideographic => collect::<Ideographic>(),
        BinaryProperty::UnifiedIdeograph => collect::<UnifiedIdeograph>(),
        BinaryProperty::Math => collect::<Math>(),
        BinaryProperty::BidiControl => collect::<BidiControl>(),
        BinaryProperty::BidiMirrored => collect::<BidiMirrored>(),
        BinaryProperty::Deprecated => collect::<Deprecated>(),
        BinaryProperty::DefaultIgnorableCodePoint => collect::<DefaultIgnorableCodePoint>(),
        BinaryProperty::Diacritic => collect::<Diacritic>(),
        BinaryProperty::IdsBinaryOperator => collect::<IdsBinaryOperator>(),
        BinaryProperty::IdsTrinaryOperator => collect::<IdsTrinaryOperator>(),
        BinaryProperty::JoinControl => collect::<JoinControl>(),
        BinaryProperty::LogicalOrderException => collect::<LogicalOrderException>(),
        BinaryProperty::PatternSyntax => collect::<PatternSyntax>(),
        BinaryProperty::PatternWhiteSpace => collect::<PatternWhiteSpace>(),
        BinaryProperty::QuotationMark => collect::<QuotationMark>(),
        BinaryProperty::Radical => collect::<Radical>(),
        BinaryProperty::RegionalIndicator => collect::<RegionalIndicator>(),
        BinaryProperty::SentenceTerminal => collect::<SentenceTerminal>(),
        BinaryProperty::SoftDotted => collect::<SoftDotted>(),
        BinaryProperty::TerminalPunctuation => collect::<TerminalPunctuation>(),
        BinaryProperty::VariationSelector => collect::<VariationSelector>(),
        BinaryProperty::ChangesWhenLowercased => collect::<ChangesWhenLowercased>(),
        BinaryProperty::ChangesWhenUppercased => collect::<ChangesWhenUppercased>(),
        BinaryProperty::ChangesWhenTitlecased => collect::<ChangesWhenTitlecased>(),
        BinaryProperty::ChangesWhenCasefolded => collect::<ChangesWhenCasefolded>(),
        BinaryProperty::ChangesWhenCasemapped => collect::<ChangesWhenCasemapped>(),
        BinaryProperty::ChangesWhenNfkcCasefolded => collect::<ChangesWhenNfkcCasefolded>(),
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
