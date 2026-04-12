//! Unicode tables and algorithms for rjs.
//!
//! Provides character classification and case conversion functions
//! needed by the JavaScript engine, following ECMAScript specification
//! requirements for identifier parsing and string operations.

#![warn(missing_docs, missing_debug_implementations)]

/// Unicode general category.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GeneralCategory {
    /// Lu - Uppercase letter.
    UppercaseLetter,
    /// Ll - Lowercase letter.
    LowercaseLetter,
    /// Lt - Titlecase letter.
    TitlecaseLetter,
    /// Lm - Modifier letter.
    ModifierLetter,
    /// Lo - Other letter.
    OtherLetter,
    /// Mn - Nonspacing mark.
    NonspacingMark,
    /// Mc - Spacing mark.
    SpacingMark,
    /// Me - Enclosing mark.
    EnclosingMark,
    /// Nd - Decimal number.
    DecimalNumber,
    /// Nl - Letter number.
    LetterNumber,
    /// No - Other number.
    OtherNumber,
    /// Pc - Connector punctuation.
    ConnectorPunctuation,
    /// Pd - Dash punctuation.
    DashPunctuation,
    /// Ps - Open punctuation.
    OpenPunctuation,
    /// Pe - Close punctuation.
    ClosePunctuation,
    /// Pi - Initial punctuation.
    InitialPunctuation,
    /// Pf - Final punctuation.
    FinalPunctuation,
    /// Po - Other punctuation.
    OtherPunctuation,
    /// Sm - Math symbol.
    MathSymbol,
    /// Sc - Currency symbol.
    CurrencySymbol,
    /// Sk - Modifier symbol.
    ModifierSymbol,
    /// So - Other symbol.
    OtherSymbol,
    /// Zs - Space separator.
    SpaceSeparator,
    /// Zl - Line separator.
    LineSeparator,
    /// Zp - Paragraph separator.
    ParagraphSeparator,
    /// Cc - Control.
    Control,
    /// Cf - Format.
    Format,
    /// Cs - Surrogate.
    Surrogate,
    /// Co - Private use.
    PrivateUse,
    /// Cn - Unassigned.
    Unassigned,
}

/// Check if a character is a JavaScript `IdentifierStart` character.
///
/// Per ECMAScript, `IdentifierStart` is Unicode `ID_Start` or `$` or `_`.
///
/// # Examples
///
/// ```
/// assert!(rjs_unicode::is_id_start('a'));
/// assert!(rjs_unicode::is_id_start('$'));
/// assert!(rjs_unicode::is_id_start('_'));
/// assert!(!rjs_unicode::is_id_start('0'));
/// ```
pub fn is_id_start(c: char) -> bool {
    c == '$' || c == '_' || unicode_id_start(c)
}

/// Check if a character is a JavaScript `IdentifierPart` character.
///
/// Per ECMAScript, `IdentifierPart` is Unicode `ID_Continue` or `$`
/// or U+200C (ZWNJ) or U+200D (ZWJ).
///
/// # Examples
///
/// ```
/// assert!(rjs_unicode::is_id_continue('a'));
/// assert!(rjs_unicode::is_id_continue('0'));
/// assert!(rjs_unicode::is_id_continue('$'));
/// assert!(rjs_unicode::is_id_continue('\u{200C}'));
/// assert!(!rjs_unicode::is_id_continue(' '));
/// ```
pub fn is_id_continue(c: char) -> bool {
    c == '$' || c == '\u{200C}' || c == '\u{200D}' || unicode_id_continue(c)
}

/// Check if a character is a Unicode `White_Space` character as defined by ECMAScript.
///
/// ECMAScript whitespace includes: TAB, VT, FF, SP, NBSP, BOM, and any Zs category character.
///
/// # Examples
///
/// ```
/// assert!(rjs_unicode::is_whitespace(' '));
/// assert!(rjs_unicode::is_whitespace('\t'));
/// assert!(rjs_unicode::is_whitespace('\u{00A0}')); // NBSP
/// assert!(rjs_unicode::is_whitespace('\u{FEFF}')); // BOM
/// assert!(!rjs_unicode::is_whitespace('a'));
/// ```
pub fn is_whitespace(c: char) -> bool {
    matches!(
        c,
        '\u{0009}'   // TAB
        | '\u{000B}' // VT
        | '\u{000C}' // FF
        | '\u{0020}' // SP
        | '\u{00A0}' // NBSP
        | '\u{FEFF}' // BOM (zero-width no-break space)
        | '\u{1680}' // OGHAM SPACE MARK
        | '\u{2000}'
            ..='\u{200A}' // EN QUAD..HAIR SPACE
        | '\u{202F}' // NARROW NO-BREAK SPACE
        | '\u{205F}' // MEDIUM MATHEMATICAL SPACE
        | '\u{3000}' // IDEOGRAPHIC SPACE
    )
}

/// Check if a character is a JavaScript line terminator.
///
/// ECMAScript defines exactly four line terminators: LF, CR, LS, PS.
///
/// # Examples
///
/// ```
/// assert!(rjs_unicode::is_line_terminator('\n'));
/// assert!(rjs_unicode::is_line_terminator('\r'));
/// assert!(rjs_unicode::is_line_terminator('\u{2028}'));
/// assert!(rjs_unicode::is_line_terminator('\u{2029}'));
/// assert!(!rjs_unicode::is_line_terminator(' '));
/// ```
pub fn is_line_terminator(c: char) -> bool {
    matches!(c, '\u{000A}' | '\u{000D}' | '\u{2028}' | '\u{2029}')
}

/// Simple uppercase conversion.
///
/// Returns the simple uppercase mapping for the character.
/// If no mapping exists, returns the character unchanged.
///
/// # Examples
///
/// ```
/// assert_eq!(rjs_unicode::to_upper_case('a'), 'A');
/// assert_eq!(rjs_unicode::to_upper_case('A'), 'A');
/// assert_eq!(rjs_unicode::to_upper_case('1'), '1');
/// ```
pub fn to_upper_case(c: char) -> char {
    let mut upper = c.to_uppercase();
    // Simple uppercase mapping: only use if it maps to exactly one character
    if upper.len() == 1 {
        upper.next().unwrap_or(c)
    } else {
        c
    }
}

