//! Regular expression compiler: parses a pattern string and emits bytecode.
//!
//! The compiler uses a recursive descent parser to handle the ECMAScript regular
//! expression grammar, producing a bytecode program for the backtracking executor.

use crate::{CompiledRegExp, RegExpFlags};

/// Regex bytecode opcodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum RegExpOp {
    /// Successful match (halt and accept).
    Match = 0,
    /// Match a single character: `[op] [u32 codepoint]`.
    Char = 1,
    /// Case-insensitive character match: `[op] [u32 codepoint]`.
    CharI = 2,
    /// Match any character except newline (`.`).
    AnyChar = 3,
    /// Match any character including newline (`dotAll` mode).
    AnyCharNl = 4,
    /// Character class: `[op] [u16 count] [u32 start, u32 end]...`
    CharClass = 5,
    /// Negated character class.
    NegCharClass = 6,
    /// Start of line anchor (`^`).
    LineStart = 7,
    /// End of line anchor (`$`).
    LineEnd = 8,
    /// Word boundary assertion (`\b`).
    WordBoundary = 9,
    /// Non-word-boundary assertion (`\B`).
    NotWordBoundary = 10,
    /// Fork execution: `[op] [i32 offset_a] [i32 offset_b]`.
    Split = 11,
    /// Unconditional jump: `[op] [i32 offset]`.
    Jump = 12,
    /// Save capture group start: `[op] [u16 group]`.
    SaveStart = 13,
    /// Save capture group end: `[op] [u16 group]`.
    SaveEnd = 14,
    /// Back-reference: `[op] [u16 group]`.
    BackRef = 15,
    /// Positive lookahead: `[op] [i32 body_len]` followed by body bytecode.
    /// Matches if body succeeds at current position without consuming input.
    Lookahead = 16,
    /// Negative lookahead: `[op] [i32 body_len]` followed by body bytecode.
    /// Matches if body fails at current position without consuming input.
    NegLookahead = 17,
    /// Positive lookbehind: `[op] [i32 body_len]` followed by body bytecode.
    /// Matches if body matches some text ending at the current position
    /// without consuming input.
    Lookbehind = 18,
    /// Negative lookbehind: `[op] [i32 body_len]` followed by body bytecode.
    /// Matches if no string ending at the current position can satisfy body.
    NegLookbehind = 19,
}

/// Errors that can occur during regex compilation.
#[derive(Debug, Clone, thiserror::Error)]
pub enum RegExpError {
    /// Unexpected end of pattern.
    #[error("SyntaxError: unterminated regular expression")]
    UnterminatedPattern,
    /// Unmatched parenthesis.
    #[error("SyntaxError: unmatched '(' in regular expression")]
    UnmatchedParen,
    /// Unmatched bracket.
    #[error("SyntaxError: unterminated character class")]
    UnterminatedCharClass,
    /// Invalid escape sequence.
    #[error("SyntaxError: invalid escape sequence '\\{0}'")]
    InvalidEscape(char),
    /// Quantifier without preceding atom.
    #[error("SyntaxError: nothing to repeat")]
    NothingToRepeat,
    /// Invalid quantifier range.
    #[error("SyntaxError: invalid quantifier")]
    InvalidQuantifier,
    /// Pattern too large.
    #[error("SyntaxError: regular expression too large")]
    PatternTooLarge,
}

/// Compile a regex pattern string into bytecode.
///
/// # Errors
///
/// Returns `RegExpError` if the pattern is syntactically invalid.
///
/// # Examples
///
/// ```
/// use rjs_regexp::{compile, RegExpFlags};
/// let flags = RegExpFlags::default();
/// let re = compile("abc", &flags).unwrap();
/// assert!(re.capture_count >= 1);
/// ```
pub fn compile(pattern: &str, flags: &RegExpFlags) -> Result<CompiledRegExp, RegExpError> {
    let mut compiler = Compiler::new(pattern, flags);
    compiler.compile_pattern()?;
    compiler.emit_op(RegExpOp::Match);
    Ok(CompiledRegExp {
        bytecode: compiler.bytecode,
        flags: *flags,
        capture_count: compiler.capture_count,
        named_groups: compiler.named_groups,
    })
}

// Placeholder codepoints for shorthand classes inside character classes.
// These use values in the surrogate range which cannot appear as real chars.
const DIGIT_PLACEHOLDER: u32 = 0xD800;
const NEG_DIGIT_PLACEHOLDER: u32 = 0xD801;
const WORD_PLACEHOLDER: u32 = 0xD802;
const NEG_WORD_PLACEHOLDER: u32 = 0xD803;
const SPACE_PLACEHOLDER: u32 = 0xD804;
const NEG_SPACE_PLACEHOLDER: u32 = 0xD805;

const SPLIT_SIZE: usize = 9; // 1 op + 4 offset_a + 4 offset_b
const JUMP_SIZE: usize = 5; // 1 op + 4 offset

/// Internal compiler state.
#[derive(Debug)]
struct Compiler<'a> {
    pattern: &'a [u8],
    pos: usize,
    bytecode: Vec<u8>,
    flags: &'a RegExpFlags,
    capture_count: u16,
    named_groups: Vec<(String, u16)>,
}

impl<'a> Compiler<'a> {
    fn new(pattern: &'a str, flags: &'a RegExpFlags) -> Self {
        Self {
            pattern: pattern.as_bytes(),
            pos: 0,
            bytecode: Vec::with_capacity(256),
            flags,
            capture_count: 1, // group 0 = whole match
            named_groups: Vec::new(),
        }
    }

    fn peek(&self) -> Option<u8> {
        self.pattern.get(self.pos).copied()
    }

