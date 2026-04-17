//! Backtracking NFA executor for compiled regular expressions.
//!
//! Executes bytecode produced by the compiler against an input string.
//! Includes a step limit to protect against catastrophic backtracking (ReDoS).

use crate::{CompiledRegExp, MatchResult, compiler::RegExpOp};

/// Maximum number of execution steps before aborting (ReDoS protection).
///
/// Property-escape test262 tests exercise regexes against strings containing
/// every Unicode code point (~2 million), so the cap has to scale roughly
/// with input size. For truly catastrophic backtracking the match still
/// bails out quickly because each backtrack entry costs multiple steps.
const MAX_STEPS: u64 = 50_000_000;

/// Execute a compiled regex against an input string.
///
/// Searches for a match starting at or after byte offset `start`.
/// Returns a `MatchResult` indicating whether a match was found and
/// providing capture group positions.
///
/// # Examples
///
/// ```
/// use rjs_regexp::{compile, exec, RegExpFlags};
/// let re = compile("hello", &RegExpFlags::default()).unwrap();
/// let result = exec(&re, "say hello world", 0);
/// assert!(result.matched);
/// assert_eq!(result.captures[0], Some((4, 9)));
/// ```
pub fn exec(re: &CompiledRegExp, input: &str, start: usize) -> MatchResult {
    let input_bytes = input.as_bytes();
    let num_captures = re.capture_count as usize;

    // Try matching at each character boundary starting from `start`
    let mut pos = start;
    while pos <= input_bytes.len() {
        let mut vm = Vm::new(&re.bytecode, input, num_captures);
        if vm.run(pos) {
            return MatchResult {
                matched: true,
                captures: vm.captures,
                end_index: vm.end_pos,
            };
        }
        // Advance to next character boundary
        if pos < input_bytes.len() {
            pos += char_len_at(input_bytes, pos);
        } else {
            break;
        }
    }

    MatchResult {
        matched: false,
        captures: vec![None; num_captures],
        end_index: start,
    }
}

/// Get the UTF-8 byte length of the character starting at `pos`.
fn char_len_at(bytes: &[u8], pos: usize) -> usize {
    match bytes.get(pos) {
        Some(b) if *b < 0x80 => 1,
        Some(b) if *b < 0xE0 => 2,
        Some(b) if *b < 0xF0 => 3,
        Some(_) => 4,
        None => 1,
    }
}

/// Get the character and its byte length at position `pos` in a byte slice.
fn char_at(input: &str, pos: usize) -> Option<(char, usize)> {
    if pos >= input.len() {
        return None;
    }
    let bytes = input.as_bytes();
    let len = char_len_at(bytes, pos);
    let end = (pos + len).min(input.len());
    let slice = &bytes[pos..end];
    core::str::from_utf8(slice)
        .ok()
        .and_then(|s| s.chars().next())
        .map(|c| (c, len))
}

/// Backtracking state saved on the stack.
#[derive(Debug, Clone)]
struct SavedState {
    pc: usize,
    pos: usize,
    captures: Vec<Option<(usize, usize)>>,
}

/// Virtual machine for regex execution.
#[derive(Debug)]
struct Vm<'a> {
    bytecode: &'a [u8],
    input: &'a str,
    captures: Vec<Option<(usize, usize)>>,
    end_pos: usize,
    steps: u64,
    /// When set, the `Match` opcode only succeeds if the current position
    /// equals this byte offset. Used by lookbehind to find a body match
    /// that ends exactly at the lookbehind anchor.
    match_end_target: Option<usize>,
}

impl<'a> Vm<'a> {
    fn new(bytecode: &'a [u8], input: &'a str, num_captures: usize) -> Self {
        Self {
            bytecode,
            input,
            captures: vec![None; num_captures],
            end_pos: 0,
            steps: 0,
            match_end_target: None,
        }
    }