/// Simple lowercase conversion.
///
/// Returns the simple lowercase mapping for the character.
/// If no mapping exists, returns the character unchanged.
///
/// # Examples
///
/// ```
/// assert_eq!(rjs_unicode::to_lower_case('A'), 'a');
/// assert_eq!(rjs_unicode::to_lower_case('a'), 'a');
/// assert_eq!(rjs_unicode::to_lower_case('1'), '1');
/// ```
pub fn to_lower_case(c: char) -> char {
    let mut lower = c.to_lowercase();
    if lower.len() == 1 {
        lower.next().unwrap_or(c)
    } else {
        c
    }
}

/// Case-fold a character for case-insensitive comparison.
///
/// Uses simple case folding (lowercase mapping) which is sufficient for most
/// JavaScript case-insensitive operations.
///
/// # Examples
///
/// ```
/// assert_eq!(rjs_unicode::case_fold('A'), rjs_unicode::case_fold('a'));
/// assert_eq!(rjs_unicode::case_fold('Z'), rjs_unicode::case_fold('z'));
/// ```
pub fn case_fold(c: char) -> char {
    to_lower_case(c)
}

/// Get the Unicode general category of a character.
///
/// Uses Rust's built-in character classification methods supplemented with
/// explicit range checks for categories not directly exposed by `std`.
///
/// # Examples
///
/// ```
/// use rjs_unicode::{general_category, GeneralCategory};
/// assert_eq!(general_category('A'), GeneralCategory::UppercaseLetter);
/// assert_eq!(general_category('a'), GeneralCategory::LowercaseLetter);
/// assert_eq!(general_category('0'), GeneralCategory::DecimalNumber);
/// assert_eq!(general_category(' '), GeneralCategory::SpaceSeparator);
/// ```
pub fn general_category(c: char) -> GeneralCategory {
    let code = c as u32;

    // Check specific categories in order of likelihood / specificity

    // Control characters: U+0000..U+001F and U+007F..U+009F
    if code <= 0x001F || (0x007F..=0x009F).contains(&code) {
        return GeneralCategory::Control;
    }

    // Line separator / paragraph separator
    if c == '\u{2028}' {
        return GeneralCategory::LineSeparator;
    }
    if c == '\u{2029}' {
        return GeneralCategory::ParagraphSeparator;
    }

    // Surrogates (U+D800..U+DFFF) - Rust char can't represent these, but for completeness
    if (0xD800..=0xDFFF).contains(&code) {
        return GeneralCategory::Surrogate;
    }

    // Private use areas
    if (0xE000..=0xF8FF).contains(&code)
        || (0xF0000..=0xFFFFD).contains(&code)
        || (0x100000..=0x10FFFD).contains(&code)
    {
        return GeneralCategory::PrivateUse;
    }

    // Use Rust's built-in classification for the common categories
    if c.is_uppercase() {
        return GeneralCategory::UppercaseLetter;
    }
    if c.is_lowercase() {
        return GeneralCategory::LowercaseLetter;
    }

    // Decimal digits
    if c.is_ascii_digit() || (c.is_numeric() && is_decimal_number(c)) {
        return GeneralCategory::DecimalNumber;
    }

    // Space separators (Zs) - but not line/paragraph separators
    if is_space_separator(c) {
        return GeneralCategory::SpaceSeparator;
    }

    // Format characters (Cf)
    if is_format_char(c) {
        return GeneralCategory::Format;
    }

    // Letters that are not uppercase or lowercase
    if c.is_alphabetic() {
        return classify_letter(c);
    }

    // Numbers that are not decimal
    if c.is_numeric() {
        return classify_number(c);
    }

    // Marks
    if is_mark(c) {
        return classify_mark(c);
    }

    // Symbols before punctuation (some chars like '$' are ascii_punctuation but are symbols)
    if is_symbol(c) {
        return classify_symbol(c);
    }

    // Punctuation
    if c.is_ascii_punctuation() || is_punctuation(c) {
        return classify_punctuation(c);
    }

    GeneralCategory::Unassigned
}

// --- Internal helpers ---

/// Check if a character has Unicode `ID_Start` property.
fn unicode_id_start(c: char) -> bool {
    // ID_Start includes: Lu, Ll, Lt, Lm, Lo, Nl, plus Other_ID_Start, minus
    // Pattern_Syntax/White_Space. Rust's `is_alphabetic` covers Lu, Ll, Lt,
    // Lm, Lo well. We also need Nl (letter numbers like Roman numerals) and
    // Other_ID_Start (a small set of non-alphabetic symbol characters that
    // Unicode grandfathers into identifier start).
    c.is_alphabetic() || is_letter_number(c) || is_other_id_start(c)
}

/// Check if a character has Unicode `ID_Continue` property.
fn unicode_id_continue(c: char) -> bool {
    // ID_Continue includes ID_Start plus Mn, Mc, Nd, Pc, plus Other_ID_Continue.
    unicode_id_start(c)
        || c.is_numeric()
        || is_mark(c)
        || is_connector_punctuation(c)
        || is_other_id_continue(c)
}

/// Characters in Unicode `Other_ID_Start` (stable since Unicode 5.0).
/// See https://unicode.org/Public/UNIDATA/PropList.txt.
fn is_other_id_start(c: char) -> bool {
    matches!(
        c as u32,
        0x1885..=0x1886 // MONGOLIAN LETTER ALI GALI BALUDA..MONGOLIAN LETTER ALI GALI THREE BALUDA
        | 0x2118        // SCRIPT CAPITAL P
        | 0x212E        // ESTIMATED SYMBOL
        | 0x309B..=0x309C // KATAKANA-HIRAGANA VOICED SOUND MARK..SEMI-VOICED SOUND MARK
    )
}