    fn advance(&mut self) -> Option<u8> {
        let b = self.pattern.get(self.pos).copied();
        if b.is_some() {
            self.pos += 1;
        }
        b
    }

    fn expect(&mut self, expected: u8) -> Result<(), RegExpError> {
        if self.advance() == Some(expected) {
            Ok(())
        } else {
            Err(RegExpError::UnterminatedPattern)
        }
    }

    fn emit_op(&mut self, op: RegExpOp) {
        self.bytecode.push(op as u8);
    }

    fn emit_u16(&mut self, v: u16) {
        self.bytecode.extend_from_slice(&v.to_le_bytes());
    }

    fn emit_u32(&mut self, v: u32) {
        self.bytecode.extend_from_slice(&v.to_le_bytes());
    }

    fn emit_i32(&mut self, v: i32) {
        self.bytecode.extend_from_slice(&v.to_le_bytes());
    }

    fn current_offset(&self) -> usize {
        self.bytecode.len()
    }

    fn patch_i32(&mut self, offset: usize, value: i32) {
        let bytes = value.to_le_bytes();
        self.bytecode[offset..offset + 4].copy_from_slice(&bytes);
    }

    /// Top-level: wrap in group 0 save and compile the disjunction.
    fn compile_pattern(&mut self) -> Result<(), RegExpError> {
        self.emit_op(RegExpOp::SaveStart);
        self.emit_u16(0);
        self.compile_disjunction()?;
        self.emit_op(RegExpOp::SaveEnd);
        self.emit_u16(0);
        Ok(())
    }

    /// Compile a disjunction: `alt1|alt2|...`
    fn compile_disjunction(&mut self) -> Result<(), RegExpError> {
        let start_bc = self.current_offset();

        self.compile_alternative()?;

        if self.peek() != Some(b'|') {
            return Ok(());
        }

        // Extract first alternative's bytecode
        let first_alt_code: Vec<u8> = self.bytecode[start_bc..].to_vec();
        self.bytecode.truncate(start_bc);

        let mut alt_codes = vec![first_alt_code];

        while self.peek() == Some(b'|') {
            self.advance(); // consume '|'
            let alt_start = self.current_offset();
            self.compile_alternative()?;
            let alt_code: Vec<u8> = self.bytecode[alt_start..].to_vec();
            self.bytecode.truncate(alt_start);
            alt_codes.push(alt_code);
        }

        self.emit_alternation(&alt_codes);
        Ok(())
    }

    /// Emit bytecode for alternation from pre-compiled alternative fragments.
    fn emit_alternation(&mut self, alts: &[Vec<u8>]) {
        if alts.len() == 1 {
            self.bytecode.extend_from_slice(&alts[0]);
            return;
        }

        let n = alts.len();

        // Calculate block sizes for offset computation.
        let mut block_sizes: Vec<usize> = Vec::with_capacity(n);
        for (i, alt) in alts.iter().enumerate() {
            if i < n - 1 {
                block_sizes.push(SPLIT_SIZE + alt.len() + JUMP_SIZE);
            } else {
                block_sizes.push(alt.len());
            }
        }

        let total_size: usize = block_sizes.iter().sum();
        let end_offset = self.current_offset() + total_size;
        let mut current = self.current_offset();

        for (i, alt) in alts.iter().enumerate() {
            if i < n - 1 {
                // Split: offset_a -> run this alt, offset_b -> skip to next block
                let offset_a = SPLIT_SIZE as i32;
                let offset_b = block_sizes[i] as i32;
                self.emit_op(RegExpOp::Split);
                self.emit_i32(offset_a);
                self.emit_i32(offset_b);
                self.bytecode.extend_from_slice(alt);
                // Jump to end
                let jump_target =
                    end_offset as i32 - (current + SPLIT_SIZE + alt.len() + JUMP_SIZE) as i32;
                self.emit_op(RegExpOp::Jump);
                self.emit_i32(jump_target);
                current += block_sizes[i];
            } else {
                self.bytecode.extend_from_slice(alt);
            }
        }
    }

    /// Compile an alternative: sequence of terms.
    fn compile_alternative(&mut self) -> Result<(), RegExpError> {
        while let Some(b) = self.peek() {
            if b == b'|' || b == b')' {
                break;
            }
            self.compile_term()?;
        }
        Ok(())
    }

    /// Compile a single term: atom followed by optional quantifier.
    fn compile_term(&mut self) -> Result<(), RegExpError> {
        let atom_start = self.current_offset();
        self.compile_atom()?;
        let atom_end = self.current_offset();

        if atom_start == atom_end {
            return Ok(());
        }

        self.compile_quantifier(atom_start, atom_end)
    }

    /// Compile an atom (single matching unit).
    fn compile_atom(&mut self) -> Result<(), RegExpError> {
        match self.peek() {
            None | Some(b'|') | Some(b')') => Ok(()),
            Some(b'^') => {
                self.advance();
                self.emit_op(RegExpOp::LineStart);
                Ok(())
            }
            Some(b'$') => {
                self.advance();
                self.emit_op(RegExpOp::LineEnd);
                Ok(())
            }
            Some(b'.') => {
                self.advance();
                if self.flags.dot_all {
                    self.emit_op(RegExpOp::AnyCharNl);
                } else {
                    self.emit_op(RegExpOp::AnyChar);
                }
                Ok(())
            }
            Some(b'\\') => self.compile_escape(),
            Some(b'[') => self.compile_char_class(),
            Some(b'(') => self.compile_group(),
            Some(b'*' | b'+' | b'?' | b'{') => {
                // '{' without valid quantifier syntax is treated as literal
                if self.peek() == Some(b'{') {
                    // Try parsing as quantifier - if not valid, treat as literal
                    let saved = self.pos;
                    if self.try_parse_counted_quantifier().is_some() {
                        self.pos = saved; // reset, the quantifier will be handled by compile_term
                        return Err(RegExpError::NothingToRepeat);
                    }
                    self.pos = saved;
                    let c = self.advance_char();
                    self.emit_char_match(c);
                    Ok(())
                } else {
                    Err(RegExpError::NothingToRepeat)
                }
            }
            Some(_) => {
                let c = self.advance_char();
                self.emit_char_match(c);
                Ok(())
            }
        }
    }

