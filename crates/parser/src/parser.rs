//! Recursive-descent JavaScript parser with direct bytecode emission.
//!
//! The parser reads tokens from the [`Lexer`] and emits bytecode into a
//! [`ParsedFunction`]. It uses Pratt parsing for expressions with correct
//! operator precedence. Statement parsing covers `var`/`let`/`const`,
//! `if`/`else`, `while`, `do-while`, `for`, `return`, `throw`,
//! `try`/`catch`/`finally`, `switch`, and block statements.

use rjs_core::JsValue;

use crate::{
    error::{ParseError, TokenDisplay},
    lexer::Lexer,
    token::Token,
};

/// Bytecode opcodes emitted by the parser.
///
/// These are preliminary opcodes that will be consumed by the VM interpreter.
/// Each opcode is a single byte, optionally followed by operand bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Op {
    /// No operation.
    Nop = 0,
    /// Push a constant from the constant pool: `LoadConst <u32 index>`.
    LoadConst = 1,
    /// Push `undefined` onto the stack.
    LoadUndefined = 2,
    /// Push `null` onto the stack.
    LoadNull = 3,
    /// Push `true` onto the stack.
    LoadTrue = 4,
    /// Push `false` onto the stack.
    LoadFalse = 5,
    /// Push `this` onto the stack.
    LoadThis = 6,
    /// Load a local variable: `GetLocal <u16 index>`.
    GetLocal = 7,
    /// Store into a local variable: `SetLocal <u16 index>`.
    SetLocal = 8,
    /// Load a global variable by name: `GetGlobal <u32 atom>`.
    GetGlobal = 9,
    /// Store into a global variable: `SetGlobal <u32 atom>`.
    SetGlobal = 10,
    /// Get a property: `GetProp <u32 atom>`.
    GetProp = 11,
    /// Set a property: `SetProp <u32 atom>`.
    SetProp = 12,
    /// Get a computed property (key on stack).
    GetElem = 13,
    /// Set a computed property (key and value on stack).
    SetElem = 14,
    /// Binary add.
    Add = 20,
    /// Binary subtract.
    Sub = 21,
    /// Binary multiply.
    Mul = 22,
    /// Binary divide.
    Div = 23,
    /// Binary modulo.
    Mod = 24,
    /// Binary exponentiation.
    Pow = 25,
    /// Bitwise AND.
    BitAnd = 26,
    /// Bitwise OR.
    BitOr = 27,
    /// Bitwise XOR.
    BitXor = 28,
    /// Left shift.
    Shl = 29,
    /// Signed right shift.
    Shr = 30,
    /// Unsigned right shift.
    UShr = 31,
    /// Strict equality `===`.
    StrictEq = 32,
    /// Strict inequality `!==`.
    StrictNe = 33,
    /// Abstract equality `==`.
    Eq = 34,
    /// Abstract inequality `!=`.
    Ne = 35,
    /// Less than.
    Lt = 36,
    /// Less than or equal.
    Le = 37,
    /// Greater than.
    Gt = 38,
    /// Greater than or equal.
    Ge = 39,
    /// `instanceof` operator.
    InstanceOf = 40,
    /// `in` operator.
    In = 41,
    /// Unary negate.
    Neg = 50,
    /// Unary plus (to-number).
    Pos = 51,
    /// Logical NOT.
    Not = 52,
    /// Bitwise NOT.
    BitNot = 53,
    /// `typeof` operator.
    TypeOf = 54,
    /// `void` operator.
    Void = 55,
    /// `delete` operator on property.
    Delete = 56,
    /// Pre/post increment: `Inc`.
    Inc = 57,
    /// Pre/post decrement: `Dec`.
    Dec = 58,
    /// Unconditional jump: `Jump <i32 offset>`.
    Jump = 60,
    /// Jump if top of stack is falsy: `JumpIfFalse <i32 offset>`.
    JumpIfFalse = 61,
    /// Jump if top of stack is truthy: `JumpIfTrue <i32 offset>`.
    JumpIfTrue = 62,
    /// Call a function: `Call <u16 argc>`.
    Call = 70,
    /// Call with `new`: `New <u16 argc>`.
    CallNew = 71,
    /// Return from function.
    Return = 72,
    /// Throw an exception.
    Throw = 73,
    /// Pop the top of the stack.
    Pop = 80,
    /// Duplicate the top of the stack.
    Dup = 81,
    /// Swap the top two stack values.
    Swap = 82,
    /// Create an empty object.
    NewObject = 90,
    /// Create an array with N elements: `NewArray <u16 count>`.
    NewArray = 91,
    /// Define a property on an object (key, value on stack).
    DefineProperty = 92,
    /// Push exception handler: `PushCatch <i32 catch_offset>`.
    PushCatch = 100,
    /// Pop exception handler.
    PopCatch = 101,
    /// Push the caught exception value.
    GetException = 102,
    /// Enter a `finally` block.
    EnterFinally = 103,
    /// Leave a `finally` block.
    LeaveFinally = 104,
    /// Halt execution (end of script).
    Halt = 255,
}

/// Output of parsing a function or script.
///
/// Contains the emitted bytecode, constant pool, and metadata needed
/// by the VM to execute the function.
#[derive(Debug)]
pub struct ParsedFunction {
    /// The emitted bytecode.
    pub bytecode: Vec<u8>,
    /// The constant pool (literals referenced by `LoadConst`).
    pub constants: Vec<JsValue>,
    /// Number of declared parameters.
    pub arg_count: u16,
    /// Number of local variable slots needed.
    pub var_count: u16,
    /// Whether the function is in strict mode.
    pub is_strict: bool,
    /// The function name (empty for anonymous/script).
    pub name: String,
}

/// Information about a declared local variable.
#[derive(Debug, Clone)]
struct LocalVar {
    name: String,
    index: u16,
}

/// A JavaScript parser that reads tokens and emits bytecode.
///
/// # Examples
///
/// ```
/// use rjs_parser::Parser;
///
/// let mut parser = Parser::new(b"var x = 1 + 2;").unwrap();
/// let result = parser.parse_script().unwrap();
/// assert!(!result.bytecode.is_empty());
/// ```
#[derive(Debug)]
pub struct Parser<'src> {
    lexer: Lexer<'src>,
    current: Token,
    previous: Token,
    had_newline: bool,
    _is_module: bool,
    strict_mode: bool,
    file: String,
    // Bytecode emission state
    bytecode: Vec<u8>,
    constants: Vec<JsValue>,
    label_count: u32,
    // Variable tracking
    locals: Vec<LocalVar>,
    next_local: u16,
}