/// Characters in Unicode `Other_ID_Continue`.
fn is_other_id_continue(c: char) -> bool {
    matches!(
        c as u32,
        0x00B7          // MIDDLE DOT
        | 0x0387        // GREEK ANO TELEIA
        | 0x1369
            ..=0x1371 // ETHIOPIC DIGIT ONE..NINE
        | 0x19DA // NEW TAI LUE THAM DIGIT ONE
    )
}

/// Check if character is a letter number (Nl).
fn is_letter_number(c: char) -> bool {
    let code = c as u32;
    // Common Nl ranges: Roman numerals, etc.
    matches!(
        code,
        0x16EE..=0x16F0   // RUNIC ARLAUG..RUNIC BELGTHOR SYMBOL
        | 0x2160..=0x2182 // ROMAN NUMERAL ONE..ROMAN NUMERAL TEN THOUSAND
        | 0x2185..=0x2188 // ROMAN NUMERAL SIX LATE FORM..ROMAN NUMERAL ONE HUNDRED THOUSAND
        | 0x3007          // IDEOGRAPHIC NUMBER ZERO
        | 0x3021..=0x3029 // HANGZHOU NUMERAL ONE..NINE
        | 0x3038..=0x303A // HANGZHOU NUMERAL TEN..THIRTY
        | 0xA6E6..=0xA6EF // BAMUM LETTER MO..BAMUM LETTER KOGHOM
        | 0x10140..=0x10174 // GREEK ACROPHONIC numbers
        | 0x10341         // GOTHIC LETTER NINETY
        | 0x1034A         // GOTHIC LETTER NINE HUNDRED
        | 0x103D1..=0x103D5 // OLD PERSIAN numbers
        | 0x12400..=0x1246E // CUNEIFORM numbers
    )
}

/// Check if character is a connector punctuation (Pc).
fn is_connector_punctuation(c: char) -> bool {
    matches!(
        c as u32,
        0x005F          // LOW LINE (_)
        | 0x203F..=0x2040 // UNDERTIE, CHARACTER TIE
        | 0x2054        // INVERTED UNDERTIE
        | 0xFE33..=0xFE34 // PRESENTATION FORM FOR VERTICAL LOW LINE..WAVY LOW LINE
        | 0xFE4D..=0xFE4F // DASHED LOW LINE..WAVY LOW LINE
        | 0xFF3F        // FULLWIDTH LOW LINE
    )
}

/// Check if character is a decimal number (Nd).
fn is_decimal_number(c: char) -> bool {
    let code = c as u32;
    // ASCII digits handled by caller, check other digit ranges
    // All Nd characters are in blocks of 10 starting at specific offsets
    if code < 0x0660 {
        return false;
    }
    let nd_starts: &[u32] = &[
        0x0660, 0x06F0, 0x07C0, 0x0966, 0x09E6, 0x0A66, 0x0AE6, 0x0B66, 0x0BE6, 0x0C66, 0x0CE6,
        0x0D66, 0x0DE6, 0x0E50, 0x0ED0, 0x0F20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946, 0x19D0,
        0x1A80, 0x1A90, 0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620, 0xA8D0, 0xA900, 0xA9D0, 0xA9F0,
        0xAA50, 0xABF0, 0xFF10,
    ];
    nd_starts
        .iter()
        .any(|&start| code >= start && code < start + 10)
}

/// Check if character is a space separator (Zs).
fn is_space_separator(c: char) -> bool {
    matches!(
        c as u32,
        0x0020          // SPACE
        | 0x00A0        // NO-BREAK SPACE
        | 0x1680        // OGHAM SPACE MARK
        | 0x2000
            ..=0x200A // EN QUAD..HAIR SPACE
        | 0x202F        // NARROW NO-BREAK SPACE
        | 0x205F        // MEDIUM MATHEMATICAL SPACE
        | 0x3000 // IDEOGRAPHIC SPACE
    )
}

/// Check if a character is a format character (Cf).
fn is_format_char(c: char) -> bool {
    let code = c as u32;
    matches!(
        code,
        0x00AD          // SOFT HYPHEN
        | 0x0600..=0x0605 // ARABIC NUMBER SIGN..ARABIC NUMBER MARK ABOVE
        | 0x061C        // ARABIC LETTER MARK
        | 0x06DD        // ARABIC END OF AYAH
        | 0x070F        // SYRIAC ABBREVIATION MARK
        | 0x0890..=0x0891 // ARABIC POUND/PIASTRE MARK
        | 0x08E2        // ARABIC DISPUTED END OF AYAH
        | 0x180E        // MONGOLIAN VOWEL SEPARATOR
        | 0x200B..=0x200F // ZERO WIDTH SPACE..RIGHT-TO-LEFT MARK
        | 0x202A..=0x202E // LEFT-TO-RIGHT EMBEDDING..RIGHT-TO-LEFT OVERRIDE
        | 0x2060..=0x2064 // WORD JOINER..INVISIBLE PLUS
        | 0x2066..=0x206F // LEFT-TO-RIGHT ISOLATE..NOMINAL DIGIT SHAPES
        | 0xFEFF        // ZERO WIDTH NO-BREAK SPACE (BOM)
        | 0xFFF9..=0xFFFB // INTERLINEAR ANNOTATION ANCHOR..TERMINATOR
        | 0x110BD       // KAITHI NUMBER SIGN
        | 0x110CD       // KAITHI NUMBER SIGN ABOVE
        | 0x13430..=0x1343F // EGYPTIAN HIEROGLYPH joiner controls
        | 0x1BCA0..=0x1BCA3 // SHORTHAND FORMAT controls
        | 0x1D173..=0x1D17A // MUSICAL SYMBOL BEGIN/END BEAM..TIE
        | 0xE0001       // LANGUAGE TAG
        | 0xE0020..=0xE007F // TAG SPACE..CANCEL TAG
    )
}

