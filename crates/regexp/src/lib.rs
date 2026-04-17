//! Regular expression engine for rjs.
//!
//! Provides a bytecode-compiled regular expression engine following ECMAScript
//! semantics. Supports character classes, quantifiers, alternation, grouping,
//! anchors, and backreferences.

#![warn(missing_docs, missing_debug_implementations)]

mod compiler;
mod exec;

pub use compiler::{RegExpError, RegExpOp, compile};
pub use exec::exec;

/// Compiled regular expression.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct CompiledRegExp {
    /// The bytecode program.
    pub bytecode: Vec<u8>,
    /// Regex flags.
    pub flags: RegExpFlags,
    /// Number of capturing groups (including group 0 for the whole match).
    pub capture_count: u16,
    /// Named capturing groups: (name, group_index).
    pub named_groups: Vec<(String, u16)>,
}

/// Regular expression flags.
#[derive(Debug, Clone, Copy, Default)]
#[non_exhaustive]
pub struct RegExpFlags {
    /// `g` - Global search.
    pub global: bool,
    /// `i` - Case-insensitive search.
    pub ignore_case: bool,
    /// `m` - Multiline: `^` and `$` match line boundaries.
    pub multiline: bool,
    /// `s` - DotAll: `.` matches newlines.
    pub dot_all: bool,
    /// `u` - Unicode mode.
    pub unicode: bool,
    /// `y` - Sticky: match only at `lastIndex`.
    pub sticky: bool,
    /// `d` - Has indices: include start/end indices for captures.
    pub has_indices: bool,
}