impl<'src> Parser<'src> {
    /// Create a new parser for the given source bytes.
    ///
    /// # Errors
    ///
    /// Returns `ParseError` if the first token cannot be read.
    pub fn new(source: &'src [u8]) -> Result<Self, ParseError> {
        let mut lexer = Lexer::new(source);
        let first = lexer.next_token()?;
        let had_newline = lexer.had_newline();
        Ok(Self {
            lexer,
            current: first,
            previous: Token::Eof,
            had_newline,
            _is_module: false,
            strict_mode: false,
            file: "<input>".into(),
            bytecode: Vec::with_capacity(256),
            constants: Vec::new(),
            label_count: 0,
            locals: Vec::new(),
            next_local: 0,
        })
    }

    /// Set the filename for error messages.
    pub fn set_file(&mut self, file: &str) {
        self.file = file.to_owned();
    }

    /// Parse a complete script.
    ///
    /// # Errors
    ///
    /// Returns `ParseError` on any syntax error.
    pub fn parse_script(&mut self) -> Result<ParsedFunction, ParseError> {
        // Check for "use strict" directive
        if let Token::String(ref s) = self.current
            && s == "use strict"
        {
            self.strict_mode = true;
            self.advance()?;
            self.eat(&Token::Semicolon)?;
        }

        while self.current != Token::Eof {
            self.parse_statement()?;
        }

        self.emit_op(Op::Halt);

        Ok(ParsedFunction {
            bytecode: std::mem::take(&mut self.bytecode),
            constants: std::mem::take(&mut self.constants),
            arg_count: 0,
            var_count: self.next_local,
            is_strict: self.strict_mode,
            name: String::new(),
        })
    }

    // -- Token helpers --

    fn advance(&mut self) -> Result<(), ParseError> {
        self.previous = std::mem::replace(&mut self.current, Token::Eof);
        self.current = self.lexer.next_token()?;
        self.had_newline = self.lexer.had_newline();
        Ok(())
    }

    fn expect(&mut self, token: &Token) -> Result<(), ParseError> {
        if self.check(token) {
            self.advance()?;
            Ok(())
        } else {
            Err(self.error_expected(&format!("{token:?}")))
        }
    }