/// Check if a character is a mark (Mn, Mc, or Me).
fn is_mark(c: char) -> bool {
    // Marks are combining characters; Rust doesn't expose this directly,
    // but we can check if the character is not alphabetic, not numeric,
    // not whitespace, and in known mark ranges.
    let code = c as u32;
    // Common combining mark ranges
    (0x0300..=0x036F).contains(&code)    // Combining Diacritical Marks
        || (0x0483..=0x0489).contains(&code) // Cyrillic combining marks
        || (0x0591..=0x05BD).contains(&code)
        || (0x05BF..=0x05BF).contains(&code)
        || (0x05C1..=0x05C2).contains(&code)
        || (0x05C4..=0x05C5).contains(&code)
        || (0x05C7..=0x05C7).contains(&code)
        || (0x0610..=0x061A).contains(&code)
        || (0x064B..=0x065F).contains(&code)
        || (0x0670..=0x0670).contains(&code)
        || (0x06D6..=0x06DC).contains(&code)
        || (0x06DF..=0x06E4).contains(&code)
        || (0x06E7..=0x06E8).contains(&code)
        || (0x06EA..=0x06ED).contains(&code)
        || (0x0711..=0x0711).contains(&code)
        || (0x0730..=0x074A).contains(&code)
        || (0x07A6..=0x07B0).contains(&code)
        || (0x0901..=0x0903).contains(&code)
        || (0x093A..=0x094F).contains(&code)
        || (0x0951..=0x0957).contains(&code)
        || (0x0962..=0x0963).contains(&code)
        || (0x0981..=0x0983).contains(&code)
        || (0x09BC..=0x09BC).contains(&code)
        || (0x09BE..=0x09C4).contains(&code)
        || (0x09C7..=0x09C8).contains(&code)
        || (0x09CB..=0x09CD).contains(&code)
        || (0x09D7..=0x09D7).contains(&code)
        || (0x09E2..=0x09E3).contains(&code)
        || (0x0A01..=0x0A03).contains(&code)
        || (0x0A3C..=0x0A3C).contains(&code)
        || (0x0A3E..=0x0A42).contains(&code)
        || (0x0A47..=0x0A48).contains(&code)
        || (0x0A4B..=0x0A4D).contains(&code)
        || (0x0A51..=0x0A51).contains(&code)
        || (0x0A70..=0x0A71).contains(&code)
        || (0x0A75..=0x0A75).contains(&code)
        || (0x0A81..=0x0A83).contains(&code)
        || (0x0ABC..=0x0ABC).contains(&code)
        || (0x0ABE..=0x0AC5).contains(&code)
        || (0x0AC7..=0x0AC9).contains(&code)
        || (0x0ACB..=0x0ACD).contains(&code)
        || (0x0AE2..=0x0AE3).contains(&code)
        || (0x0B01..=0x0B03).contains(&code)
        || (0x0B3C..=0x0B3C).contains(&code)
        || (0x0B3E..=0x0B44).contains(&code)
        || (0x0B47..=0x0B48).contains(&code)
        || (0x0B4B..=0x0B4D).contains(&code)
        || (0x0B56..=0x0B57).contains(&code)
        || (0x0B62..=0x0B63).contains(&code)
        || (0x0BBE..=0x0BC2).contains(&code)
        || (0x0BC6..=0x0BC8).contains(&code)
        || (0x0BCA..=0x0BCD).contains(&code)
        || (0x0BD7..=0x0BD7).contains(&code)
        || (0x0C00..=0x0C03).contains(&code)
        || (0x0C3E..=0x0C44).contains(&code)
        || (0x0C46..=0x0C48).contains(&code)
        || (0x0C4A..=0x0C4D).contains(&code)
        || (0x0C55..=0x0C56).contains(&code)
        || (0x0C62..=0x0C63).contains(&code)
        || (0x0C81..=0x0C83).contains(&code)
        || (0x0CBC..=0x0CBC).contains(&code)
        || (0x0CBE..=0x0CC4).contains(&code)
        || (0x0CC6..=0x0CC8).contains(&code)
        || (0x0CCA..=0x0CCD).contains(&code)
        || (0x0CD5..=0x0CD6).contains(&code)
        || (0x0CE2..=0x0CE3).contains(&code)
        || (0x0D00..=0x0D03).contains(&code)
        || (0x0D3B..=0x0D3C).contains(&code)
        || (0x0D3E..=0x0D44).contains(&code)
        || (0x0D46..=0x0D48).contains(&code)
        || (0x0D4A..=0x0D4D).contains(&code)
        || (0x0D57..=0x0D57).contains(&code)
        || (0x0D62..=0x0D63).contains(&code)
        || (0x0D82..=0x0D83).contains(&code)
        || (0x0DCA..=0x0DCA).contains(&code)
        || (0x0DCF..=0x0DD4).contains(&code)
        || (0x0DD6..=0x0DD6).contains(&code)
        || (0x0DD8..=0x0DDF).contains(&code)
        || (0x0DF2..=0x0DF3).contains(&code)
        || (0x0E31..=0x0E31).contains(&code)
        || (0x0E34..=0x0E3A).contains(&code)
        || (0x0E47..=0x0E4E).contains(&code)
        || (0x0EB1..=0x0EB1).contains(&code)
        || (0x0EB4..=0x0EBC).contains(&code)
        || (0x0EC8..=0x0ECE).contains(&code)
        || (0x0F18..=0x0F19).contains(&code)
        || (0x0F35..=0x0F35).contains(&code)
        || (0x0F37..=0x0F37).contains(&code)
        || (0x0F39..=0x0F39).contains(&code)
        || (0x0F3E..=0x0F3F).contains(&code)
        || (0x0F71..=0x0F84).contains(&code)
        || (0x0F86..=0x0F87).contains(&code)
        || (0x0F8D..=0x0F97).contains(&code)
        || (0x0F99..=0x0FBC).contains(&code)
        || (0x0FC6..=0x0FC6).contains(&code)
        || (0x102B..=0x103E).contains(&code)
        || (0x1056..=0x1059).contains(&code)
        || (0x105E..=0x1060).contains(&code)
        || (0x1062..=0x1064).contains(&code)
        || (0x1067..=0x106D).contains(&code)
        || (0x1071..=0x1074).contains(&code)
        || (0x1082..=0x108D).contains(&code)
        || (0x108F..=0x108F).contains(&code)
        || (0x109A..=0x109D).contains(&code)
        || (0x1DC0..=0x1DFF).contains(&code) // Combining Diacritical Marks Supplement
        || (0x20D0..=0x20FF).contains(&code) // Combining Diacritical Marks for Symbols
        || (0xFE00..=0xFE0F).contains(&code) // Variation Selectors
        || (0xFE20..=0xFE2F).contains(&code) // Combining Half Marks
}