    /// Run the VM starting at input position `start_pos`.
    fn run(&mut self, start_pos: usize) -> bool {
        let mut stack: Vec<SavedState> = Vec::new();
        let mut pc = 0usize;
        let mut pos = start_pos;

        loop {
            self.steps += 1;
            if self.steps > MAX_STEPS {
                return false;
            }

            if pc >= self.bytecode.len() {
                return false;
            }

            let op = self.bytecode[pc];
            match op {
                x if x == RegExpOp::Match as u8 => {
                    if let Some(target) = self.match_end_target
                        && pos != target
                    {
                        // Lookbehind body did not consume up to anchor — backtrack
                        // to try alternative paths inside the body.
                        if !self.backtrack(&mut stack, &mut pc, &mut pos) {
                            return false;
                        }
                        continue;
                    }
                    self.end_pos = pos;
                    return true;
                }
                x if x == RegExpOp::Char as u8 => {
                    let cp = self.read_u32(pc + 1);
                    pc += 5;
                    match char_at(self.input, pos) {
                        Some((c, len)) if c as u32 == cp => pos += len,
                        _ => {
                            if !self.backtrack(&mut stack, &mut pc, &mut pos) {
                                return false;
                            }
                        }
                    }
                }
                x if x == RegExpOp::CharI as u8 => {
                    let cp = self.read_u32(pc + 1);
                    pc += 5;
                    match char_at(self.input, pos) {
                        Some((c, len)) if chars_equal_ignore_case(c, cp) => pos += len,
                        _ => {
                            if !self.backtrack(&mut stack, &mut pc, &mut pos) {
                                return false;
                            }
                        }
                    }
                }
                x if x == RegExpOp::AnyChar as u8 => {
                    pc += 1;
                    match char_at(self.input, pos) {
                        Some((c, len)) if !is_line_terminator(c) => pos += len,
                        _ => {
                            if !self.backtrack(&mut stack, &mut pc, &mut pos) {
                                return false;
                            }
                        }
                    }
                }
                x if x == RegExpOp::AnyCharNl as u8 => {
                    pc += 1;
                    match char_at(self.input, pos) {
                        Some((_, len)) => pos += len,
                        None => {
                            if !self.backtrack(&mut stack, &mut pc, &mut pos) {
                                return false;
                            }
                        }
                    }
                }
                x if x == RegExpOp::CharClass as u8 || x == RegExpOp::NegCharClass as u8 => {
                    let negated = x == RegExpOp::NegCharClass as u8;
                    let count = self.read_u16(pc + 1) as usize;
                    let ranges_start = pc + 3;
                    pc = ranges_start + count * 8;

                    match char_at(self.input, pos) {
                        Some((c, len)) => {
                            let in_class = self.char_in_class(c as u32, ranges_start, count);
                            if in_class != negated {
                                pos += len;
                            } else if !self.backtrack(&mut stack, &mut pc, &mut pos) {
                                return false;
                            }
                        }
                        None => {
                            if !self.backtrack(&mut stack, &mut pc, &mut pos) {
                                return false;
                            }
                        }
                    }
                }
                x if x == RegExpOp::LineStart as u8 => {
                    pc += 1;
                    if pos != 0
                        && !self.is_after_line_terminator(pos)
                        && !self.backtrack(&mut stack, &mut pc, &mut pos)
                    {
                        return false;
                    }
                }
                x if x == RegExpOp::LineEnd as u8 => {
                    pc += 1;
                    if pos != self.input.len()
                        && !self.is_before_line_terminator(pos)
                        && !self.backtrack(&mut stack, &mut pc, &mut pos)
                    {
                        return false;
                    }
                }
                x if x == RegExpOp::WordBoundary as u8 => {
                    pc += 1;
                    if !self.is_word_boundary(pos) && !self.backtrack(&mut stack, &mut pc, &mut pos)
                    {
                        return false;
                    }
                }
                x if x == RegExpOp::NotWordBoundary as u8 => {
                    pc += 1;
                    if self.is_word_boundary(pos) && !self.backtrack(&mut stack, &mut pc, &mut pos)
                    {
                        return false;
                    }
                }
                x if x == RegExpOp::Split as u8 => {
                    let offset_a = self.read_i32(pc + 1);
                    let offset_b = self.read_i32(pc + 5);

                    // Save second branch for backtracking
                    let target_b = (pc as i64 + i64::from(offset_b)) as usize;
                    stack.push(SavedState {
                        pc: target_b,
                        pos,
                        captures: self.captures.clone(),
                    });

                    // Take first branch
                    pc = (pc as i64 + i64::from(offset_a)) as usize;
                }
                x if x == RegExpOp::Jump as u8 => {
                    let offset = self.read_i32(pc + 1);
                    pc = (pc as i64 + 1 + 4 + i64::from(offset)) as usize;
                }
                x if x == RegExpOp::SaveStart as u8 => {
                    let group = self.read_u16(pc + 1) as usize;
                    pc += 3;
                    if group < self.captures.len() {
                        // Save start position; keep existing end if any
                        let end = self.captures[group].map(|(_, e)| e).unwrap_or(pos);
                        self.captures[group] = Some((pos, end));
                    }
                }
                x if x == RegExpOp::SaveEnd as u8 => {
                    let group = self.read_u16(pc + 1) as usize;
                    pc += 3;
                    if group < self.captures.len() {
                        let start = self.captures[group].map(|(s, _)| s).unwrap_or(pos);
                        self.captures[group] = Some((start, pos));
                    }
                }
                x if x == RegExpOp::BackRef as u8 => {
                    let group = self.read_u16(pc + 1) as usize;
                    pc += 3;
                    if let Some(Some((gs, ge))) = self.captures.get(group) {
                        let gs = *gs;
                        let ge = *ge;
                        let captured = &self.input.as_bytes()[gs..ge];
                        let remaining = &self.input.as_bytes()[pos..];
                        if remaining.starts_with(captured) {
                            pos += captured.len();
                        } else if !self.backtrack(&mut stack, &mut pc, &mut pos) {
                            return false;
                        }
                    }
                    // If group not yet captured, backreference matches empty string (per spec)
                }
                x if x == RegExpOp::Lookahead as u8 || x == RegExpOp::NegLookahead as u8 => {
                    let negated = x == RegExpOp::NegLookahead as u8;
                    let body_len = self.read_i32(pc + 1) as usize;
                    let body_start = pc + 5;
                    let after_lookahead = body_start + body_len;

                    // Run the lookahead body in a sub-VM to avoid disturbing
                    // the current backtracking stack and captures.
                    let body_bytecode = &self.bytecode[body_start..body_start + body_len];
                    let mut sub_vm = Vm::new(body_bytecode, self.input, self.captures.len());
                    sub_vm.captures = self.captures.clone();
                    sub_vm.steps = self.steps;
                    let matched = sub_vm.run(pos);
                    self.steps = sub_vm.steps;

                    if matched != negated {
                        // For positive lookahead, preserve any captures set inside
                        if !negated {
                            self.captures = sub_vm.captures;
                        }
                        pc = after_lookahead;
                    } else if !self.backtrack(&mut stack, &mut pc, &mut pos) {
                        return false;
                    }
                }
                x if x == RegExpOp::Lookbehind as u8 || x == RegExpOp::NegLookbehind as u8 => {
                    let negated = x == RegExpOp::NegLookbehind as u8;
                    let body_len = self.read_i32(pc + 1) as usize;
                    let body_start = pc + 5;
                    let after_lookbehind = body_start + body_len;

                    // Lookbehind is implemented by running the body forward at
                    // every possible start position 0..=pos and accepting only
                    // matches that end exactly at `pos`. This is O(N * body)
                    // but spec-correct and avoids needing a reverse executor.
                    let body_bytecode = &self.bytecode[body_start..body_start + body_len];
                    let mut found_captures: Option<Vec<Option<(usize, usize)>>> = None;
                    let input_bytes = self.input.as_bytes();
                    let mut start = 0usize;
                    'lb: loop {
                        let mut sub_vm = Vm::new(body_bytecode, self.input, self.captures.len());
                        sub_vm.captures = self.captures.clone();
                        sub_vm.steps = self.steps;
                        sub_vm.match_end_target = Some(pos);
                        let matched = sub_vm.run(start);
                        self.steps = sub_vm.steps;
                        if matched && sub_vm.end_pos == pos {
                            found_captures = Some(sub_vm.captures);
                            break 'lb;
                        }
                        if start >= pos {
                            break;
                        }
                        if start < input_bytes.len() {
                            start += char_len_at(input_bytes, start);
                        } else {
                            break;
                        }
                    }

                    let found = found_captures.is_some();
                    if found != negated {
                        if let Some(c) = found_captures
                            && !negated
                        {
                            self.captures = c;
                        }
                        pc = after_lookbehind;
                    } else if !self.backtrack(&mut stack, &mut pc, &mut pos) {
                        return false;
                    }
                }
                _ => return false, // Unknown opcode
            }
        }
    }

    fn read_u16(&self, offset: usize) -> u16 {
        let bytes: [u8; 2] = [self.bytecode[offset], self.bytecode[offset + 1]];
        u16::from_le_bytes(bytes)
    }

    fn read_u32(&self, offset: usize) -> u32 {
        let bytes: [u8; 4] = [
            self.bytecode[offset],
            self.bytecode[offset + 1],
            self.bytecode[offset + 2],
            self.bytecode[offset + 3],
        ];
        u32::from_le_bytes(bytes)
    }

    fn read_i32(&self, offset: usize) -> i32 {
        let bytes: [u8; 4] = [
            self.bytecode[offset],
            self.bytecode[offset + 1],
            self.bytecode[offset + 2],
            self.bytecode[offset + 3],
        ];
        i32::from_le_bytes(bytes)
    }

    /// Check if a codepoint is in a character class defined by ranges in bytecode.
    fn char_in_class(&self, cp: u32, ranges_start: usize, count: usize) -> bool {
        for i in 0..count {
            let offset = ranges_start + i * 8;
            let start = self.read_u32(offset);
            let end = self.read_u32(offset + 4);
            if cp >= start && cp <= end {
                return true;
            }
        }
        false
    }

    /// Backtrack to the most recent saved state.
    fn backtrack(&mut self, stack: &mut Vec<SavedState>, pc: &mut usize, pos: &mut usize) -> bool {
        if let Some(state) = stack.pop() {
            *pc = state.pc;
            *pos = state.pos;
            self.captures = state.captures;
            true
        } else {
            false
        }
    }

    /// Check if position is after a line terminator.
    fn is_after_line_terminator(&self, pos: usize) -> bool {
        if pos == 0 {
            return false;
        }
        // Check previous character
        let bytes = self.input.as_bytes();
        // Simple check for common case
        if pos > 0 && bytes[pos - 1] == b'\n' {
            return true;
        }
        // Check for CR, LS, PS by looking back
        let prev = prev_char(self.input, pos);
        prev.is_some_and(is_line_terminator)
    }

    /// Check if position is before a line terminator.
    fn is_before_line_terminator(&self, pos: usize) -> bool {
        char_at(self.input, pos).is_some_and(|(c, _)| is_line_terminator(c))
    }

    /// Check if position is at a word boundary.
    fn is_word_boundary(&self, pos: usize) -> bool {
        let before = if pos == 0 {
            false
        } else {
            prev_char(self.input, pos).is_some_and(is_word_char)
        };
        let after = char_at(self.input, pos).is_some_and(|(c, _)| is_word_char(c));
        before != after
    }
}