    /// Advance position reading a potentially multi-byte UTF-8 character.
    fn advance_char(&mut self) -> char {
        let start = self.pos;
        let b = self.pattern[self.pos];
        self.pos += 1;

        if b < 0x80 {
            return b as char;
        }

        let len = if b < 0xE0 {
            2
        } else if b < 0xF0 {
            3
        } else {
            4
        };
        let end = (start + len).min(self.pattern.len());
        self.pos = end;

        let slice = &self.pattern[start..end];
        core::str::from_utf8(slice)
            .ok()
            .and_then(|s| s.chars().next())
            .unwrap_or('\u{FFFD}')
    }

    /// Emit a character match instruction.
    fn emit_char_match(&mut self, c: char) {
        if self.flags.ignore_case {
            self.emit_op(RegExpOp::CharI);
        } else {
            self.emit_op(RegExpOp::Char);
        }
        self.emit_u32(c as u32);
    }

    /// Compile an escape sequence.
    fn compile_escape(&mut self) -> Result<(), RegExpError> {
        self.advance(); // consume '\'
        let c = self.advance().ok_or(RegExpError::UnterminatedPattern)?;

        match c {
            b'd' => self.emit_builtin_class(BuiltinClass::Digit, false),
            b'D' => self.emit_builtin_class(BuiltinClass::Digit, true),
            b'w' => self.emit_builtin_class(BuiltinClass::Word, false),
            b'W' => self.emit_builtin_class(BuiltinClass::Word, true),
            b's' => self.emit_builtin_class(BuiltinClass::Space, false),
            b'S' => self.emit_builtin_class(BuiltinClass::Space, true),
            b'b' => self.emit_op(RegExpOp::WordBoundary),
            b'B' => self.emit_op(RegExpOp::NotWordBoundary),
            b'n' => self.emit_char_match('\n'),
            b'r' => self.emit_char_match('\r'),
            b't' => self.emit_char_match('\t'),
            b'f' => self.emit_char_match('\u{000C}'),
            b'v' => self.emit_char_match('\u{000B}'),
            b'0' => {
                // \0 followed by octal digits is octal escape, otherwise NUL
                if let Some(d @ b'0'..=b'7') = self.peek() {
                    let mut val = u32::from(d - b'0');
                    self.advance();
                    if let Some(d2 @ b'0'..=b'7') = self.peek() {
                        val = val * 8 + u32::from(d2 - b'0');
                        self.advance();
                    }
                    if let Some(ch) = char::from_u32(val) {
                        self.emit_char_match(ch);
                    } else {
                        self.emit_char_match('\0');
                    }
                } else {
                    self.emit_char_match('\0');
                }
            }
            b'x' => {
                // Hex escape \xHH
                let h1 = self.advance().ok_or(RegExpError::UnterminatedPattern)?;
                let h2 = self.advance().ok_or(RegExpError::UnterminatedPattern)?;
                let val = hex_val(h1) * 16 + hex_val(h2);
                if let Some(ch) = char::from_u32(val) {
                    self.emit_char_match(ch);
                } else {
                    return Err(RegExpError::InvalidEscape('x'));
                }
            }
            b'u' => {
                // Unicode escape \uHHHH or \u{HHHH}
                if self.peek() == Some(b'{') {
                    self.advance();
                    let mut val = 0u32;
                    while let Some(h) = self.peek() {
                        if h == b'}' {
                            self.advance();
                            break;
                        }
                        val = val * 16 + hex_val(h);
                        self.advance();
                    }
                    if let Some(ch) = char::from_u32(val) {
                        self.emit_char_match(ch);
                    } else {
                        return Err(RegExpError::InvalidEscape('u'));
                    }
                } else {
                    let h1 = self.advance().ok_or(RegExpError::UnterminatedPattern)?;
                    let h2 = self.advance().ok_or(RegExpError::UnterminatedPattern)?;
                    let h3 = self.advance().ok_or(RegExpError::UnterminatedPattern)?;
                    let h4 = self.advance().ok_or(RegExpError::UnterminatedPattern)?;
                    let val =
                        hex_val(h1) * 4096 + hex_val(h2) * 256 + hex_val(h3) * 16 + hex_val(h4);
                    if let Some(ch) = char::from_u32(val) {
                        self.emit_char_match(ch);
                    } else {
                        return Err(RegExpError::InvalidEscape('u'));
                    }
                }
            }
            b'1'..=b'9' => {
                // Multi-digit backreference: \12 means group 12 (not \1 followed by '2')
                let mut group_num = u32::from(c - b'0');
                while let Some(d @ b'0'..=b'9') = self.peek() {
                    group_num = group_num * 10 + u32::from(d - b'0');
                    self.advance();
                }
                let group = u16::try_from(group_num).map_err(|_| RegExpError::PatternTooLarge)?;
                self.emit_op(RegExpOp::BackRef);
                self.emit_u16(group);
            }
            b'k' => {
                // Named backreference \k<name>
                if self.peek() == Some(b'<') {
                    self.advance(); // consume '<'
                    let name_start = self.pos;
                    while self.peek() != Some(b'>') {
                        if self.peek().is_none() {
                            return Err(RegExpError::UnterminatedPattern);
                        }
                        self.advance();
                    }
                    let name_end = self.pos;
                    self.advance(); // consume '>'
                    let name =
                        String::from_utf8_lossy(&self.pattern[name_start..name_end]).to_string();
                    // Find the group index for this name
                    let group_idx = self
                        .named_groups
                        .iter()
                        .find(|(n, _)| n == &name)
                        .map(|(_, idx)| *idx);
                    if let Some(idx) = group_idx {
                        self.emit_op(RegExpOp::BackRef);
                        self.emit_u16(idx);
                    } else {
                        // Forward reference to named group - emit as backref 0 (empty match)
                        self.emit_op(RegExpOp::BackRef);
                        self.emit_u16(0);
                    }
                } else {
                    self.emit_char_match('k');
                }
            }
            b'p' | b'P' if self.flags.unicode => {
                let negated = c == b'P';
                let ranges = self.parse_unicode_property_escape(negated)?;
                self.emit_property_class_ranges(&ranges)?;
            }
            b'\\' | b'/' | b'.' | b'*' | b'+' | b'?' | b'^' | b'$' | b'{' | b'}' | b'(' | b')'
            | b'[' | b']' | b'|' => {
                self.emit_char_match(c as char);
            }
            _ => {
                // Identity escape: in non-unicode mode, any character after
                // \ matches itself literally.  In unicode mode this would be
                // a SyntaxError, but we default to non-unicode.
                if self.flags.unicode {
                    return Err(RegExpError::InvalidEscape(c as char));
                }
                self.emit_char_match(c as char);
            }
        }
        Ok(())
    }