/// Classify a mark character into its subcategory.
fn classify_mark(c: char) -> GeneralCategory {
    let code = c as u32;
    // Enclosing marks (Me) - very small set
    if matches!(code, 0x0488..=0x0489 | 0x1ABE | 0x20DD..=0x20E0 | 0x20E2..=0x20E4 | 0xA670..=0xA672)
    {
        return GeneralCategory::EnclosingMark;
    }
    // Spacing marks (Mc) - vowel signs, etc. that take space
    if is_spacing_mark(c) {
        return GeneralCategory::SpacingMark;
    }
    // Default to nonspacing mark (Mn)
    GeneralCategory::NonspacingMark
}

/// Check if a character is a spacing combining mark (Mc).
fn is_spacing_mark(c: char) -> bool {
    let code = c as u32;
    matches!(
        code,
        0x0903
            | 0x093B
            | 0x093E..=0x0940
            | 0x0949..=0x094C
            | 0x094E..=0x094F
            | 0x0982..=0x0983
            | 0x09BE..=0x09C0
            | 0x09C7..=0x09C8
            | 0x09CB..=0x09CC
            | 0x09D7
            | 0x0A03
            | 0x0A3E..=0x0A40
            | 0x0A83
            | 0x0ABE..=0x0AC0
            | 0x0AC9
            | 0x0ACB..=0x0ACC
            | 0x0B02..=0x0B03
            | 0x0B3E
            | 0x0B40
            | 0x0B47..=0x0B48
            | 0x0B4B..=0x0B4C
            | 0x0B57
            | 0x0BBE..=0x0BBF
            | 0x0BC1..=0x0BC2
            | 0x0BC6..=0x0BC8
            | 0x0BCA..=0x0BCC
            | 0x0BD7
            | 0x0C01..=0x0C03
            | 0x0C41..=0x0C44
            | 0x0C82..=0x0C83
            | 0x0CBE
            | 0x0CC0..=0x0CC4
            | 0x0CC7..=0x0CC8
            | 0x0CCA..=0x0CCB
            | 0x0CD5..=0x0CD6
            | 0x0D02..=0x0D03
            | 0x0D3E..=0x0D40
            | 0x0D46..=0x0D48
            | 0x0D4A..=0x0D4C
            | 0x0D57
            | 0x0D82..=0x0D83
            | 0x0DCF..=0x0DD1
            | 0x0DD8..=0x0DDF
            | 0x0DF2..=0x0DF3
            | 0x0F3E..=0x0F3F
            | 0x0F7F
            | 0x102B..=0x102C
            | 0x1031
            | 0x1038
            | 0x103B..=0x103C
            | 0x1056..=0x1057
            | 0x1062..=0x1064
            | 0x1067..=0x106D
            | 0x1083..=0x1084
            | 0x1087..=0x108C
            | 0x108F
            | 0x109A..=0x109C
    )
}

/// Classify a letter that is not uppercase or lowercase.
fn classify_letter(c: char) -> GeneralCategory {
    let code = c as u32;
    // Titlecase letters (Lt) - very small set
    if matches!(
        code,
        0x01C5 | 0x01C8 | 0x01CB | 0x01F2 | 0x1F88..=0x1F8F | 0x1F98..=0x1F9F
        | 0x1FA8..=0x1FAF | 0x1FBC | 0x1FCC | 0x1FFC
    ) {
        return GeneralCategory::TitlecaseLetter;
    }
    // Modifier letters (Lm) - a subset
    if is_modifier_letter(c) {
        return GeneralCategory::ModifierLetter;
    }
    // Default: other letter (Lo) covers CJK, etc.
    GeneralCategory::OtherLetter
}

/// Check if character is a modifier letter (Lm).
fn is_modifier_letter(c: char) -> bool {
    let code = c as u32;
    matches!(
        code,
        0x02B0..=0x02C1
            | 0x02C6..=0x02D1
            | 0x02E0..=0x02E4
            | 0x02EC
            | 0x02EE
            | 0x0374
            | 0x037A
            | 0x0559
            | 0x0640
            | 0x06E5..=0x06E6
            | 0x07F4..=0x07F5
            | 0x07FA
            | 0x081A
            | 0x0824
            | 0x0828
            | 0x1C78..=0x1C7D
            | 0x1D2C..=0x1D6A
            | 0x1D78
            | 0x1D9B..=0x1DBF
            | 0x2071
            | 0x207F
            | 0x2090..=0x209C
            | 0x2C7C..=0x2C7D
            | 0xA69C..=0xA69D
            | 0xA717..=0xA71F
            | 0xA770
            | 0xA788
            | 0xA7F8..=0xA7F9
            | 0xAB5C..=0xAB5F
            | 0xFF70
            | 0xFF9E..=0xFF9F
    )
}

/// Classify a number that is not decimal.
fn classify_number(c: char) -> GeneralCategory {
    if is_letter_number(c) {
        GeneralCategory::LetterNumber
    } else {
        GeneralCategory::OtherNumber
    }
}