/// Get the character immediately before `pos` in the string.
fn prev_char(input: &str, pos: usize) -> Option<char> {
    if pos == 0 {
        return None;
    }
    let bytes = input.as_bytes();
    // Walk back to find start of previous UTF-8 character
    let mut start = pos - 1;
    while start > 0 && bytes[start] & 0xC0 == 0x80 {
        start -= 1;
    }
    char_at(input, start).map(|(c, _)| c)
}

/// Check if a character is a word character (`[a-zA-Z0-9_]`).
fn is_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Check if a character is a line terminator.
fn is_line_terminator(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

/// Case-insensitive character comparison.
fn chars_equal_ignore_case(c: char, cp: u32) -> bool {
    if c as u32 == cp {
        return true;
    }
    // Compare lowercased versions
    let target = char::from_u32(cp);
    match target {
        Some(t) => {
            let c_lower = c.to_lowercase().next();
            let t_lower = t.to_lowercase().next();
            c_lower == t_lower
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{RegExpFlags, compiler::compile};

    #[test]
    fn test_should_match_at_start() {
        let re = compile("abc", &RegExpFlags::default()).unwrap();
        let result = exec(&re, "abcdef", 0);
        assert!(result.matched);
        assert_eq!(result.end_index, 3);
    }

    #[test]
    fn test_should_match_in_middle() {
        let re = compile("bc", &RegExpFlags::default()).unwrap();
        let result = exec(&re, "abcdef", 0);
        assert!(result.matched);
        assert_eq!(result.captures[0], Some((1, 3)));
    }

    #[test]
    fn test_should_not_match_before_start() {
        let re = compile("ab", &RegExpFlags::default()).unwrap();
        let result = exec(&re, "xaby", 2);
        assert!(!result.matched);
    }

    #[test]
    fn test_should_handle_empty_input() {
        let re = compile("a", &RegExpFlags::default()).unwrap();
        let result = exec(&re, "", 0);
        assert!(!result.matched);
    }

    #[test]
    fn test_should_handle_unicode_chars() {
        let re = compile("ñ", &RegExpFlags::default()).unwrap();
        let result = exec(&re, "señor", 0);
        assert!(result.matched);
    }

    #[test]
    fn test_should_respect_step_limit() {
        // This test verifies the step limit doesn't cause a panic
        let re = compile("(a+)+b", &RegExpFlags::default()).unwrap();
        let input = "a".repeat(30);
        let result = exec(&re, &input, 0);
        assert!(!result.matched);
    }
}