    /// Compile a character class `[...]`.
    fn compile_char_class(&mut self) -> Result<(), RegExpError> {
        self.advance(); // consume '['
        let negated = self.peek() == Some(b'^');
        if negated {
            self.advance();
        }

        let mut ranges: Vec<(u32, u32)> = Vec::new();

        // ECMAScript: `[]` is an empty character class (never matches),
        // and `[^]` matches any character (including newlines).
        if self.peek() == Some(b']') {
            self.advance();
            return self.emit_char_class_ranges(&ranges, negated);
        }

        while let Some(b) = self.peek() {
            if b == b']' {
                self.advance();
                return self.emit_char_class_ranges(&ranges, negated);
            }
            self.parse_class_atom_range_into(&mut ranges)?;
        }

        Err(RegExpError::UnterminatedCharClass)
    }

    /// Parse a class atom or range and append its code point ranges to
    /// `out`. Unlike a single-codepoint atom, a Unicode property escape
    /// produces many ranges in one step.
    fn parse_class_atom_range_into(
        &mut self,
        out: &mut Vec<(u32, u32)>,
    ) -> Result<(), RegExpError> {
        match self.parse_class_atom()? {
            ClassAtom::Char(start) => {
                if self.peek() == Some(b'-') {
                    if self.pattern.get(self.pos + 1) == Some(&b']') {
                        out.push((start, start));
                        return Ok(());
                    }
                    self.advance(); // consume '-'
                    match self.parse_class_atom()? {
                        ClassAtom::Char(end) => out.push((start, end)),
                        ClassAtom::Ranges(_) => {
                            // Property escape on right side of range is a
                            // SyntaxError per ECMAScript.
                            return Err(RegExpError::InvalidQuantifier);
                        }
                    }
                } else {
                    out.push((start, start));
                }
            }
            ClassAtom::Ranges(rs) => {
                // Property escape on left side of a range is a SyntaxError
                // per ECMAScript; otherwise the ranges are just added.
                if self.peek() == Some(b'-') && self.pattern.get(self.pos + 1) != Some(&b']') {
                    return Err(RegExpError::InvalidQuantifier);
                }
                out.extend(rs);
            }
        }
        Ok(())
    }