/// Check if a character is punctuation.
fn is_punctuation(c: char) -> bool {
    let code = c as u32;
    // Common punctuation ranges
    matches!(code,
        0x0021..=0x0023 | 0x0025..=0x002A | 0x002C..=0x002F | 0x003A..=0x003B
        | 0x003F..=0x0040 | 0x005B..=0x005D | 0x005F | 0x007B | 0x007D
        | 0x00A1 | 0x00A7 | 0x00AB | 0x00B6..=0x00B7 | 0x00BB | 0x00BF
        | 0x037E | 0x0387 | 0x055A..=0x055F | 0x0589..=0x058A
        | 0x05BE | 0x05C0 | 0x05C3 | 0x05C6 | 0x05F3..=0x05F4
        | 0x0609..=0x060A | 0x060C..=0x060D | 0x061B | 0x061E..=0x061F
        | 0x066A..=0x066D | 0x06D4
        | 0x2010..=0x2027 | 0x2030..=0x2043 | 0x2045..=0x2051
        | 0x2053..=0x205E | 0x207D..=0x207E | 0x208D..=0x208E
        | 0x2308..=0x230B | 0x2329..=0x232A
        | 0x2768..=0x2775 | 0x27C5..=0x27C6 | 0x27E6..=0x27EF
        | 0x2983..=0x2998 | 0x29D8..=0x29DB | 0x29FC..=0x29FD
        | 0x2CF9..=0x2CFC | 0x2CFE..=0x2CFF | 0x2D70
        | 0x3001..=0x3003 | 0x3008..=0x3011 | 0x3014..=0x301F | 0x3030
        | 0x303D | 0x30A0 | 0x30FB
        | 0xFD3E..=0xFD3F | 0xFE10..=0xFE19 | 0xFE30..=0xFE52
        | 0xFE54..=0xFE61 | 0xFE63 | 0xFE68 | 0xFE6A..=0xFE6B
        | 0xFF01..=0xFF03 | 0xFF05..=0xFF0A | 0xFF0C..=0xFF0F
        | 0xFF1A..=0xFF1B | 0xFF1F..=0xFF20 | 0xFF3B..=0xFF3D
        | 0xFF5B | 0xFF5D | 0xFF5F..=0xFF65
    )
}

/// Classify a punctuation character.
fn classify_punctuation(c: char) -> GeneralCategory {
    if is_connector_punctuation(c) {
        return GeneralCategory::ConnectorPunctuation;
    }
    let code = c as u32;
    // Dash punctuation (Pd)
    if matches!(
        code,
        0x002D | 0x058A | 0x05BE | 0x1400 | 0x1806 | 0x2010..=0x2015
        | 0x2E17 | 0x2E1A | 0x2E3A..=0x2E3B | 0x2E40 | 0x301C | 0x3030
        | 0x30A0 | 0xFE31..=0xFE32 | 0xFE58 | 0xFE63 | 0xFF0D
    ) {
        return GeneralCategory::DashPunctuation;
    }
    // Open punctuation (Ps)
    if matches!(
        code,
        0x0028
            | 0x005B
            | 0x007B
            | 0x0F3A
            | 0x0F3C
            | 0x169B
            | 0x201A
            | 0x201E
            | 0x2045
            | 0x207D
            | 0x208D
            | 0x2308
            | 0x230A
            | 0x2329
            | 0x2768
            | 0x276A
            | 0x276C
            | 0x276E
            | 0x2770
            | 0x2772
            | 0x2774
            | 0x27C5
            | 0x27E6
            | 0x27E8
            | 0x27EA
            | 0x27EC
            | 0x27EE
            | 0x2983
            | 0x2985
            | 0x2987
            | 0x2989
            | 0x298B
            | 0x298D
            | 0x298F
            | 0x2991
            | 0x2993
            | 0x2995
            | 0x2997
            | 0x29D8
            | 0x29DA
            | 0x29FC
            | 0x2E22
            | 0x2E24
            | 0x2E26
            | 0x2E28
            | 0x3008
            | 0x300A
            | 0x300C
            | 0x300E
            | 0x3010
            | 0x3014
            | 0x3016
            | 0x3018
            | 0x301A
            | 0x301D
            | 0xFD3F
            | 0xFE17
            | 0xFE35
            | 0xFE37
            | 0xFE39
            | 0xFE3B
            | 0xFE3D
            | 0xFE3F
            | 0xFE41
            | 0xFE43
            | 0xFE47
            | 0xFE59
            | 0xFE5B
            | 0xFE5D
            | 0xFF08
            | 0xFF3B
            | 0xFF5B
            | 0xFF5F
            | 0xFF62
    ) {
        return GeneralCategory::OpenPunctuation;
    }
    // Close punctuation (Pe)
    if matches!(
        code,
        0x0029
            | 0x005D
            | 0x007D
            | 0x0F3B
            | 0x0F3D
            | 0x169C
            | 0x2046
            | 0x207E
            | 0x208E
            | 0x2309
            | 0x230B
            | 0x232A
            | 0x2769
            | 0x276B
            | 0x276D
            | 0x276F
            | 0x2771
            | 0x2773
            | 0x2775
            | 0x27C6
            | 0x27E7
            | 0x27E9
            | 0x27EB
            | 0x27ED
            | 0x27EF
            | 0x2984
            | 0x2986
            | 0x2988
            | 0x298A
            | 0x298C
            | 0x298E
            | 0x2990
            | 0x2992
            | 0x2994
            | 0x2996
            | 0x2998
            | 0x29D9
            | 0x29DB
            | 0x29FD
            | 0x2E23
            | 0x2E25
            | 0x2E27
            | 0x2E29
            | 0x3009
            | 0x300B
            | 0x300D
            | 0x300F
            | 0x3011
            | 0x3015
            | 0x3017
            | 0x3019
            | 0x301B
            | 0x301E
            ..=0x301F
                | 0xFD3E
                | 0xFE18
                | 0xFE36
                | 0xFE38
                | 0xFE3A
                | 0xFE3C
                | 0xFE3E
                | 0xFE40
                | 0xFE42
                | 0xFE44
                | 0xFE48
                | 0xFE5A
                | 0xFE5C
                | 0xFE5E
                | 0xFF09
                | 0xFF3D
                | 0xFF5D
                | 0xFF60
                | 0xFF63
    ) {
        return GeneralCategory::ClosePunctuation;
    }
    // Initial punctuation (Pi)
    if matches!(
        code,
        0x00AB | 0x2018 | 0x201B
            ..=0x201C | 0x201F | 0x2039 | 0x2E02 | 0x2E04 | 0x2E09 | 0x2E0C | 0x2E1C | 0x2E20
    ) {
        return GeneralCategory::InitialPunctuation;
    }
    // Final punctuation (Pf)
    if matches!(
        code,
        0x00BB | 0x2019 | 0x201D | 0x203A | 0x2E03 | 0x2E05 | 0x2E0A | 0x2E0D | 0x2E1D | 0x2E21
    ) {
        return GeneralCategory::FinalPunctuation;
    }
    // Default: other punctuation (Po)
    GeneralCategory::OtherPunctuation
}