/// Result of a regex match.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct MatchResult {
    /// Whether the match succeeded.
    pub matched: bool,
    /// Capture groups as (start, end) byte-offset pairs. Index 0 is the whole match.
    pub captures: Vec<Option<(usize, usize)>>,
    /// Byte index past the end of the match in the input.
    pub end_index: usize,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_should_compile_and_exec_literal() {
        let flags = RegExpFlags::default();
        let re = compile("abc", &flags).unwrap();
        let result = exec(&re, "xabcy", 0);
        assert!(result.matched);
        assert_eq!(result.captures[0], Some((1, 4)));
    }

    #[test]
    fn test_should_fail_on_non_matching_input() {
        let flags = RegExpFlags::default();
        let re = compile("xyz", &flags).unwrap();
        let result = exec(&re, "abc", 0);
        assert!(!result.matched);
    }

    #[test]
    fn test_should_match_dot() {
        let flags = RegExpFlags::default();
        let re = compile("a.c", &flags).unwrap();
        let result = exec(&re, "axc", 0);
        assert!(result.matched);
        assert_eq!(result.captures[0], Some((0, 3)));

        // dot should not match newline by default
        let result = exec(&re, "a\nc", 0);
        assert!(!result.matched);
    }

    #[test]
    fn test_should_match_dot_all() {
        let flags = RegExpFlags {
            dot_all: true,
            ..Default::default()
        };
        let re = compile("a.c", &flags).unwrap();
        let result = exec(&re, "a\nc", 0);
        assert!(result.matched);
    }

    #[test]
    fn test_should_match_star_quantifier() {
        let flags = RegExpFlags::default();
        let re = compile("ab*c", &flags).unwrap();
        let result = exec(&re, "ac", 0);
        assert!(result.matched);
        let result = exec(&re, "abc", 0);
        assert!(result.matched);
        let result = exec(&re, "abbbc", 0);
        assert!(result.matched);
    }

    #[test]
    fn test_should_match_plus_quantifier() {
        let flags = RegExpFlags::default();
        let re = compile("ab+c", &flags).unwrap();
        let result = exec(&re, "ac", 0);
        assert!(!result.matched);
        let result = exec(&re, "abc", 0);
        assert!(result.matched);
        let result = exec(&re, "abbc", 0);
        assert!(result.matched);
    }

    #[test]
    fn test_should_match_question_quantifier() {
        let flags = RegExpFlags::default();
        let re = compile("ab?c", &flags).unwrap();
        let result = exec(&re, "ac", 0);
        assert!(result.matched);
        let result = exec(&re, "abc", 0);
        assert!(result.matched);
        let result = exec(&re, "abbc", 0);
        assert!(!result.matched);
    }

    #[test]
    fn test_should_match_alternation() {
        let flags = RegExpFlags::default();
        let re = compile("cat|dog", &flags).unwrap();
        let result = exec(&re, "I have a cat", 0);
        assert!(result.matched);
        let result = exec(&re, "I have a dog", 0);
        assert!(result.matched);
        let result = exec(&re, "I have a bird", 0);
        assert!(!result.matched);
    }

    #[test]
    fn test_should_match_capture_groups() {
        let flags = RegExpFlags::default();
        let re = compile("(a)(b)(c)", &flags).unwrap();
        let result = exec(&re, "abc", 0);
        assert!(result.matched);
        assert_eq!(result.captures.len(), 4); // group 0 + 3 captures
        assert_eq!(result.captures[0], Some((0, 3)));
        assert_eq!(result.captures[1], Some((0, 1)));
        assert_eq!(result.captures[2], Some((1, 2)));
        assert_eq!(result.captures[3], Some((2, 3)));
    }

    #[test]
    fn test_should_match_non_capturing_group() {
        let flags = RegExpFlags::default();
        let re = compile("(?:ab)+", &flags).unwrap();
        let result = exec(&re, "ababab", 0);
        assert!(result.matched);
        assert_eq!(result.captures.len(), 1); // only group 0
        assert_eq!(result.captures[0], Some((0, 6)));
    }

    #[test]
    fn test_should_match_character_class() {
        let flags = RegExpFlags::default();
        let re = compile("[abc]", &flags).unwrap();
        let result = exec(&re, "b", 0);
        assert!(result.matched);
        let result = exec(&re, "d", 0);
        assert!(!result.matched);
    }

    #[test]
    fn test_should_match_character_range() {
        let flags = RegExpFlags::default();
        let re = compile("[a-z]", &flags).unwrap();
        let result = exec(&re, "m", 0);
        assert!(result.matched);
        let result = exec(&re, "M", 0);
        assert!(!result.matched);
    }

    #[test]
    fn test_should_match_negated_character_class() {
        let flags = RegExpFlags::default();
        let re = compile("[^abc]", &flags).unwrap();
        let result = exec(&re, "d", 0);
        assert!(result.matched);
        let result = exec(&re, "a", 0);
        assert!(!result.matched);
    }

    #[test]
    fn test_should_match_digit_escape() {
        let flags = RegExpFlags::default();
        let re = compile("\\d+", &flags).unwrap();
        let result = exec(&re, "abc123def", 0);
        assert!(result.matched);
        assert_eq!(result.captures[0], Some((3, 6)));
    }

    #[test]
    fn test_should_match_word_escape() {
        let flags = RegExpFlags::default();
        let re = compile("\\w+", &flags).unwrap();
        let result = exec(&re, "  hello  ", 0);
        assert!(result.matched);
        assert_eq!(result.captures[0], Some((2, 7)));
    }

    #[test]
    fn test_should_match_anchors() {
        let flags = RegExpFlags::default();
        let re = compile("^abc", &flags).unwrap();
        let result = exec(&re, "abc", 0);
        assert!(result.matched);
        let result = exec(&re, "xabc", 0);
        assert!(!result.matched);
    }

    #[test]
    fn test_should_match_end_anchor() {
        let flags = RegExpFlags::default();
        let re = compile("abc$", &flags).unwrap();
        let result = exec(&re, "abc", 0);
        assert!(result.matched);
        let result = exec(&re, "abcx", 0);
        assert!(!result.matched);
    }

    #[test]
    fn test_should_match_case_insensitive() {
        let flags = RegExpFlags {
            ignore_case: true,
            ..Default::default()
        };
        let re = compile("abc", &flags).unwrap();
        let result = exec(&re, "ABC", 0);
        assert!(result.matched);
    }

    #[test]
    fn test_should_match_escaped_special_chars() {
        let flags = RegExpFlags::default();
        let re = compile(r"\.\*\+", &flags).unwrap();
        let result = exec(&re, ".*+", 0);
        assert!(result.matched);
        let result = exec(&re, "abc", 0);
        assert!(!result.matched);
    }

    #[test]
    fn test_should_match_escape_sequences() {
        let flags = RegExpFlags::default();
        let re = compile(r"\n", &flags).unwrap();
        let result = exec(&re, "\n", 0);
        assert!(result.matched);
        let result = exec(&re, "n", 0);
        assert!(!result.matched);
    }

    #[test]
    fn test_should_match_word_boundary() {
        let flags = RegExpFlags::default();
        let re = compile(r"\bword\b", &flags).unwrap();
        let result = exec(&re, "a word here", 0);
        assert!(result.matched);
        let result = exec(&re, "awordhere", 0);
        assert!(!result.matched);
    }

    #[test]
    fn test_should_handle_counted_repetition() {
        let flags = RegExpFlags::default();
        let re = compile("a{3}", &flags).unwrap();
        let result = exec(&re, "aaa", 0);
        assert!(result.matched);
        let result = exec(&re, "aa", 0);
        assert!(!result.matched);
    }

    #[test]
    fn test_should_handle_counted_range_repetition() {
        let flags = RegExpFlags::default();
        let re = compile("a{2,4}", &flags).unwrap();
        let result = exec(&re, "a", 0);
        assert!(!result.matched);
        let result = exec(&re, "aa", 0);
        assert!(result.matched);
        let result = exec(&re, "aaaa", 0);
        assert!(result.matched);
    }

    #[test]
    fn test_should_handle_lazy_quantifiers() {
        let flags = RegExpFlags::default();
        let re = compile("a+?", &flags).unwrap();
        let result = exec(&re, "aaa", 0);
        assert!(result.matched);
        // Lazy should match minimal
        assert_eq!(result.captures[0], Some((0, 1)));
    }

    #[test]
    fn test_should_match_backreference() {
        let flags = RegExpFlags::default();
        let re = compile(r"(a+)\1", &flags).unwrap();
        let result = exec(&re, "aaaa", 0);
        assert!(result.matched);
        // (aa)\1 => aaaa
        assert_eq!(result.captures[0], Some((0, 4)));

        // "aab" contains "aa" which matches (a)\1 where group 1 = "a"
        let result = exec(&re, "aab", 0);
        assert!(result.matched);
        assert_eq!(result.captures[0], Some((0, 2)));

        let result = exec(&re, "ab", 0);
        assert!(!result.matched);
    }

    #[test]
    fn test_should_start_search_from_offset() {
        let flags = RegExpFlags::default();
        let re = compile("abc", &flags).unwrap();
        let result = exec(&re, "xxxabc", 3);
        assert!(result.matched);
        assert_eq!(result.captures[0], Some((3, 6)));
    }

    #[test]
    fn test_should_reject_invalid_pattern() {
        let flags = RegExpFlags::default();
        assert!(compile("[", &flags).is_err());
        assert!(compile("(", &flags).is_err());
        assert!(compile("*", &flags).is_err());
        assert!(compile("+", &flags).is_err());
        assert!(compile("?", &flags).is_err());
        // "{}" is treated as literal characters (not a valid quantifier)
        assert!(compile("{}", &flags).is_ok());
    }

    #[test]
    fn test_should_match_positive_lookbehind() {
        let flags = RegExpFlags::default();
        let re = compile("(?<=foo)bar", &flags).unwrap();
        let r = exec(&re, "foobar", 0);
        assert!(r.matched);
        assert_eq!(r.captures[0], Some((3, 6)));

        let r = exec(&re, "xxbar", 0);
        assert!(!r.matched);
    }

    #[test]
    fn test_should_match_negative_lookbehind() {
        let flags = RegExpFlags::default();
        let re = compile("(?<!foo)bar", &flags).unwrap();
        let r = exec(&re, "xxbar", 0);
        assert!(r.matched);
        assert_eq!(r.captures[0], Some((2, 5)));

        let r = exec(&re, "foobar", 0);
        assert!(!r.matched);
    }

    #[test]
    fn test_should_match_unicode_property_letter() {
        let flags = RegExpFlags {
            unicode: true,
            ..Default::default()
        };
        let re = compile(r"\p{L}", &flags).unwrap();
        assert!(exec(&re, "A", 0).matched);
        assert!(exec(&re, "a", 0).matched);
        assert!(exec(&re, "é", 0).matched);
        assert!(exec(&re, "中", 0).matched);
        assert!(!exec(&re, "1", 0).matched);
        assert!(!exec(&re, " ", 0).matched);
    }

    #[test]
    fn test_should_match_unicode_property_negated() {
        let flags = RegExpFlags {
            unicode: true,
            ..Default::default()
        };
        let re = compile(r"\P{L}", &flags).unwrap();
        assert!(!exec(&re, "A", 0).matched);
        assert!(exec(&re, "1", 0).matched);
        assert!(exec(&re, " ", 0).matched);
    }

    #[test]
    fn test_should_match_unicode_property_general_category_long() {
        let flags = RegExpFlags {
            unicode: true,
            ..Default::default()
        };
        let re = compile(r"\p{General_Category=Letter}", &flags).unwrap();
        assert!(exec(&re, "A", 0).matched);
        assert!(!exec(&re, "0", 0).matched);
    }

    #[test]
    fn test_should_match_unicode_property_script() {
        let flags = RegExpFlags {
            unicode: true,
            ..Default::default()
        };
        let re = compile(r"\p{Script=Latin}", &flags).unwrap();
        assert!(exec(&re, "A", 0).matched);
        assert!(!exec(&re, "中", 0).matched);

        let re = compile(r"\p{Script=Han}", &flags).unwrap();
        assert!(exec(&re, "中", 0).matched);
        assert!(!exec(&re, "A", 0).matched);
    }

    #[test]
    fn test_should_distinguish_script_from_script_extensions() {
        let flags = RegExpFlags {
            unicode: true,
            ..Default::default()
        };
        // U+060C (ARABIC COMMA) has Script=Common but appears in Arabic's
        // Script_Extensions because it's shared between multiple scripts.
        let scx_arabic = compile(r"\p{Script_Extensions=Arabic}", &flags).unwrap();
        let s_arabic = compile(r"\p{Script=Arabic}", &flags).unwrap();
        assert!(exec(&scx_arabic, "\u{060C}", 0).matched);
        assert!(!exec(&s_arabic, "\u{060C}", 0).matched);

        // U+FFFD (REPLACEMENT CHARACTER) is scx=Common only: must NOT be
        // in scx=Adlam. Regression test for the bug where we used to add
        // every script to Common's extension set.
        let scx_adlam = compile(r"\p{Script_Extensions=Adlam}", &flags).unwrap();
        assert!(!exec(&scx_adlam, "\u{FFFD}", 0).matched);
    }

    #[test]
    fn test_should_match_unicode_property_ascii() {
        let flags = RegExpFlags {
            unicode: true,
            ..Default::default()
        };
        let re = compile(r"^\p{ASCII}+$", &flags).unwrap();
        assert!(exec(&re, "hello", 0).matched);
        assert!(!exec(&re, "héllo", 0).matched);
    }

    #[test]
    fn test_should_match_unicode_property_in_char_class() {
        let flags = RegExpFlags {
            unicode: true,
            ..Default::default()
        };
        let re = compile(r"[\p{L}\p{N}]+", &flags).unwrap();
        let r = exec(&re, "abc123", 0);
        assert!(r.matched);
        assert_eq!(r.captures[0], Some((0, 6)));
    }

    #[test]
    fn test_should_reject_invalid_property_name() {
        let flags = RegExpFlags {
            unicode: true,
            ..Default::default()
        };
        assert!(compile(r"\p{NotARealProperty}", &flags).is_err());
    }

    #[test]
    fn test_should_treat_p_as_literal_without_unicode_flag() {
        let flags = RegExpFlags::default();
        let re = compile(r"\p", &flags).unwrap();
        assert!(exec(&re, "p", 0).matched);
    }

    #[test]
    fn test_should_protect_against_catastrophic_backtracking() {
        let flags = RegExpFlags::default();
        // Pattern that could cause catastrophic backtracking
        let re = compile("(a+)+b", &flags).unwrap();
        // Input designed to trigger exponential backtracking
        let input = "a".repeat(25);
        let result = exec(&re, &input, 0);
        // Should complete (not hang) and not match
        assert!(!result.matched);
    }
}