    /// Parse a single class atom (character, escape, or property escape).
    fn parse_class_atom(&mut self) -> Result<ClassAtom, RegExpError> {
        match self.peek() {
            None => Err(RegExpError::UnterminatedCharClass),
            Some(b'\\') => {
                self.advance();
                let c = self.advance().ok_or(RegExpError::UnterminatedPattern)?;
                match c {
                    b'd' => Ok(ClassAtom::Char(DIGIT_PLACEHOLDER)),
                    b'D' => Ok(ClassAtom::Char(NEG_DIGIT_PLACEHOLDER)),
                    b'w' => Ok(ClassAtom::Char(WORD_PLACEHOLDER)),
                    b'W' => Ok(ClassAtom::Char(NEG_WORD_PLACEHOLDER)),
                    b's' => Ok(ClassAtom::Char(SPACE_PLACEHOLDER)),
                    b'S' => Ok(ClassAtom::Char(NEG_SPACE_PLACEHOLDER)),
                    b'n' => Ok(ClassAtom::Char(u32::from(b'\n'))),
                    b'r' => Ok(ClassAtom::Char(u32::from(b'\r'))),
                    b't' => Ok(ClassAtom::Char(u32::from(b'\t'))),
                    b'f' => Ok(ClassAtom::Char(0x0C)),
                    b'v' => Ok(ClassAtom::Char(0x0B)),
                    b'0' => Ok(ClassAtom::Char(0)),
                    b'x' => {
                        let h1 = self.advance().ok_or(RegExpError::UnterminatedPattern)?;
                        let h2 = self.advance().ok_or(RegExpError::UnterminatedPattern)?;
                        Ok(ClassAtom::Char(hex_val(h1) * 16 + hex_val(h2)))
                    }
                    b'u' => {
                        if self.peek() == Some(b'{') {
                            self.advance();
                            let mut val = 0u32;
                            while let Some(h) = self.peek() {
                                if h == b'}' {
                                    self.advance();
                                    break;
                                }
                                val = val * 16 + hex_val(h);
                                self.advance();
                            }
                            Ok(ClassAtom::Char(val))
                        } else {
                            let h1 = self.advance().ok_or(RegExpError::UnterminatedPattern)?;
                            let h2 = self.advance().ok_or(RegExpError::UnterminatedPattern)?;
                            let h3 = self.advance().ok_or(RegExpError::UnterminatedPattern)?;
                            let h4 = self.advance().ok_or(RegExpError::UnterminatedPattern)?;
                            Ok(ClassAtom::Char(
                                hex_val(h1) * 4096
                                    + hex_val(h2) * 256
                                    + hex_val(h3) * 16
                                    + hex_val(h4),
                            ))
                        }
                    }
                    b'p' | b'P' if self.flags.unicode => {
                        let negated = c == b'P';
                        let ranges = self.parse_unicode_property_escape(negated)?;
                        Ok(ClassAtom::Ranges(ranges))
                    }
                    b'\\' | b'/' | b']' | b'[' | b'^' | b'-' | b'.' | b'*' | b'+' | b'?' | b'{'
                    | b'}' | b'(' | b')' | b'|' => Ok(ClassAtom::Char(u32::from(c))),
                    _ => {
                        // Identity escape in character class (non-unicode mode).
                        if self.flags.unicode {
                            return Err(RegExpError::InvalidEscape(c as char));
                        }
                        Ok(ClassAtom::Char(u32::from(c)))
                    }
                }
            }
            Some(b'-') => {
                self.advance();
                Ok(ClassAtom::Char(u32::from(b'-')))
            }
            _ => {
                let ch = self.advance_char();
                Ok(ClassAtom::Char(ch as u32))
            }
        }
    }

    /// Emit bytecode for a character class from collected ranges.
    fn emit_char_class_ranges(
        &mut self,
        ranges: &[(u32, u32)],
        negated: bool,
    ) -> Result<(), RegExpError> {
        let mut expanded: Vec<(u32, u32)> = Vec::new();
        for &(start, end) in ranges {
            expand_class_range(start, end, &mut expanded);
        }

        let op = if negated {
            RegExpOp::NegCharClass
        } else {
            RegExpOp::CharClass
        };
        self.emit_op(op);

        let count = u16::try_from(expanded.len()).map_err(|_| RegExpError::PatternTooLarge)?;
        self.emit_u16(count);
        for (s, e) in expanded {
            self.emit_u32(s);
            self.emit_u32(e);
        }
        Ok(())
    }

    /// Compile a group `(...)` or `(?:...)`.
    fn compile_group(&mut self) -> Result<(), RegExpError> {
        self.advance(); // consume '('

        let is_capturing;
        let group_index;
        let mut is_lookahead = false;
        let mut is_neg_lookahead = false;

        if self.peek() == Some(b'?') {
            self.advance();
            match self.peek() {
                Some(b':') => {
                    self.advance();
                    is_capturing = false;
                    group_index = 0;
                }
                Some(b'=') => {
                    self.advance();
                    is_capturing = false;
                    group_index = 0;
                    is_lookahead = true;
                }
                Some(b'!') => {
                    self.advance();
                    is_capturing = false;
                    group_index = 0;
                    is_neg_lookahead = true;
                }
                Some(b'<') => {
                    // Named group (?<name>...) or lookbehind (?<=...) / (?<!...)
                    self.advance();
                    match self.peek() {
                        Some(b'=') => {
                            self.advance();
                            self.compile_lookbehind(false)?;
                            return Ok(());
                        }
                        Some(b'!') => {
                            self.advance();
                            self.compile_lookbehind(true)?;
                            return Ok(());
                        }
                        _ => {
                            // Named capturing group (?<name>...)
                            // Skip the name until '>'
                            let name_start = self.pos;
                            while self.peek() != Some(b'>') {
                                if self.peek().is_none() {
                                    return Err(RegExpError::UnterminatedPattern);
                                }
                                self.advance();
                            }
                            let name_end = self.pos;
                            self.advance(); // consume '>'
                            let name = String::from_utf8_lossy(&self.pattern[name_start..name_end])
                                .to_string();
                            is_capturing = true;
                            group_index = self.capture_count;
                            self.capture_count = self
                                .capture_count
                                .checked_add(1)
                                .ok_or(RegExpError::PatternTooLarge)?;
                            self.named_groups.push((name, group_index));
                        }
                    }
                }
                _ => return Err(RegExpError::UnterminatedPattern),
            }
        } else {
            is_capturing = true;
            group_index = self.capture_count;
            self.capture_count = self
                .capture_count
                .checked_add(1)
                .ok_or(RegExpError::PatternTooLarge)?;
        }

        if is_lookahead || is_neg_lookahead {
            let op = if is_lookahead {
                RegExpOp::Lookahead
            } else {
                RegExpOp::NegLookahead
            };
            self.emit_op(op);
            let len_offset = self.current_offset();
            self.emit_i32(0); // placeholder for body length

            let body_start = self.current_offset();
            self.compile_disjunction()?;
            self.emit_op(RegExpOp::Match); // end marker for lookahead body
            let body_len = self.current_offset() - body_start;

            // Patch body length
            let bytes = (body_len as i32).to_le_bytes();
            self.bytecode[len_offset] = bytes[0];
            self.bytecode[len_offset + 1] = bytes[1];
            self.bytecode[len_offset + 2] = bytes[2];
            self.bytecode[len_offset + 3] = bytes[3];

            self.expect(b')').map_err(|_| RegExpError::UnmatchedParen)?;
            return Ok(());
        }

        if is_capturing {
            self.emit_op(RegExpOp::SaveStart);
            self.emit_u16(group_index);
        }

        self.compile_disjunction()?;

        if is_capturing {
            self.emit_op(RegExpOp::SaveEnd);
            self.emit_u16(group_index);
        }

        self.expect(b')').map_err(|_| RegExpError::UnmatchedParen)?;
        Ok(())
    }