/// Check if a character is a symbol.
fn is_symbol(c: char) -> bool {
    let code = c as u32;
    matches!(code,
        0x0024 | 0x002B | 0x003C..=0x003E | 0x005E | 0x0060 | 0x007C | 0x007E
        | 0x00A2..=0x00A6 | 0x00A8..=0x00A9 | 0x00AC | 0x00AE..=0x00B1
        | 0x00B4 | 0x00B8 | 0x00D7 | 0x00F7
        | 0x02C2..=0x02C5 | 0x02D2..=0x02DF | 0x02E5..=0x02EB | 0x02ED
        | 0x02EF..=0x02FF
        | 0x0375 | 0x0384..=0x0385 | 0x03F6 | 0x0482
        | 0x058D..=0x058E
        | 0x0606..=0x0608 | 0x060B | 0x060E..=0x060F
        | 0x06FD..=0x06FE | 0x07F6 | 0x09F2..=0x09F3 | 0x09FA..=0x09FB
        | 0x0AF1 | 0x0B70 | 0x0BF3..=0x0BFA
        | 0x0C7F | 0x0D4F | 0x0D79 | 0x0E3F
        | 0x0F01..=0x0F03 | 0x0F13..=0x0F17 | 0x0F1A..=0x0F1F | 0x0F34
        | 0x0F36 | 0x0F38 | 0x0FBE..=0x0FC5 | 0x0FC7..=0x0FCC | 0x0FCE..=0x0FCF
        | 0x1390..=0x1399 | 0x17DB
        | 0x1940 | 0x19DE..=0x19FF
        | 0x1B61..=0x1B6A | 0x1B74..=0x1B7C
        | 0x2044 | 0x2052 | 0x207A..=0x207C | 0x208A..=0x208C
        | 0x20A0..=0x20CF // Currency symbols
        | 0x2100..=0x214F // Letterlike symbols
        | 0x2190..=0x23FF // Arrows, math operators, misc technical
        | 0x2440..=0x244A // OCR
        | 0x2460..=0x24FF // Enclosed alphanumerics
        | 0x2500..=0x257F // Box drawing
        | 0x2580..=0x259F // Block elements
        | 0x25A0..=0x25FF // Geometric shapes
        | 0x2600..=0x26FF // Misc symbols
        | 0x2700..=0x27BF // Dingbats
        | 0x27C0..=0x27EF // Misc math symbols A
        | 0x27F0..=0x27FF // Supplemental arrows A
        | 0x2800..=0x28FF // Braille
        | 0x2900..=0x297F // Supplemental arrows B
        | 0x2980..=0x29FF // Misc math symbols B
        | 0x2A00..=0x2AFF // Supplemental math operators
        | 0x2B00..=0x2BFF // Misc symbols and arrows
        | 0xFB29 | 0xFE62 | 0xFE64..=0xFE66 | 0xFF0B | 0xFF1C..=0xFF1E
        | 0xFF3E | 0xFF40 | 0xFF5C | 0xFF5E | 0xFFE0..=0xFFE6
        | 0xFFE8..=0xFFEE
    )
}