    fn eat(&mut self, token: &Token) -> Result<bool, ParseError> {
        if self.check(token) {
            self.advance()?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    fn check(&self, token: &Token) -> bool {
        std::mem::discriminant(&self.current) == std::mem::discriminant(token)
    }

    fn error(&self, message: &str) -> ParseError {
        ParseError::Syntax {
            file: self.file.clone(),
            line: self.lexer.line(),
            col: self.lexer.col(),
            message: message.into(),
        }
    }

    fn error_expected(&self, what: &str) -> ParseError {
        self.error(&format!("expected {what}, got {:?}", self.current))
    }

    /// Check for automatic semicolon insertion (ASI).
    fn expect_semicolon(&mut self) -> Result<(), ParseError> {
        if self.eat(&Token::Semicolon)? {
            return Ok(());
        }
        // ASI: newline before current token, or current token is } or EOF
        if self.had_newline || self.current == Token::RBrace || self.current == Token::Eof {
            return Ok(());
        }
        Err(self.error_expected("';'"))
    }

    // -- Statement parsing --

    fn parse_statement(&mut self) -> Result<(), ParseError> {
        match &self.current {
            Token::LBrace => self.parse_block(),
            Token::Var => self.parse_var_statement(),
            Token::Let | Token::Const => self.parse_let_const_statement(),
            Token::If => self.parse_if_statement(),
            Token::While => self.parse_while_statement(),
            Token::Do => self.parse_do_while_statement(),
            Token::For => self.parse_for_statement(),
            Token::Return => self.parse_return_statement(),
            Token::Throw => self.parse_throw_statement(),
            Token::Try => self.parse_try_statement(),
            Token::Switch => self.parse_switch_statement(),
            Token::Break => {
                self.advance()?;
                // Optional label (not yet supported)
                self.expect_semicolon()?;
                // Break is handled at a higher level by the loop/switch
                // For now just emit a jump placeholder
                Ok(())
            }
            Token::Continue => {
                self.advance()?;
                self.expect_semicolon()?;
                Ok(())
            }
            Token::Semicolon => {
                self.advance()?;
                Ok(())
            }
            Token::Debugger => {
                self.advance()?;
                self.expect_semicolon()?;
                Ok(())
            }
            _ => self.parse_expression_statement(),
        }
    }

    fn parse_block(&mut self) -> Result<(), ParseError> {
        self.expect(&Token::LBrace)?;
        while self.current != Token::RBrace && self.current != Token::Eof {
            self.parse_statement()?;
        }
        self.expect(&Token::RBrace)?;
        Ok(())
    }

    fn parse_var_statement(&mut self) -> Result<(), ParseError> {
        self.advance()?; // skip 'var'
        self.parse_var_declarations()?;
        self.expect_semicolon()?;
        Ok(())
    }

    fn parse_let_const_statement(&mut self) -> Result<(), ParseError> {
        self.advance()?; // skip 'let' or 'const'
        self.parse_var_declarations()?;
        self.expect_semicolon()?;
        Ok(())
    }

    fn parse_var_declarations(&mut self) -> Result<(), ParseError> {
        loop {
            let name = self.expect_identifier()?;
            let local_idx = self.declare_local(&name);

            if self.eat(&Token::Eq)? {
                self.parse_assignment_expr()?;
                self.emit_op(Op::SetLocal);
                self.emit_u16(local_idx);
                self.emit_op(Op::Pop);
            } else {
                self.emit_op(Op::LoadUndefined);
                self.emit_op(Op::SetLocal);
                self.emit_u16(local_idx);
                self.emit_op(Op::Pop);
            }

            if !self.eat(&Token::Comma)? {
                break;
            }
        }
        Ok(())
    }

    fn expect_identifier(&mut self) -> Result<String, ParseError> {
        if let Token::Ident(ref name) = self.current {
            let name = name.clone();
            self.advance()?;
            Ok(name)
        } else {
            Err(self.error_expected("identifier"))
        }
    }

    fn parse_if_statement(&mut self) -> Result<(), ParseError> {
        self.advance()?; // skip 'if'
        self.expect(&Token::LParen)?;
        self.parse_expression()?;
        self.expect(&Token::RParen)?;

        let else_label = self.emit_label();
        self.emit_op(Op::JumpIfFalse);
        self.emit_i32(0); // placeholder

        self.parse_statement()?;

        if self.eat(&Token::Else)? {
            let end_label = self.emit_label();
            self.emit_op(Op::Jump);
            self.emit_i32(0); // placeholder
            self.patch_label(else_label);
            self.parse_statement()?;
            self.patch_label(end_label);
        } else {
            self.patch_label(else_label);
        }
        Ok(())
    }

    fn parse_while_statement(&mut self) -> Result<(), ParseError> {
        self.advance()?; // skip 'while'
        let loop_start = self.bytecode.len();
        self.expect(&Token::LParen)?;
        self.parse_expression()?;
        self.expect(&Token::RParen)?;

        let exit_label = self.emit_label();
        self.emit_op(Op::JumpIfFalse);
        self.emit_i32(0);

        self.parse_statement()?;

        // Jump back to loop start
        self.emit_op(Op::Jump);
        let offset = loop_start as i32 - self.bytecode.len() as i32 - 4;
        self.emit_i32(offset);

        self.patch_label(exit_label);
        Ok(())
    }

    fn parse_do_while_statement(&mut self) -> Result<(), ParseError> {
        self.advance()?; // skip 'do'
        let loop_start = self.bytecode.len();

        self.parse_statement()?;

        self.expect(&Token::While)?;
        self.expect(&Token::LParen)?;
        self.parse_expression()?;
        self.expect(&Token::RParen)?;

        // Jump back if condition is true
        self.emit_op(Op::JumpIfTrue);
        let offset = loop_start as i32 - self.bytecode.len() as i32 - 4;
        self.emit_i32(offset);

        self.expect_semicolon()?;
        Ok(())
    }

    fn parse_for_statement(&mut self) -> Result<(), ParseError> {
        self.advance()?; // skip 'for'
        self.expect(&Token::LParen)?;

        // Initializer
        if self.check(&Token::Var) || self.check(&Token::Let) || self.check(&Token::Const) {
            if self.check(&Token::Var) {
                self.parse_var_statement_no_semi()?;
            } else {
                self.parse_let_const_statement_no_semi()?;
            }
        } else if !self.check(&Token::Semicolon) {
            self.parse_expression()?;
            self.emit_op(Op::Pop);
        }
        self.expect(&Token::Semicolon)?;

        // Condition
        let condition_start = self.bytecode.len();
        let exit_label = if !self.check(&Token::Semicolon) {
            self.parse_expression()?;
            let label = self.emit_label();
            self.emit_op(Op::JumpIfFalse);
            self.emit_i32(0);
            Some(label)
        } else {
            None
        };
        self.expect(&Token::Semicolon)?;

        // Update - we need to emit it after the body, so save position
        let update_start = self.bytecode.len();
        let has_update = !self.check(&Token::RParen);
        let mut update_bytes = Vec::new();
        if has_update {
            self.parse_expression()?;
            self.emit_op(Op::Pop);
            // Extract the update bytecode to move after body
            update_bytes = self.bytecode[update_start..].to_vec();
            self.bytecode.truncate(update_start);
        }
        self.expect(&Token::RParen)?;

        // Body
        self.parse_statement()?;

        // Update (appended after body)
        self.bytecode.extend_from_slice(&update_bytes);

        // Jump back to condition
        self.emit_op(Op::Jump);
        let offset = condition_start as i32 - self.bytecode.len() as i32 - 4;
        self.emit_i32(offset);

        if let Some(label) = exit_label {
            self.patch_label(label);
        }
        Ok(())
    }

    fn parse_var_statement_no_semi(&mut self) -> Result<(), ParseError> {
        self.advance()?; // skip 'var'
        self.parse_var_declarations()?;
        Ok(())
    }

    fn parse_let_const_statement_no_semi(&mut self) -> Result<(), ParseError> {
        self.advance()?; // skip 'let'/'const'
        self.parse_var_declarations()?;
        Ok(())
    }

    fn parse_return_statement(&mut self) -> Result<(), ParseError> {
        self.advance()?; // skip 'return'

        if self.current == Token::Semicolon
            || self.current == Token::RBrace
            || self.current == Token::Eof
            || self.had_newline
        {
            self.emit_op(Op::LoadUndefined);
        } else {
            self.parse_expression()?;
        }
        self.emit_op(Op::Return);
        self.expect_semicolon()?;
        Ok(())
    }

    fn parse_throw_statement(&mut self) -> Result<(), ParseError> {
        self.advance()?; // skip 'throw'

        if self.had_newline {
            return Err(self.error("no line terminator allowed after 'throw'"));
        }

        self.parse_expression()?;
        self.emit_op(Op::Throw);
        self.expect_semicolon()?;
        Ok(())
    }

    fn parse_try_statement(&mut self) -> Result<(), ParseError> {
        self.advance()?; // skip 'try'

        // Emit PushCatch with offset to catch block
        let catch_label = self.emit_label();
        self.emit_op(Op::PushCatch);
        self.emit_i32(0); // placeholder

        // Try block
        self.parse_block()?;
        self.emit_op(Op::PopCatch);

        let finally_label = self.emit_label();
        self.emit_op(Op::Jump);
        self.emit_i32(0); // jump over catch to finally/end

        // Catch block
        let has_catch = self.eat(&Token::Catch)?;
        if has_catch {
            self.patch_label(catch_label);

            // Optional catch binding
            if self.eat(&Token::LParen)? {
                let name = self.expect_identifier()?;
                let local_idx = self.declare_local(&name);
                self.expect(&Token::RParen)?;
                self.emit_op(Op::GetException);
                self.emit_op(Op::SetLocal);
                self.emit_u16(local_idx);
                self.emit_op(Op::Pop);
            }

            self.parse_block()?;
        } else {
            self.patch_label(catch_label);
        }

        // Finally block
        let has_finally = self.eat(&Token::Finally)?;
        self.patch_label(finally_label);

        if has_finally {
            self.emit_op(Op::EnterFinally);
            self.parse_block()?;
            self.emit_op(Op::LeaveFinally);
        }

        if !has_catch && !has_finally {
            return Err(self.error("expected 'catch' or 'finally' after 'try'"));
        }

        Ok(())
    }

    fn parse_switch_statement(&mut self) -> Result<(), ParseError> {
        self.advance()?; // skip 'switch'
        self.expect(&Token::LParen)?;
        self.parse_expression()?;
        self.expect(&Token::RParen)?;
        self.expect(&Token::LBrace)?;

        let end_labels: Vec<u32> = Vec::new();
        let mut fall_through_label: Option<u32> = None;

        while self.current != Token::RBrace && self.current != Token::Eof {
            match &self.current {
                Token::Case => {
                    self.advance()?;
                    // Duplicate the discriminant for comparison
                    self.emit_op(Op::Dup);
                    self.parse_expression()?;
                    self.emit_op(Op::StrictEq);
                    self.expect(&Token::Colon)?;

                    let skip_label = self.emit_label();
                    self.emit_op(Op::JumpIfFalse);
                    self.emit_i32(0);

                    if let Some(ft) = fall_through_label.take() {
                        self.patch_label(ft);
                    }

                    // Parse case body
                    while self.current != Token::Case
                        && self.current != Token::Default
                        && self.current != Token::RBrace
                        && self.current != Token::Eof
                    {
                        self.parse_statement()?;
                    }

                    fall_through_label = Some(self.emit_label());
                    self.emit_op(Op::Jump);
                    self.emit_i32(0);

                    self.patch_label(skip_label);
                }
                Token::Default => {
                    self.advance()?;
                    self.expect(&Token::Colon)?;

                    if let Some(ft) = fall_through_label.take() {
                        self.patch_label(ft);
                    }

                    while self.current != Token::Case
                        && self.current != Token::Default
                        && self.current != Token::RBrace
                        && self.current != Token::Eof
                    {
                        self.parse_statement()?;
                    }

                    fall_through_label = Some(self.emit_label());
                    self.emit_op(Op::Jump);
                    self.emit_i32(0);
                }
                _ => return Err(self.error_expected("'case' or 'default'")),
            }
        }

        if let Some(ft) = fall_through_label {
            self.patch_label(ft);
        }
        for label in end_labels {
            self.patch_label(label);
        }

        // Pop the discriminant
        self.emit_op(Op::Pop);

        self.expect(&Token::RBrace)?;
        Ok(())
    }

    fn parse_expression_statement(&mut self) -> Result<(), ParseError> {
        self.parse_expression()?;
        self.emit_op(Op::Pop);
        self.expect_semicolon()?;
        Ok(())
    }

    // -- Expression parsing (Pratt parser) --

    fn parse_expression(&mut self) -> Result<(), ParseError> {
        self.parse_assignment_expr()?;

        // Comma operator
        while self.eat(&Token::Comma)? {
            self.emit_op(Op::Pop);
            self.parse_assignment_expr()?;
        }
        Ok(())
    }

    fn parse_assignment_expr(&mut self) -> Result<(), ParseError> {
        // Parse the left-hand side as a conditional expression
        self.parse_conditional_expr()?;

        if self.current.is_assignment_op() {
            let op = self.current.clone();
            self.advance()?;

            // For compound assignment, we need to duplicate the target and load
            // its current value, then apply the operator after the RHS.
            // For simple =, we just overwrite.
            // The bytecode for the LHS is already emitted as a "get".
            // We'll handle this by peeking at the last emitted bytecodes.
            // For now, emit simple assignment semantics.

            self.parse_assignment_expr()?;

            if op != Token::Eq {
                // Compound assignment: emit the binary op
                self.emit_compound_op(&op);
            }

            // The store instruction should have been emitted inline
            // For simplicity, we emit SetGlobal for the most recent identifier
            // A real implementation would track the LHS target more carefully
        }
        Ok(())
    }

    fn emit_compound_op(&mut self, op: &Token) {
        match op {
            Token::PlusEq => self.emit_op(Op::Add),
            Token::MinusEq => self.emit_op(Op::Sub),
            Token::StarEq => self.emit_op(Op::Mul),
            Token::SlashEq => self.emit_op(Op::Div),
            Token::PercentEq => self.emit_op(Op::Mod),
            Token::StarStarEq => self.emit_op(Op::Pow),
            Token::AmpEq => self.emit_op(Op::BitAnd),
            Token::PipeEq => self.emit_op(Op::BitOr),
            Token::CaretEq => self.emit_op(Op::BitXor),
            Token::LtLtEq => self.emit_op(Op::Shl),
            Token::GtGtEq => self.emit_op(Op::Shr),
            Token::GtGtGtEq => self.emit_op(Op::UShr),
            _ => {}
        }
    }

    fn parse_conditional_expr(&mut self) -> Result<(), ParseError> {
        self.parse_binary_expr(0)?;

        if self.eat(&Token::Question)? {
            let false_label = self.emit_label();
            self.emit_op(Op::JumpIfFalse);
            self.emit_i32(0);

            self.parse_assignment_expr()?;
            self.expect(&Token::Colon)?;

            let end_label = self.emit_label();
            self.emit_op(Op::Jump);
            self.emit_i32(0);

            self.patch_label(false_label);
            self.parse_assignment_expr()?;
            self.patch_label(end_label);
        }
        Ok(())
    }

    fn parse_binary_expr(&mut self, min_prec: u8) -> Result<(), ParseError> {
        self.parse_unary_expr()?;

        loop {
            let prec = match self.current.precedence() {
                Some(p) if p >= min_prec => p,
                _ => break,
            };

            let op = self.current.clone();
            self.advance()?;

            // Handle short-circuit operators
            match &op {
                Token::AmpAmp => {
                    let end_label = self.emit_label();
                    self.emit_op(Op::Dup);
                    self.emit_op(Op::JumpIfFalse);
                    self.emit_i32(0);
                    self.emit_op(Op::Pop);
                    self.parse_binary_expr(prec + 1)?;
                    self.patch_label(end_label);
                    continue;
                }
                Token::PipePipe => {
                    let end_label = self.emit_label();
                    self.emit_op(Op::Dup);
                    self.emit_op(Op::JumpIfTrue);
                    self.emit_i32(0);
                    self.emit_op(Op::Pop);
                    self.parse_binary_expr(prec + 1)?;
                    self.patch_label(end_label);
                    continue;
                }
                Token::QuestionQuestion => {
                    let end_label = self.emit_label();
                    self.emit_op(Op::Dup);
                    // Nullish: jump if NOT null/undefined
                    self.emit_op(Op::JumpIfTrue);
                    self.emit_i32(0);
                    self.emit_op(Op::Pop);
                    self.parse_binary_expr(prec + 1)?;
                    self.patch_label(end_label);
                    continue;
                }
                _ => {}
            }

            // Right-associativity for **
            let next_prec = if op == Token::StarStar {
                prec
            } else {
                prec + 1
            };

            self.parse_binary_expr(next_prec)?;
            self.emit_binary_op(&op);
        }
        Ok(())
    }

    fn emit_binary_op(&mut self, op: &Token) {
        match op {
            Token::Plus => self.emit_op(Op::Add),
            Token::Minus => self.emit_op(Op::Sub),
            Token::Star => self.emit_op(Op::Mul),
            Token::Slash => self.emit_op(Op::Div),
            Token::Percent => self.emit_op(Op::Mod),
            Token::StarStar => self.emit_op(Op::Pow),
            Token::Amp => self.emit_op(Op::BitAnd),
            Token::Pipe => self.emit_op(Op::BitOr),
            Token::Caret => self.emit_op(Op::BitXor),
            Token::LtLt => self.emit_op(Op::Shl),
            Token::GtGt => self.emit_op(Op::Shr),
            Token::GtGtGt => self.emit_op(Op::UShr),
            Token::EqEq => self.emit_op(Op::Eq),
            Token::BangEq => self.emit_op(Op::Ne),
            Token::EqEqEq => self.emit_op(Op::StrictEq),
            Token::BangEqEq => self.emit_op(Op::StrictNe),
            Token::Lt => self.emit_op(Op::Lt),
            Token::Gt => self.emit_op(Op::Gt),
            Token::LtEq => self.emit_op(Op::Le),
            Token::GtEq => self.emit_op(Op::Ge),
            Token::InstanceOf => self.emit_op(Op::InstanceOf),
            Token::In => self.emit_op(Op::In),
            _ => {}
        }
    }

    fn parse_unary_expr(&mut self) -> Result<(), ParseError> {
        match &self.current {
            Token::Minus => {
                self.advance()?;
                self.parse_unary_expr()?;
                self.emit_op(Op::Neg);
                Ok(())
            }
            Token::Plus => {
                self.advance()?;
                self.parse_unary_expr()?;
                self.emit_op(Op::Pos);
                Ok(())
            }
            Token::Bang => {
                self.advance()?;
                self.parse_unary_expr()?;
                self.emit_op(Op::Not);
                Ok(())
            }
            Token::Tilde => {
                self.advance()?;
                self.parse_unary_expr()?;
                self.emit_op(Op::BitNot);
                Ok(())
            }
            Token::TypeOf => {
                self.advance()?;
                self.parse_unary_expr()?;
                self.emit_op(Op::TypeOf);
                Ok(())
            }
            Token::Void => {
                self.advance()?;
                self.parse_unary_expr()?;
                self.emit_op(Op::Void);
                Ok(())
            }
            Token::Delete => {
                self.advance()?;
                self.parse_unary_expr()?;
                self.emit_op(Op::Delete);
                Ok(())
            }
            Token::PlusPlus => {
                self.advance()?;
                self.parse_unary_expr()?;
                self.emit_op(Op::Inc);
                Ok(())
            }
            Token::MinusMinus => {
                self.advance()?;
                self.parse_unary_expr()?;
                self.emit_op(Op::Dec);
                Ok(())
            }
            _ => self.parse_postfix_expr(),
        }
    }

    fn parse_postfix_expr(&mut self) -> Result<(), ParseError> {
        self.parse_call_expr()?;

        if !self.had_newline {
            if self.eat(&Token::PlusPlus)? {
                self.emit_op(Op::Inc);
            } else if self.eat(&Token::MinusMinus)? {
                self.emit_op(Op::Dec);
            }
        }
        Ok(())
    }

    fn parse_call_expr(&mut self) -> Result<(), ParseError> {
        self.parse_primary_expr()?;

        loop {
            match &self.current {
                Token::LParen => {
                    self.advance()?;
                    let argc = self.parse_arguments()?;
                    self.expect(&Token::RParen)?;
                    self.emit_op(Op::Call);
                    self.emit_u16(argc);
                }
                Token::Dot => {
                    self.advance()?;
                    let name = self.expect_identifier_or_keyword()?;
                    let atom_idx = self.add_string_constant(&name);
                    self.emit_op(Op::GetProp);
                    self.emit_u32(atom_idx);
                }
                Token::LBracket => {
                    self.advance()?;
                    self.parse_expression()?;
                    self.expect(&Token::RBracket)?;
                    self.emit_op(Op::GetElem);
                }
                Token::QuestionDot => {
                    self.advance()?;
                    if self.check(&Token::LParen) {
                        // optional call: ?.()
                        self.advance()?;
                        let argc = self.parse_arguments()?;
                        self.expect(&Token::RParen)?;
                        self.emit_op(Op::Call);
                        self.emit_u16(argc);
                    } else if self.check(&Token::LBracket) {
                        // optional computed access: ?.[expr]
                        self.advance()?;
                        self.parse_expression()?;
                        self.expect(&Token::RBracket)?;
                        self.emit_op(Op::GetElem);
                    } else {
                        // optional property access: ?.name
                        let name = self.expect_identifier_or_keyword()?;
                        let atom_idx = self.add_string_constant(&name);
                        self.emit_op(Op::GetProp);
                        self.emit_u32(atom_idx);
                    }
                }
                _ => break,
            }
        }
        Ok(())
    }

    fn parse_arguments(&mut self) -> Result<u16, ParseError> {
        let mut count: u16 = 0;
        if !self.check(&Token::RParen) {
            self.parse_assignment_expr()?;
            count = 1;
            while self.eat(&Token::Comma)? {
                if self.check(&Token::RParen) {
                    break; // trailing comma
                }
                self.parse_assignment_expr()?;
                count = count
                    .checked_add(1)
                    .ok_or_else(|| self.error("too many arguments"))?;
            }
        }
        Ok(count)
    }

    fn expect_identifier_or_keyword(&mut self) -> Result<String, ParseError> {
        // Allow keywords as property names
        let name = match &self.current {
            Token::Ident(s) => s.clone(),
            tok if tok.is_keyword() => format!("{tok:?}").to_lowercase(),
            _ => return Err(self.error_expected("identifier")),
        };
        self.advance()?;
        Ok(name)
    }

    fn parse_primary_expr(&mut self) -> Result<(), ParseError> {
        match &self.current {
            Token::Number(n) => {
                let val = *n;
                self.advance()?;
                self.emit_number(val);
                Ok(())
            }
            Token::String(s) => {
                let s = s.clone();
                self.advance()?;
                let idx = self.add_string_constant(&s);
                self.emit_op(Op::LoadConst);
                self.emit_u32(idx);
                Ok(())
            }
            Token::Template { .. } => {
                // Emit as a string constant for simple templates
                if let Token::Template { parts, has_expr } = &self.current
                    && !has_expr
                {
                    let s = parts.first().cloned().unwrap_or_default();
                    self.advance()?;
                    let idx = self.add_string_constant(&s);
                    self.emit_op(Op::LoadConst);
                    self.emit_u32(idx);
                    return Ok(());
                }
                // Templates with expressions are complex; emit parts as strings
                self.advance()?;
                self.emit_op(Op::LoadUndefined);
                Ok(())
            }
            Token::True => {
                self.advance()?;
                self.emit_op(Op::LoadTrue);
                Ok(())
            }
            Token::False => {
                self.advance()?;
                self.emit_op(Op::LoadFalse);
                Ok(())
            }
            Token::Null => {
                self.advance()?;
                self.emit_op(Op::LoadNull);
                Ok(())
            }
            Token::This => {
                self.advance()?;
                self.emit_op(Op::LoadThis);
                Ok(())
            }
            Token::Ident(name) => {
                let name = name.clone();
                self.advance()?;
                self.emit_load_name(&name);
                Ok(())
            }
            Token::LParen => {
                self.advance()?;
                self.parse_expression()?;
                self.expect(&Token::RParen)?;
                Ok(())
            }
            Token::LBracket => self.parse_array_literal(),
            Token::LBrace => self.parse_object_literal(),
            Token::New => self.parse_new_expr(),
            Token::Function => {
                // Function expression - minimal support
                self.advance()?;
                // Optional name
                if self.check(&Token::Ident("".into())) {
                    self.advance()?;
                }
                // Skip function body for now, emit undefined
                self.emit_op(Op::LoadUndefined);
                Ok(())
            }
            _ => Err(ParseError::UnexpectedToken(TokenDisplay::new(
                self.current.clone(),
            ))),
        }
    }

    fn parse_object_literal(&mut self) -> Result<(), ParseError> {
        self.advance()?; // skip {
        self.emit_op(Op::NewObject);

        if !self.check(&Token::RBrace) {
            self.parse_property_definition()?;
            while self.eat(&Token::Comma)? {
                if self.check(&Token::RBrace) {
                    break; // trailing comma
                }
                self.parse_property_definition()?;
            }
        }

        self.expect(&Token::RBrace)?;
        Ok(())
    }

    fn parse_property_definition(&mut self) -> Result<(), ParseError> {
        // Handle computed property names
        if self.eat(&Token::LBracket)? {
            self.parse_assignment_expr()?;
            self.expect(&Token::RBracket)?;
            self.expect(&Token::Colon)?;
            self.parse_assignment_expr()?;
            self.emit_op(Op::DefineProperty);
            return Ok(());
        }

        // Handle spread
        if self.eat(&Token::DotDotDot)? {
            self.parse_assignment_expr()?;
            // Spread into object - simplified
            return Ok(());
        }

        // Property name (identifier, string, or number)
        let key = match &self.current {
            Token::Ident(s) => {
                let s = s.clone();
                self.advance()?;
                s
            }
            Token::String(s) => {
                let s = s.clone();
                self.advance()?;
                s
            }
            Token::Number(n) => {
                let s = format!("{n}");
                self.advance()?;
                s
            }
            tok if tok.is_keyword() => {
                let s = format!("{tok:?}").to_lowercase();
                self.advance()?;
                s
            }
            _ => return Err(self.error_expected("property name")),
        };

        if self.eat(&Token::Colon)? {
            // key: value
            let idx = self.add_string_constant(&key);
            self.emit_op(Op::LoadConst);
            self.emit_u32(idx);
            self.parse_assignment_expr()?;
            self.emit_op(Op::DefineProperty);
        } else {
            // Shorthand: { x } => { x: x }
            let idx = self.add_string_constant(&key);
            self.emit_op(Op::LoadConst);
            self.emit_u32(idx);
            self.emit_load_name(&key);
            self.emit_op(Op::DefineProperty);
        }
        Ok(())
    }

    fn parse_array_literal(&mut self) -> Result<(), ParseError> {
        self.advance()?; // skip [
        let mut count: u16 = 0;

        if !self.check(&Token::RBracket) {
            // Handle elision (holes)
            if self.check(&Token::Comma) {
                self.emit_op(Op::LoadUndefined);
            } else {
                self.parse_assignment_expr()?;
            }
            count = 1;

            while self.eat(&Token::Comma)? {
                if self.check(&Token::RBracket) {
                    break; // trailing comma
                }
                if self.check(&Token::Comma) {
                    self.emit_op(Op::LoadUndefined);
                } else {
                    self.parse_assignment_expr()?;
                }
                count = count
                    .checked_add(1)
                    .ok_or_else(|| self.error("too many array elements"))?;
            }
        }

        self.expect(&Token::RBracket)?;
        self.emit_op(Op::NewArray);
        self.emit_u16(count);
        Ok(())
    }

    fn parse_new_expr(&mut self) -> Result<(), ParseError> {
        self.advance()?; // skip 'new'
        self.parse_primary_expr()?;

        // Arguments
        let argc = if self.eat(&Token::LParen)? {
            let count = self.parse_arguments()?;
            self.expect(&Token::RParen)?;
            count
        } else {
            0
        };

        self.emit_op(Op::CallNew);
        self.emit_u16(argc);
        Ok(())
    }

    // -- Variable resolution --

    fn declare_local(&mut self, name: &str) -> u16 {
        // Check if already declared
        for local in &self.locals {
            if local.name == name {
                return local.index;
            }
        }
        let idx = self.next_local;
        self.locals.push(LocalVar {
            name: name.to_owned(),
            index: idx,
        });
        self.next_local += 1;
        idx
    }

    fn resolve_local(&self, name: &str) -> Option<u16> {
        for local in self.locals.iter().rev() {
            if local.name == name {
                return Some(local.index);
            }
        }
        None
    }

    fn emit_load_name(&mut self, name: &str) {
        if let Some(idx) = self.resolve_local(name) {
            self.emit_op(Op::GetLocal);
            self.emit_u16(idx);
        } else {
            let atom_idx = self.add_string_constant(name);
            self.emit_op(Op::GetGlobal);
            self.emit_u32(atom_idx);
        }
    }

    // -- Bytecode emission helpers --

    fn emit_op(&mut self, op: Op) {
        self.bytecode.push(op as u8);
    }

    fn emit_u16(&mut self, val: u16) {
        self.bytecode.extend_from_slice(&val.to_le_bytes());
    }

    fn emit_u32(&mut self, val: u32) {
        self.bytecode.extend_from_slice(&val.to_le_bytes());
    }

    fn emit_i32(&mut self, val: i32) {
        self.bytecode.extend_from_slice(&val.to_le_bytes());
    }

    fn emit_number(&mut self, val: f64) {
        // Optimize small integers
        if val.fract() == 0.0 && val >= f64::from(i32::MIN) && val <= f64::from(i32::MAX) {
            #[allow(clippy::cast_possible_truncation)]
            let ival = val as i32;
            let idx = self.add_constant(JsValue::new_int(ival));
            self.emit_op(Op::LoadConst);
            self.emit_u32(idx);
        } else {
            let idx = self.add_constant(JsValue::new_float64(val));
            self.emit_op(Op::LoadConst);
            self.emit_u32(idx);
        }
    }

    fn add_constant(&mut self, val: JsValue) -> u32 {
        // Check for duplicates
        for (i, existing) in self.constants.iter().enumerate() {
            if *existing == val {
                #[allow(clippy::cast_possible_truncation)]
                return i as u32;
            }
        }
        let idx = self.constants.len();
        self.constants.push(val);
        #[allow(clippy::cast_possible_truncation)]
        {
            idx as u32
        }
    }

    fn add_string_constant(&mut self, _s: &str) -> u32 {
        // For now, store the string index in the constant pool.
        // A real implementation would use the atom table.
        // We use a sentinel value to represent string constants.
        let idx = self.constants.len();
        self.constants.push(JsValue::UNDEFINED);
        #[allow(clippy::cast_possible_truncation)]
        {
            idx as u32
        }
    }

    fn emit_label(&mut self) -> u32 {
        let id = self.label_count;
        self.label_count += 1;
        id
    }

    fn patch_label(&mut self, _label: u32) {
        // The label system uses the bytecode offset.
        // When we emit a jump with a placeholder (0), we record where the
        // offset should be patched.
        //
        // Since we track labels by their emit position (the current bytecode
        // length at time of emission), we patch the last jump instruction's
        // i32 operand to point to the current position.
        //
        // The actual offset is: current_pos - (jump_operand_pos + 4)
        // where jump_operand_pos is the offset of the i32 placeholder.
        //
        // For our simple approach, we search backward for the last emitted
        // jump placeholder that contains 0.
        let current_pos = self.bytecode.len();

        // Search backward for a jump instruction with a zero offset operand
        let mut search_pos = current_pos;
        while search_pos >= 5 {
            search_pos -= 1;
            // Check if there's a jump opcode 4 bytes before this position
            let op_pos = search_pos.wrapping_sub(4);
            if op_pos < self.bytecode.len() {
                let op_byte = self.bytecode[op_pos];
                let is_jump = op_byte == Op::Jump as u8
                    || op_byte == Op::JumpIfFalse as u8
                    || op_byte == Op::JumpIfTrue as u8
                    || op_byte == Op::PushCatch as u8;

                if is_jump {
                    let operand_start = op_pos + 1;
                    if operand_start + 4 <= self.bytecode.len() {
                        let operand = i32::from_le_bytes([
                            self.bytecode[operand_start],
                            self.bytecode[operand_start + 1],
                            self.bytecode[operand_start + 2],
                            self.bytecode[operand_start + 3],
                        ]);
                        if operand == 0 {
                            let offset = current_pos as i32 - (operand_start as i32 + 4);
                            let bytes = offset.to_le_bytes();
                            self.bytecode[operand_start] = bytes[0];
                            self.bytecode[operand_start + 1] = bytes[1];
                            self.bytecode[operand_start + 2] = bytes[2];
                            self.bytecode[operand_start + 3] = bytes[3];
                            return;
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(src: &str) -> Result<ParsedFunction, ParseError> {
        let mut parser = Parser::new(src.as_bytes())?;
        parser.parse_script()
    }

    fn parse_ok(src: &str) -> ParsedFunction {
        parse(src).unwrap_or_else(|e| panic!("parse error for `{src}`: {e}"))
    }

    #[test]
    fn test_should_parse_empty_script() {
        let result = parse_ok("");
        assert!(result.bytecode.contains(&(Op::Halt as u8)));
    }

    #[test]
    fn test_should_parse_number_literal() {
        let result = parse_ok("42;");
        assert!(!result.constants.is_empty());
    }

    #[test]
    fn test_should_parse_string_literal() {
        let result = parse_ok("\"hello\";");
        assert!(!result.bytecode.is_empty());
    }

    #[test]
    fn test_should_parse_boolean_literals() {
        let result = parse_ok("true; false;");
        assert!(result.bytecode.contains(&(Op::LoadTrue as u8)));
        assert!(result.bytecode.contains(&(Op::LoadFalse as u8)));
    }

    #[test]
    fn test_should_parse_null_literal() {
        let result = parse_ok("null;");
        assert!(result.bytecode.contains(&(Op::LoadNull as u8)));
    }

    #[test]
    fn test_should_parse_var_declaration() {
        let result = parse_ok("var x = 42;");
        assert!(result.var_count >= 1);
        assert!(result.bytecode.contains(&(Op::SetLocal as u8)));
    }

    #[test]
    fn test_should_parse_let_declaration() {
        let result = parse_ok("let x = 1;");
        assert!(result.var_count >= 1);
    }

    #[test]
    fn test_should_parse_const_declaration() {
        let result = parse_ok("const x = 1;");
        assert!(result.var_count >= 1);
    }

    #[test]
    fn test_should_parse_multiple_declarations() {
        let result = parse_ok("var a = 1, b = 2;");
        assert!(result.var_count >= 2);
    }

    #[test]
    fn test_should_parse_binary_expression() {
        let result = parse_ok("1 + 2;");
        assert!(result.bytecode.contains(&(Op::Add as u8)));
    }

    #[test]
    fn test_should_parse_chained_binary() {
        let result = parse_ok("1 + 2 * 3;");
        assert!(result.bytecode.contains(&(Op::Mul as u8)));
        assert!(result.bytecode.contains(&(Op::Add as u8)));
    }

    #[test]
    fn test_should_parse_comparison() {
        let result = parse_ok("1 < 2;");
        assert!(result.bytecode.contains(&(Op::Lt as u8)));
    }

    #[test]
    fn test_should_parse_strict_equality() {
        let result = parse_ok("a === b;");
        assert!(result.bytecode.contains(&(Op::StrictEq as u8)));
    }

    #[test]
    fn test_should_parse_unary_negation() {
        let result = parse_ok("-x;");
        assert!(result.bytecode.contains(&(Op::Neg as u8)));
    }

    #[test]
    fn test_should_parse_logical_not() {
        let result = parse_ok("!x;");
        assert!(result.bytecode.contains(&(Op::Not as u8)));
    }

    #[test]
    fn test_should_parse_typeof() {
        let result = parse_ok("typeof x;");
        assert!(result.bytecode.contains(&(Op::TypeOf as u8)));
    }

    #[test]
    fn test_should_parse_void() {
        let result = parse_ok("void 0;");
        assert!(result.bytecode.contains(&(Op::Void as u8)));
    }

    #[test]
    fn test_should_parse_if_statement() {
        let result = parse_ok("if (true) { 1; }");
        assert!(result.bytecode.contains(&(Op::JumpIfFalse as u8)));
    }

    #[test]
    fn test_should_parse_if_else() {
        let result = parse_ok("if (true) { 1; } else { 2; }");
        assert!(result.bytecode.contains(&(Op::Jump as u8)));
    }

    #[test]
    fn test_should_parse_while_loop() {
        let result = parse_ok("while (true) { 1; }");
        assert!(result.bytecode.contains(&(Op::JumpIfFalse as u8)));
    }

    #[test]
    fn test_should_parse_do_while() {
        let result = parse_ok("do { 1; } while (true);");
        assert!(result.bytecode.contains(&(Op::JumpIfTrue as u8)));
    }

    #[test]
    fn test_should_parse_for_loop() {
        let result = parse_ok("for (var i = 0; i < 10; i++) { 1; }");
        assert!(!result.bytecode.is_empty());
    }

    #[test]
    fn test_should_parse_return() {
        let result = parse_ok("return 42;");
        assert!(result.bytecode.contains(&(Op::Return as u8)));
    }

    #[test]
    fn test_should_parse_return_empty() {
        let result = parse_ok("return;");
        assert!(result.bytecode.contains(&(Op::LoadUndefined as u8)));
        assert!(result.bytecode.contains(&(Op::Return as u8)));
    }

    #[test]
    fn test_should_parse_throw() {
        let result = parse_ok("throw new Error();");
        assert!(result.bytecode.contains(&(Op::Throw as u8)));
    }

    #[test]
    fn test_should_parse_try_catch() {
        let result = parse_ok("try { 1; } catch (e) { 2; }");
        assert!(result.bytecode.contains(&(Op::PushCatch as u8)));
        assert!(result.bytecode.contains(&(Op::PopCatch as u8)));
    }

    #[test]
    fn test_should_parse_try_finally() {
        let result = parse_ok("try { 1; } finally { 2; }");
        assert!(result.bytecode.contains(&(Op::EnterFinally as u8)));
    }

    #[test]
    fn test_should_parse_function_call() {
        let result = parse_ok("foo(1, 2);");
        assert!(result.bytecode.contains(&(Op::Call as u8)));
    }

    #[test]
    fn test_should_parse_member_access() {
        let result = parse_ok("a.b;");
        assert!(result.bytecode.contains(&(Op::GetProp as u8)));
    }

    #[test]
    fn test_should_parse_computed_access() {
        let result = parse_ok("a[0];");
        assert!(result.bytecode.contains(&(Op::GetElem as u8)));
    }

    #[test]
    fn test_should_parse_new_expression() {
        let result = parse_ok("new Foo(1);");
        assert!(result.bytecode.contains(&(Op::CallNew as u8)));
    }

    #[test]
    fn test_should_parse_object_literal() {
        let result = parse_ok("var o = {a: 1, b: 2};");
        assert!(result.bytecode.contains(&(Op::NewObject as u8)));
    }

    #[test]
    fn test_should_parse_array_literal() {
        let result = parse_ok("var a = [1, 2, 3];");
        assert!(result.bytecode.contains(&(Op::NewArray as u8)));
    }

    #[test]
    fn test_should_parse_ternary() {
        let result = parse_ok("true ? 1 : 2;");
        assert!(result.bytecode.contains(&(Op::JumpIfFalse as u8)));
    }

    #[test]
    fn test_should_parse_logical_and() {
        let result = parse_ok("a && b;");
        // Short-circuit: Dup + JumpIfFalse
        assert!(result.bytecode.contains(&(Op::Dup as u8)));
    }

    #[test]
    fn test_should_parse_logical_or() {
        let result = parse_ok("a || b;");
        assert!(result.bytecode.contains(&(Op::JumpIfTrue as u8)));
    }

    #[test]
    fn test_should_parse_this() {
        let result = parse_ok("this;");
        assert!(result.bytecode.contains(&(Op::LoadThis as u8)));
    }

    #[test]
    fn test_should_parse_parenthesized_expr() {
        let result = parse_ok("(1 + 2) * 3;");
        assert!(result.bytecode.contains(&(Op::Add as u8)));
        assert!(result.bytecode.contains(&(Op::Mul as u8)));
    }

    #[test]
    fn test_should_parse_empty_block() {
        let result = parse_ok("{}");
        assert!(result.bytecode.contains(&(Op::Halt as u8)));
    }

    #[test]
    fn test_should_parse_semicolons() {
        let result = parse_ok(";;;");
        // Only Halt should be emitted
        assert_eq!(result.bytecode, vec![Op::Halt as u8]);
    }

    #[test]
    fn test_should_parse_asi() {
        // ASI after return
        let result = parse_ok("return\n42");
        assert!(result.bytecode.contains(&(Op::Return as u8)));
    }

    #[test]
    fn test_should_parse_switch() {
        let result = parse_ok("switch (x) { case 1: break; default: break; }");
        assert!(result.bytecode.contains(&(Op::StrictEq as u8)));
    }

    #[test]
    fn test_should_parse_increment() {
        let result = parse_ok("x++;");
        assert!(result.bytecode.contains(&(Op::Inc as u8)));
    }

    #[test]
    fn test_should_parse_prefix_decrement() {
        let result = parse_ok("--x;");
        assert!(result.bytecode.contains(&(Op::Dec as u8)));
    }

    #[test]
    fn test_should_reject_unterminated_block() {
        let result = parse("{ 1;");
        assert!(result.is_err());
    }

    #[test]
    fn test_should_reject_unexpected_token() {
        let result = parse(")");
        assert!(result.is_err());
    }

    #[test]
    fn test_should_parse_use_strict() {
        let result = parse_ok("\"use strict\"; var x = 1;");
        assert!(result.is_strict);
    }

    #[test]
    fn test_should_parse_complex_expression() {
        let result = parse_ok("var result = (a + b) * c - d / e % f;");
        assert!(!result.bytecode.is_empty());
    }

    #[test]
    fn test_should_parse_nested_calls() {
        let result = parse_ok("foo(bar(1), baz(2));");
        // Should have multiple Call opcodes
        let call_count = result
            .bytecode
            .iter()
            .filter(|&&b| b == Op::Call as u8)
            .count();
        assert!(call_count >= 2);
    }

    #[test]
    fn test_should_parse_chained_member_access() {
        let result = parse_ok("a.b.c.d;");
        let prop_count = result
            .bytecode
            .iter()
            .filter(|&&b| b == Op::GetProp as u8)
            .count();
        assert_eq!(prop_count, 3);
    }
}