    /// Compile a `(?<=...)` (positive) or `(?<!...)` (negative) lookbehind
    /// group after the prefix has been consumed by the caller.
    ///
    /// The body is emitted using the same forward bytecode as a normal group
    /// followed by a `Match` end marker; the executor handles the reverse
    /// matching semantics by trying every start position from 0..current and
    /// keeping only matches that end exactly at the current position.
    fn compile_lookbehind(&mut self, negated: bool) -> Result<(), RegExpError> {
        let op = if negated {
            RegExpOp::NegLookbehind
        } else {
            RegExpOp::Lookbehind
        };
        self.emit_op(op);
        let len_offset = self.current_offset();
        self.emit_i32(0); // placeholder for body length

        let body_start = self.current_offset();
        self.compile_disjunction()?;
        self.emit_op(RegExpOp::Match);
        let body_len = self.current_offset() - body_start;

        let bytes = (body_len as i32).to_le_bytes();
        self.bytecode[len_offset] = bytes[0];
        self.bytecode[len_offset + 1] = bytes[1];
        self.bytecode[len_offset + 2] = bytes[2];
        self.bytecode[len_offset + 3] = bytes[3];

        self.expect(b')').map_err(|_| RegExpError::UnmatchedParen)?;
        Ok(())
    }

    /// Compile an optional quantifier after an atom.
    fn compile_quantifier(
        &mut self,
        atom_start: usize,
        atom_end: usize,
    ) -> Result<(), RegExpError> {
        let (min, max) = match self.peek() {
            Some(b'*') => {
                self.advance();
                (0u32, u32::MAX)
            }
            Some(b'+') => {
                self.advance();
                (1, u32::MAX)
            }
            Some(b'?') => {
                self.advance();
                (0, 1)
            }
            Some(b'{') => match self.try_parse_counted_quantifier() {
                Some((min, max)) => (min, max),
                None => return Ok(()),
            },
            _ => return Ok(()),
        };

        let lazy = self.peek() == Some(b'?');
        if lazy {
            self.advance();
        }

        self.emit_quantifier(atom_start, atom_end, min, max, lazy)
    }

    /// Try to parse a counted quantifier `{n}`, `{n,}`, `{n,m}`.
    /// Returns `None` if not valid (treat `{` as literal).
    fn try_parse_counted_quantifier(&mut self) -> Option<(u32, u32)> {
        let saved_pos = self.pos;
        self.advance(); // consume '{'

        let min = match self.parse_decimal() {
            Some(v) => v,
            None => {
                self.pos = saved_pos;
                return None;
            }
        };

        match self.peek() {
            Some(b'}') => {
                self.advance();
                Some((min, min))
            }
            Some(b',') => {
                self.advance();
                if self.peek() == Some(b'}') {
                    self.advance();
                    Some((min, u32::MAX))
                } else {
                    match self.parse_decimal() {
                        Some(max) if self.peek() == Some(b'}') => {
                            self.advance();
                            if max < min {
                                self.pos = saved_pos;
                                None
                            } else {
                                Some((min, max))
                            }
                        }
                        _ => {
                            self.pos = saved_pos;
                            None
                        }
                    }
                }
            }
            _ => {
                self.pos = saved_pos;
                None
            }
        }
    }

    /// Parse a decimal number from the pattern.
    fn parse_decimal(&mut self) -> Option<u32> {
        let start = self.pos;
        while let Some(b'0'..=b'9') = self.peek() {
            self.advance();
        }
        if self.pos == start {
            return None;
        }
        let s = core::str::from_utf8(&self.pattern[start..self.pos]).ok()?;
        s.parse().ok()
    }

    /// Emit bytecode for a quantified atom.
    fn emit_quantifier(
        &mut self,
        atom_start: usize,
        atom_end: usize,
        min: u32,
        max: u32,
        lazy: bool,
    ) -> Result<(), RegExpError> {
        let atom_code: Vec<u8> = self.bytecode[atom_start..atom_end].to_vec();
        self.bytecode.truncate(atom_start);

        // Emit `min` required copies
        for _ in 0..min {
            self.bytecode.extend_from_slice(&atom_code);
        }

        if max == u32::MAX {
            self.emit_unbounded_loop(&atom_code, lazy);
        } else {
            let optional_count = max - min;
            for _ in 0..optional_count {
                self.emit_optional_copy(&atom_code, lazy);
            }
        }

        Ok(())
    }