/// Classify a symbol character.
fn classify_symbol(c: char) -> GeneralCategory {
    let code = c as u32;
    // Currency symbols (Sc)
    if matches!(
        code,
        0x0024
            | 0x00A2..=0x00A5
            | 0x058F
            | 0x060B
            | 0x09F2..=0x09F3
            | 0x09FB
            | 0x0AF1
            | 0x0BF9
            | 0x0E3F
            | 0x17DB
            | 0x20A0..=0x20CF
            | 0xA838
            | 0xFDFC
            | 0xFE69
            | 0xFF04
            | 0xFFE0..=0xFFE1
            | 0xFFE5..=0xFFE6
    ) {
        return GeneralCategory::CurrencySymbol;
    }
    // Modifier symbols (Sk)
    if matches!(
        code,
        0x005E
            | 0x0060
            | 0x00A8
            | 0x00AF
            | 0x00B4
            | 0x00B8
            | 0x02C2..=0x02C5
            | 0x02D2..=0x02DF
            | 0x02E5..=0x02EB
            | 0x02ED
            | 0x02EF..=0x02FF
            | 0x0375
            | 0x0384..=0x0385
            | 0xA700..=0xA716
            | 0xA720..=0xA721
            | 0xA789..=0xA78A
            | 0xFBB2..=0xFBC2
            | 0xFF3E
            | 0xFF40
            | 0xFFE3
    ) {
        return GeneralCategory::ModifierSymbol;
    }
    // Math symbols (Sm)
    if matches!(
        code,
        0x002B
            | 0x003C..=0x003E
            | 0x007C
            | 0x007E
            | 0x00AC
            | 0x00B1
            | 0x00D7
            | 0x00F7
            | 0x03F6
            | 0x0606..=0x0608
            | 0x2044
            | 0x2052
            | 0x207A..=0x207C
            | 0x208A..=0x208C
            | 0x2118
            | 0x2140..=0x2144
            | 0x214B
            | 0x2190..=0x2194
            | 0x219A..=0x219B
            | 0x21A0
            | 0x21A3
            | 0x21A6
            | 0x21AE
            | 0x21CE..=0x21CF
            | 0x21D2
            | 0x21D4
            | 0x21F4..=0x22FF
            | 0x2308..=0x230B
            | 0x2320..=0x2321
            | 0x237C
            | 0x239B..=0x23B3
            | 0x23DC..=0x23E1
            | 0x25B7
            | 0x25C1
            | 0x25F8..=0x25FF
            | 0x266F
            | 0x27C0..=0x27C4
            | 0x27C7..=0x27E5
            | 0x27F0..=0x27FF
            | 0x2900..=0x2982
            | 0x2999..=0x29D7
            | 0x29DC..=0x29FB
            | 0x29FE..=0x2AFF
            | 0x2B30..=0x2B44
            | 0x2B47..=0x2B4C
            | 0xFB29
            | 0xFE62
            | 0xFE64..=0xFE66
            | 0xFF0B
            | 0xFF1C..=0xFF1E
            | 0xFF5C
            | 0xFF5E
            | 0xFFE2
            | 0xFFE9..=0xFFEC
    ) {
        return GeneralCategory::MathSymbol;
    }
    // Default: other symbol (So)
    GeneralCategory::OtherSymbol
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_should_identify_id_start_chars() {
        assert!(is_id_start('a'));
        assert!(is_id_start('Z'));
        assert!(is_id_start('$'));
        assert!(is_id_start('_'));
        assert!(is_id_start('α')); // Greek
        assert!(is_id_start('日')); // CJK
        assert!(!is_id_start('0'));
        assert!(!is_id_start(' '));
        assert!(!is_id_start('+'));
    }

    #[test]
    fn test_should_identify_id_continue_chars() {
        assert!(is_id_continue('a'));
        assert!(is_id_continue('0'));
        assert!(is_id_continue('$'));
        assert!(is_id_continue('_'));
        assert!(is_id_continue('\u{200C}')); // ZWNJ
        assert!(is_id_continue('\u{200D}')); // ZWJ
        assert!(!is_id_continue(' '));
        assert!(!is_id_continue('+'));
    }

    #[test]
    fn test_should_identify_whitespace() {
        assert!(is_whitespace(' '));
        assert!(is_whitespace('\t'));
        assert!(is_whitespace('\u{000B}')); // VT
        assert!(is_whitespace('\u{000C}')); // FF
        assert!(is_whitespace('\u{00A0}')); // NBSP
        assert!(is_whitespace('\u{FEFF}')); // BOM
        assert!(is_whitespace('\u{2000}')); // EN QUAD
        assert!(is_whitespace('\u{3000}')); // IDEOGRAPHIC SPACE
        assert!(!is_whitespace('a'));
        assert!(!is_whitespace('\n')); // LF is line terminator, not whitespace
    }

    #[test]
    fn test_should_identify_line_terminators() {
        assert!(is_line_terminator('\n'));
        assert!(is_line_terminator('\r'));
        assert!(is_line_terminator('\u{2028}'));
        assert!(is_line_terminator('\u{2029}'));
        assert!(!is_line_terminator(' '));
        assert!(!is_line_terminator('\t'));
    }

    #[test]
    fn test_should_convert_to_upper_case() {
        assert_eq!(to_upper_case('a'), 'A');
        assert_eq!(to_upper_case('z'), 'Z');
        assert_eq!(to_upper_case('A'), 'A');
        assert_eq!(to_upper_case('1'), '1');
        assert_eq!(to_upper_case('α'), 'Α'); // Greek alpha
    }

    #[test]
    fn test_should_convert_to_lower_case() {
        assert_eq!(to_lower_case('A'), 'a');
        assert_eq!(to_lower_case('Z'), 'z');
        assert_eq!(to_lower_case('a'), 'a');
        assert_eq!(to_lower_case('1'), '1');
    }

    #[test]
    fn test_should_case_fold_for_comparison() {
        assert_eq!(case_fold('A'), case_fold('a'));
        assert_eq!(case_fold('Z'), case_fold('z'));
        assert_eq!(case_fold('1'), case_fold('1'));
    }

    #[test]
    fn test_should_classify_general_categories() {
        assert_eq!(general_category('A'), GeneralCategory::UppercaseLetter);
        assert_eq!(general_category('a'), GeneralCategory::LowercaseLetter);
        assert_eq!(general_category('0'), GeneralCategory::DecimalNumber);
        assert_eq!(general_category(' '), GeneralCategory::SpaceSeparator);
        assert_eq!(general_category('\u{2028}'), GeneralCategory::LineSeparator);
        assert_eq!(
            general_category('\u{2029}'),
            GeneralCategory::ParagraphSeparator
        );
        assert_eq!(general_category('\0'), GeneralCategory::Control);
        assert_eq!(general_category('\u{007F}'), GeneralCategory::Control);
    }

    #[test]
    fn test_should_classify_punctuation_subcategories() {
        assert_eq!(general_category('_'), GeneralCategory::ConnectorPunctuation);
        assert_eq!(general_category('-'), GeneralCategory::DashPunctuation);
        assert_eq!(general_category('('), GeneralCategory::OpenPunctuation);
        assert_eq!(general_category(')'), GeneralCategory::ClosePunctuation);
    }

    #[test]
    fn test_should_classify_symbol_subcategories() {
        assert_eq!(general_category('$'), GeneralCategory::CurrencySymbol);
        assert_eq!(general_category('+'), GeneralCategory::MathSymbol);
    }

    #[test]
    fn test_should_classify_format_characters() {
        assert_eq!(general_category('\u{200B}'), GeneralCategory::Format); // ZWSP
        assert_eq!(general_category('\u{FEFF}'), GeneralCategory::Format); // BOM
        assert_eq!(general_category('\u{00AD}'), GeneralCategory::Format); // SOFT HYPHEN
    }
}