    /// Emit an unbounded repetition loop (for `*` and `+`).
    fn emit_unbounded_loop(&mut self, atom_code: &[u8], lazy: bool) {
        let split_pos = self.current_offset();
        self.emit_op(RegExpOp::Split);

        if lazy {
            // Lazy: prefer skip (first offset = skip, second = match)
            let skip_off = self.current_offset();
            self.emit_i32(0); // placeholder
            let match_off = self.current_offset();
            self.emit_i32(0); // placeholder

            let atom_pos = self.current_offset();
            self.bytecode.extend_from_slice(atom_code);
            self.emit_op(RegExpOp::Jump);
            let jump_offset = split_pos as i32 - (self.current_offset() + 4) as i32;
            self.emit_i32(jump_offset);

            let after_loop = self.current_offset();
            self.patch_i32(skip_off, after_loop as i32 - split_pos as i32);
            self.patch_i32(match_off, atom_pos as i32 - split_pos as i32);
        } else {
            // Greedy: prefer match (first offset = match, second = skip)
            let match_off = self.current_offset();
            self.emit_i32(0);
            let skip_off = self.current_offset();
            self.emit_i32(0);

            let atom_pos = self.current_offset();
            self.bytecode.extend_from_slice(atom_code);
            self.emit_op(RegExpOp::Jump);
            let jump_offset = split_pos as i32 - (self.current_offset() + 4) as i32;
            self.emit_i32(jump_offset);

            let after_loop = self.current_offset();
            self.patch_i32(match_off, atom_pos as i32 - split_pos as i32);
            self.patch_i32(skip_off, after_loop as i32 - split_pos as i32);
        }
    }

    /// Emit an optional copy of atom code (for bounded quantifiers like `?`, `{n,m}`).
    fn emit_optional_copy(&mut self, atom_code: &[u8], lazy: bool) {
        let split_pos = self.current_offset();
        self.emit_op(RegExpOp::Split);

        if lazy {
            let skip_off = self.current_offset();
            self.emit_i32(0);
            let match_off = self.current_offset();
            self.emit_i32(0);

            let atom_pos = self.current_offset();
            self.bytecode.extend_from_slice(atom_code);

            let after = self.current_offset();
            self.patch_i32(skip_off, after as i32 - split_pos as i32);
            self.patch_i32(match_off, atom_pos as i32 - split_pos as i32);
        } else {
            let match_off = self.current_offset();
            self.emit_i32(0);
            let skip_off = self.current_offset();
            self.emit_i32(0);

            let atom_pos = self.current_offset();
            self.bytecode.extend_from_slice(atom_code);

            let after = self.current_offset();
            self.patch_i32(match_off, atom_pos as i32 - split_pos as i32);
            self.patch_i32(skip_off, after as i32 - split_pos as i32);
        }
    }

    /// Parse `\p{Name}` or `\p{Name=Value}` after the leading `\p`/`\P` has
    /// already been consumed. Returns the resolved code point ranges
    /// (inverted if `negated`).
    fn parse_unicode_property_escape(
        &mut self,
        negated: bool,
    ) -> Result<Vec<(u32, u32)>, RegExpError> {
        if self.peek() != Some(b'{') {
            return Err(RegExpError::InvalidEscape('p'));
        }
        self.advance(); // consume '{'

        let name_start = self.pos;
        while let Some(b) = self.peek() {
            if is_property_name_char(b) {
                self.advance();
            } else {
                break;
            }
        }
        let name_end = self.pos;
        let name = core::str::from_utf8(&self.pattern[name_start..name_end])
            .map_err(|_| RegExpError::InvalidEscape('p'))?;

        let value = if self.peek() == Some(b'=') {
            self.advance();
            let v_start = self.pos;
            while let Some(b) = self.peek() {
                if is_property_name_char(b) {
                    self.advance();
                } else {
                    break;
                }
            }
            let v_end = self.pos;
            Some(
                core::str::from_utf8(&self.pattern[v_start..v_end])
                    .map_err(|_| RegExpError::InvalidEscape('p'))?,
            )
        } else {
            None
        };

        if self.peek() != Some(b'}') {
            return Err(RegExpError::InvalidEscape('p'));
        }
        self.advance(); // consume '}'

        let prop = rjs_unicode::resolve_property(name, value)
            .ok_or(RegExpError::InvalidEscape('p'))?;
        let mut ranges = rjs_unicode::property_ranges(&prop);
        if negated {
            invert_ranges(&mut ranges);
        }
        Ok(ranges)
    }

    /// Emit a character class directly from a list of ranges (used by
    /// outside-class `\p{...}` / `\P{...}` escapes).
    fn emit_property_class_ranges(
        &mut self,
        ranges: &[(u32, u32)],
    ) -> Result<(), RegExpError> {
        self.emit_op(RegExpOp::CharClass);
        let count = u16::try_from(ranges.len()).map_err(|_| RegExpError::PatternTooLarge)?;
        self.emit_u16(count);
        for &(s, e) in ranges {
            self.emit_u32(s);
            self.emit_u32(e);
        }
        Ok(())
    }

    /// Emit a built-in character class (`\d`, `\w`, `\s` and their negations).
    fn emit_builtin_class(&mut self, class: BuiltinClass, negated: bool) {
        let ranges = builtin_class_ranges(class);
        let op = if negated {
            RegExpOp::NegCharClass
        } else {
            RegExpOp::CharClass
        };
        self.emit_op(op);
        self.emit_u16(ranges.len() as u16);
        for (s, e) in ranges {
            self.emit_u32(s);
            self.emit_u32(e);
        }
    }
}

/// Built-in character class type.
#[derive(Debug, Clone, Copy)]
enum BuiltinClass {
    Digit,
    Word,
    Space,
}

/// A parsed class atom: either a single codepoint or an expanded range set
/// from a property escape (`\p{...}` / `\P{...}`).
#[derive(Debug, Clone)]
enum ClassAtom {
    Char(u32),
    Ranges(Vec<(u32, u32)>),
}

/// Convert a hex digit byte to its numeric value.
fn hex_val(b: u8) -> u32 {
    match b {
        b'0'..=b'9' => u32::from(b - b'0'),
        b'a'..=b'f' => u32::from(b - b'a') + 10,
        b'A'..=b'F' => u32::from(b - b'A') + 10,
        _ => 0,
    }
}

/// Check if a byte is a valid character in a Unicode property name or value.
///
/// Mirrors QuickJS's `is_unicode_char`: `[A-Za-z0-9_]`.
fn is_property_name_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Invert a sorted list of inclusive code point ranges over
/// `[0..=0x10_FFFF]`, in place.
fn invert_ranges(ranges: &mut Vec<(u32, u32)>) {
    ranges.sort_by_key(|r| r.0);
    // Merge overlapping or adjacent ranges first so the inversion is
    // correct.
    let mut i = 0;
    while i + 1 < ranges.len() {
        if ranges[i].1.saturating_add(1) >= ranges[i + 1].0 {
            ranges[i].1 = ranges[i].1.max(ranges[i + 1].1);
            ranges.remove(i + 1);
        } else {
            i += 1;
        }
    }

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

/// Get ranges for a built-in character class.
fn builtin_class_ranges(class: BuiltinClass) -> Vec<(u32, u32)> {
    match class {
        BuiltinClass::Digit => vec![(0x30, 0x39)],
        BuiltinClass::Word => vec![
            (0x30, 0x39), // 0-9
            (0x41, 0x5A), // A-Z
            (0x5F, 0x5F), // _
            (0x61, 0x7A), // a-z
        ],
        BuiltinClass::Space => vec![
            (0x09, 0x0D), // \t \n \v \f \r
            (0x20, 0x20), // space
            (0xA0, 0xA0), // NBSP
            (0x1680, 0x1680),
            (0x2000, 0x200A),
            (0x2028, 0x2029),
            (0x202F, 0x202F),
            (0x205F, 0x205F),
            (0x3000, 0x3000),
            (0xFEFF, 0xFEFF),
        ],
    }
}

/// Expand a potentially placeholder range into real ranges.
fn expand_class_range(start: u32, end: u32, out: &mut Vec<(u32, u32)>) {
    match start {
        DIGIT_PLACEHOLDER => out.extend_from_slice(&builtin_class_ranges(BuiltinClass::Digit)),
        WORD_PLACEHOLDER => out.extend_from_slice(&builtin_class_ranges(BuiltinClass::Word)),
        SPACE_PLACEHOLDER => out.extend_from_slice(&builtin_class_ranges(BuiltinClass::Space)),
        NEG_DIGIT_PLACEHOLDER => {
            out.push((0x00, 0x2F));
            out.push((0x3A, 0x10_FFFF));
        }
        NEG_WORD_PLACEHOLDER => {
            out.push((0x00, 0x2F));
            out.push((0x3A, 0x40));
            out.push((0x5B, 0x5E));
            out.push((0x60, 0x60));
            out.push((0x7B, 0x10_FFFF));
        }
        NEG_SPACE_PLACEHOLDER => {
            out.push((0x00, 0x08));
            out.push((0x0E, 0x1F));
            out.push((0x21, 0x9F));
            out.push((0xA1, 0x167F));
            out.push((0x1681, 0x1FFF));
            out.push((0x200B, 0x2027));
            out.push((0x202A, 0x202E));
            out.push((0x2030, 0x205E));
            out.push((0x2060, 0x2FFF));
            out.push((0x3001, 0xFEFE));
            out.push((0xFF00, 0x10_FFFF));
        }
        _ => out.push((start, end)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_should_compile_empty_pattern() {
        let flags = RegExpFlags::default();
        let re = compile("", &flags).unwrap();
        assert!(re.bytecode.len() > 1);
        assert_eq!(re.capture_count, 1);
    }

    #[test]
    fn test_should_compile_literal_chars() {
        let flags = RegExpFlags::default();
        let re = compile("abc", &flags).unwrap();
        assert_eq!(re.capture_count, 1);
        assert!(re.bytecode.contains(&(RegExpOp::Char as u8)));
    }

    #[test]
    fn test_should_compile_capturing_group() {
        let flags = RegExpFlags::default();
        let re = compile("(a)", &flags).unwrap();
        assert_eq!(re.capture_count, 2);
    }

    #[test]
    fn test_should_compile_non_capturing_group() {
        let flags = RegExpFlags::default();
        let re = compile("(?:a)", &flags).unwrap();
        assert_eq!(re.capture_count, 1);
    }

    #[test]
    fn test_should_reject_unmatched_paren() {
        let flags = RegExpFlags::default();
        assert!(compile("(abc", &flags).is_err());
    }

    #[test]
    fn test_should_reject_unterminated_class() {
        let flags = RegExpFlags::default();
        assert!(compile("[abc", &flags).is_err());
    }

    #[test]
    fn test_should_reject_nothing_to_repeat() {
        let flags = RegExpFlags::default();
        assert!(compile("*", &flags).is_err());
        assert!(compile("+", &flags).is_err());
        assert!(compile("?", &flags).is_err());
    }

    #[test]
    fn test_should_compile_case_insensitive() {
        let flags = RegExpFlags {
            ignore_case: true,
            ..Default::default()
        };
        let re = compile("a", &flags).unwrap();
        assert!(re.bytecode.contains(&(RegExpOp::CharI as u8)));
    }

    #[test]
    fn test_should_compile_dot_all_mode() {
        let flags = RegExpFlags {
            dot_all: true,
            ..Default::default()
        };
        let re = compile(".", &flags).unwrap();
        assert!(re.bytecode.contains(&(RegExpOp::AnyCharNl as u8)));
    }
}
