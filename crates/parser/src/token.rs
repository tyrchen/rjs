//! JavaScript token types for the lexer and parser.
//!
//! Defines all token variants produced by the lexer, including literals,
//! keywords, operators, and punctuation. Provides helper methods for
//! classification and operator precedence used by the Pratt parser.

use std::fmt;

/// All JavaScript token types.
///
/// Covers ES2024 keywords, all operators, punctuation, and literal forms
/// including numbers, strings, template literals, and regular expressions.
#[derive(Clone, PartialEq)]
pub enum Token {
    // -- Literals --
    /// A numeric literal (decimal, hex, octal, binary, float).
    Number(f64),
    /// A legacy octal literal (e.g. `010`). Forbidden in strict mode.
    LegacyOctal(f64),
    /// A BigInt literal, stored as its string representation.
    BigInt(String),
    /// A string literal (single or double quoted).
    String(String),
    /// A template literal with no substitutions: `` `text` ``.
    /// `cooked` is the processed string, or `None` for invalid escapes
    /// (only valid in tagged templates; untagged must raise a syntax error).
    TemplateNoSub {
        /// The escape-processed string, or `None` for invalid escapes.
        cooked: Option<String>,
        /// The raw source text (escapes preserved literally).
        raw: String,
    },
    /// Head of a template literal with expressions: `` `text${ ``.
    /// `cooked` is `None` when an invalid escape is present (tagged template revision).
    TemplateHead {
        /// The escape-processed string, or `None` for invalid escapes.
        cooked: Option<String>,
        /// The raw source text.
        raw: String,
    },
    /// Middle part of a template literal: `}text${`.
    TemplateMiddle {
        /// The escape-processed string, or `None` for invalid escapes.
        cooked: Option<String>,
        /// The raw source text.
        raw: String,
    },
    /// Tail of a template literal: `` }text` ``.
    TemplateTail {
        /// The escape-processed string, or `None` for invalid escapes.
        cooked: Option<String>,
        /// The raw source text.
        raw: String,
    },
    /// A regular expression literal with pattern and flags.
    RegExp {
        /// The pattern between `/` delimiters.
        pattern: String,
        /// The flags following the closing `/`.
        flags: String,
    },

    // -- Identifiers --
    /// An identifier (variable name, property name, etc.).
    Ident(String),
    /// A reserved word spelled with Unicode escapes (e.g. `bre\u0061k`).
    /// Valid as a property name but NOT as a `BindingIdentifier` or
    /// `IdentifierReference`.
    EscapedReserved(String),
    /// A private name (`#name`).
    PrivateName(String),

    // -- Keywords (all ES2024) --
    /// `break`
    Break,
    /// `case`
    Case,
    /// `catch`
    Catch,
    /// `continue`
    Continue,
    /// `debugger`
    Debugger,
    /// `default`
    Default,
    /// `delete`
    Delete,
    /// `do`
    Do,
    /// `else`
    Else,
    /// `finally`
    Finally,
    /// `for`
    For,
    /// `function`
    Function,
    /// `if`
    If,
    /// `in`
    In,
    /// `instanceof`
    InstanceOf,
    /// `new`
    New,
    /// `return`
    Return,
    /// `switch`
    Switch,
    /// `this`
    This,
    /// `throw`
    Throw,
    /// `try`
    Try,
    /// `typeof`
    TypeOf,
    /// `var`
    Var,
    /// `void`
    Void,
    /// `while`
    While,
    /// `with`
    With,

    // -- Strict mode / contextual keywords --
    /// `let`
    Let,
    /// `const`
    Const,
    /// `class`
    Class,
    /// `extends`
    Extends,
    /// `super`
    Super,
    /// `export`
    Export,
    /// `import`
    Import,
    /// `yield`
    Yield,
    /// `await`
    Await,
    /// `of`
    Of,
    /// `as`
    As,
    /// `from`
    From,
    /// `get`
    Get,
    /// `set`
    Set,
    /// `static`
    Static,
    /// `async`
    Async,
    /// `meta`
    Meta,
    /// `null`
    Null,
    /// `true`
    True,
    /// `false`
    False,

    // -- Operators --
    /// `+`
    Plus,
    /// `-`
    Minus,
    /// `*`
    Star,
    /// `/`
    Slash,
    /// `%`
    Percent,
    /// `**`
    StarStar,
    /// `++`
    PlusPlus,
    /// `--`
    MinusMinus,
    /// `&`
    Amp,
    /// `|`
    Pipe,
    /// `^`
    Caret,
    /// `~`
    Tilde,
    /// `<<`
    LtLt,
    /// `>>`
    GtGt,
    /// `>>>`
    GtGtGt,
    /// `<`
    Lt,
    /// `>`
    Gt,
    /// `<=`
    LtEq,
    /// `>=`
    GtEq,
    /// `==`
    EqEq,
    /// `!=`
    BangEq,
    /// `===`
    EqEqEq,
    /// `!==`
    BangEqEq,
    /// `&&`
    AmpAmp,
    /// `||`
    PipePipe,
    /// `??`
    QuestionQuestion,
    /// `!`
    Bang,
    /// `?`
    Question,
    /// `?.`
    QuestionDot,

    // -- Assignment operators --
    /// `=`
    Eq,
    /// `+=`
    PlusEq,
    /// `-=`
    MinusEq,
    /// `*=`
    StarEq,
    /// `/=`
    SlashEq,
    /// `%=`
    PercentEq,
    /// `**=`
    StarStarEq,
    /// `&=`
    AmpEq,
    /// `|=`
    PipeEq,
    /// `^=`
    CaretEq,
    /// `<<=`
    LtLtEq,
    /// `>>=`
    GtGtEq,
    /// `>>>=`
    GtGtGtEq,
    /// `&&=`
    AmpAmpEq,
    /// `||=`
    PipePipeEq,
    /// `??=`
    QuestionQuestionEq,

    // -- Punctuation --
    /// `(`
    LParen,
    /// `)`
    RParen,
    /// `[`
    LBracket,
    /// `]`
    RBracket,
    /// `{`
    LBrace,
    /// `}`
    RBrace,
    /// `.`
    Dot,
    /// `...`
    DotDotDot,
    /// `,`
    Comma,
    /// `;`
    Semicolon,
    /// `:`
    Colon,
    /// `=>`
    Arrow,

    // -- Special --
    /// End of file.
    Eof,
}

impl Token {
    /// Returns `true` if this token is a JavaScript keyword.
    pub fn is_keyword(&self) -> bool {
        matches!(
            self,
            Self::Break
                | Self::Case
                | Self::Catch
                | Self::Continue
                | Self::Debugger
                | Self::Default
                | Self::Delete
                | Self::Do
                | Self::Else
                | Self::Finally
                | Self::For
                | Self::Function
                | Self::If
                | Self::In
                | Self::InstanceOf
                | Self::New
                | Self::Return
                | Self::Switch
                | Self::This
                | Self::Throw
                | Self::Try
                | Self::TypeOf
                | Self::Var
                | Self::Void
                | Self::While
                | Self::With
                | Self::Let
                | Self::Const
                | Self::Class
                | Self::Extends
                | Self::Super
                | Self::Export
                | Self::Import
                | Self::Yield
                | Self::Await
                | Self::Async
                | Self::Static
                | Self::Null
                | Self::True
                | Self::False
        )
    }

    /// Returns `true` if this token is an assignment operator.
    pub fn is_assignment_op(&self) -> bool {
        matches!(
            self,
            Self::Eq
                | Self::PlusEq
                | Self::MinusEq
                | Self::StarEq
                | Self::SlashEq
                | Self::PercentEq
                | Self::StarStarEq
                | Self::AmpEq
                | Self::PipeEq
                | Self::CaretEq
                | Self::LtLtEq
                | Self::GtGtEq
                | Self::GtGtGtEq
                | Self::AmpAmpEq
                | Self::PipePipeEq
                | Self::QuestionQuestionEq
        )
    }

    /// Returns `true` if this token is a binary operator.
    pub fn is_binary_op(&self) -> bool {
        self.precedence().is_some()
    }

    /// Returns the binding power (precedence) for Pratt parsing, if this token
    /// is a binary operator.
    ///
    /// Higher values bind tighter. Returns `None` for non-binary-operator
    /// tokens.
    pub fn precedence(&self) -> Option<u8> {
        match self {
            Self::PipePipe => Some(4),
            Self::AmpAmp => Some(5),
            Self::QuestionQuestion => Some(4),
            Self::Pipe => Some(6),
            Self::Caret => Some(7),
            Self::Amp => Some(8),
            Self::EqEq | Self::BangEq | Self::EqEqEq | Self::BangEqEq => Some(9),
            Self::Lt | Self::Gt | Self::LtEq | Self::GtEq | Self::InstanceOf | Self::In => Some(10),
            Self::LtLt | Self::GtGt | Self::GtGtGt => Some(11),
            Self::Plus | Self::Minus => Some(12),
            Self::Star | Self::Slash | Self::Percent => Some(13),
            Self::StarStar => Some(14),
            _ => None,
        }
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Number(n) => write!(f, "Number({n})"),
            Self::LegacyOctal(n) => write!(f, "LegacyOctal({n})"),
            Self::BigInt(s) => write!(f, "BigInt({s})"),
            Self::String(s) => write!(f, "String({s:?})"),
            Self::TemplateNoSub { cooked, raw } => {
                write!(f, "TemplateNoSub(cooked={cooked:?}, raw={raw:?})")
            }
            Self::TemplateHead { cooked, raw } => {
                write!(f, "TemplateHead(cooked={cooked:?}, raw={raw:?})")
            }
            Self::TemplateMiddle { cooked, raw } => {
                write!(f, "TemplateMiddle(cooked={cooked:?}, raw={raw:?})")
            }
            Self::TemplateTail { cooked, raw } => {
                write!(f, "TemplateTail(cooked={cooked:?}, raw={raw:?})")
            }
            Self::RegExp { pattern, flags } => write!(f, "RegExp(/{pattern}/{flags})"),
            Self::Ident(s) => write!(f, "Ident({s})"),
            Self::EscapedReserved(s) => write!(f, "EscapedReserved({s})"),
            Self::PrivateName(s) => write!(f, "PrivateName(#{s})"),
            Self::Break => write!(f, "Break"),
            Self::Case => write!(f, "Case"),
            Self::Catch => write!(f, "Catch"),
            Self::Continue => write!(f, "Continue"),
            Self::Debugger => write!(f, "Debugger"),
            Self::Default => write!(f, "Default"),
            Self::Delete => write!(f, "Delete"),
            Self::Do => write!(f, "Do"),
            Self::Else => write!(f, "Else"),
            Self::Finally => write!(f, "Finally"),
            Self::For => write!(f, "For"),
            Self::Function => write!(f, "Function"),
            Self::If => write!(f, "If"),
            Self::In => write!(f, "In"),
            Self::InstanceOf => write!(f, "InstanceOf"),
            Self::New => write!(f, "New"),
            Self::Return => write!(f, "Return"),
            Self::Switch => write!(f, "Switch"),
            Self::This => write!(f, "This"),
            Self::Throw => write!(f, "Throw"),
            Self::Try => write!(f, "Try"),
            Self::TypeOf => write!(f, "TypeOf"),
            Self::Var => write!(f, "Var"),
            Self::Void => write!(f, "Void"),
            Self::While => write!(f, "While"),
            Self::With => write!(f, "With"),
            Self::Let => write!(f, "Let"),
            Self::Const => write!(f, "Const"),
            Self::Class => write!(f, "Class"),
            Self::Extends => write!(f, "Extends"),
            Self::Super => write!(f, "Super"),
            Self::Export => write!(f, "Export"),
            Self::Import => write!(f, "Import"),
            Self::Yield => write!(f, "Yield"),
            Self::Await => write!(f, "Await"),
            Self::Of => write!(f, "Of"),
            Self::As => write!(f, "As"),
            Self::From => write!(f, "From"),
            Self::Get => write!(f, "Get"),
            Self::Set => write!(f, "Set"),
            Self::Static => write!(f, "Static"),
            Self::Async => write!(f, "Async"),
            Self::Meta => write!(f, "Meta"),
            Self::Null => write!(f, "Null"),
            Self::True => write!(f, "True"),
            Self::False => write!(f, "False"),
            Self::Plus => write!(f, "+"),
            Self::Minus => write!(f, "-"),
            Self::Star => write!(f, "*"),
            Self::Slash => write!(f, "/"),
            Self::Percent => write!(f, "%"),
            Self::StarStar => write!(f, "**"),
            Self::PlusPlus => write!(f, "++"),
            Self::MinusMinus => write!(f, "--"),
            Self::Amp => write!(f, "&"),
            Self::Pipe => write!(f, "|"),
            Self::Caret => write!(f, "^"),
            Self::Tilde => write!(f, "~"),
            Self::LtLt => write!(f, "<<"),
            Self::GtGt => write!(f, ">>"),
            Self::GtGtGt => write!(f, ">>>"),
            Self::Lt => write!(f, "<"),
            Self::Gt => write!(f, ">"),
            Self::LtEq => write!(f, "<="),
            Self::GtEq => write!(f, ">="),
            Self::EqEq => write!(f, "=="),
            Self::BangEq => write!(f, "!="),
            Self::EqEqEq => write!(f, "==="),
            Self::BangEqEq => write!(f, "!=="),
            Self::AmpAmp => write!(f, "&&"),
            Self::PipePipe => write!(f, "||"),
            Self::QuestionQuestion => write!(f, "??"),
            Self::Bang => write!(f, "!"),
            Self::Question => write!(f, "?"),
            Self::QuestionDot => write!(f, "?."),
            Self::Eq => write!(f, "="),
            Self::PlusEq => write!(f, "+="),
            Self::MinusEq => write!(f, "-="),
            Self::StarEq => write!(f, "*="),
            Self::SlashEq => write!(f, "/="),
            Self::PercentEq => write!(f, "%="),
            Self::StarStarEq => write!(f, "**="),
            Self::AmpEq => write!(f, "&="),
            Self::PipeEq => write!(f, "|="),
            Self::CaretEq => write!(f, "^="),
            Self::LtLtEq => write!(f, "<<="),
            Self::GtGtEq => write!(f, ">>="),
            Self::GtGtGtEq => write!(f, ">>>="),
            Self::AmpAmpEq => write!(f, "&&="),
            Self::PipePipeEq => write!(f, "||="),
            Self::QuestionQuestionEq => write!(f, "??="),
            Self::LParen => write!(f, "("),
            Self::RParen => write!(f, ")"),
            Self::LBracket => write!(f, "["),
            Self::RBracket => write!(f, "]"),
            Self::LBrace => write!(f, "{{"),
            Self::RBrace => write!(f, "}}"),
            Self::Dot => write!(f, "."),
            Self::DotDotDot => write!(f, "..."),
            Self::Comma => write!(f, ","),
            Self::Semicolon => write!(f, ";"),
            Self::Colon => write!(f, ":"),
            Self::Arrow => write!(f, "=>"),
            Self::Eof => write!(f, "EOF"),
        }
    }
}

/// Look up a keyword from an identifier string.
///
/// Returns the keyword token if the string is a reserved word,
/// otherwise returns `None`.
pub fn lookup_keyword(s: &str) -> Option<Token> {
    match s {
        "break" => Some(Token::Break),
        "case" => Some(Token::Case),
        "catch" => Some(Token::Catch),
        "continue" => Some(Token::Continue),
        "debugger" => Some(Token::Debugger),
        "default" => Some(Token::Default),
        "delete" => Some(Token::Delete),
        "do" => Some(Token::Do),
        "else" => Some(Token::Else),
        "finally" => Some(Token::Finally),
        "for" => Some(Token::For),
        "function" => Some(Token::Function),
        "if" => Some(Token::If),
        "in" => Some(Token::In),
        "instanceof" => Some(Token::InstanceOf),
        "new" => Some(Token::New),
        "return" => Some(Token::Return),
        "switch" => Some(Token::Switch),
        "this" => Some(Token::This),
        "throw" => Some(Token::Throw),
        "try" => Some(Token::Try),
        "typeof" => Some(Token::TypeOf),
        "var" => Some(Token::Var),
        "void" => Some(Token::Void),
        "while" => Some(Token::While),
        "with" => Some(Token::With),
        "let" => Some(Token::Let),
        "const" => Some(Token::Const),
        "class" => Some(Token::Class),
        "extends" => Some(Token::Extends),
        "super" => Some(Token::Super),
        "export" => Some(Token::Export),
        "import" => Some(Token::Import),
        "yield" => Some(Token::Yield),
        "await" => Some(Token::Await),
        "of" => Some(Token::Of),
        "as" => Some(Token::As),
        "from" => Some(Token::From),
        "get" => Some(Token::Get),
        "set" => Some(Token::Set),
        "static" => Some(Token::Static),
        "async" => Some(Token::Async),
        "meta" => Some(Token::Meta),
        "null" => Some(Token::Null),
        "true" => Some(Token::True),
        "false" => Some(Token::False),
        _ => None,
    }
}

/// Returns `true` if the identifier string is a reserved word that cannot
/// be used as a binding or identifier reference, even when spelled with
/// unicode escape sequences.
///
/// This covers the always-reserved keywords per ES2024 §12.6.2.
/// Contextual keywords like `yield`, `await`, `let` are NOT included
/// because their restrictions depend on parser context.
pub fn is_reserved_word(s: &str) -> bool {
    matches!(
        s,
        "break"
            | "case"
            | "catch"
            | "continue"
            | "debugger"
            | "default"
            | "delete"
            | "do"
            | "else"
            | "finally"
            | "for"
            | "function"
            | "if"
            | "in"
            | "instanceof"
            | "new"
            | "return"
            | "switch"
            | "this"
            | "throw"
            | "try"
            | "typeof"
            | "var"
            | "void"
            | "while"
            | "with"
            | "class"
            | "const"
            | "extends"
            | "super"
            | "export"
            | "import"
            | "null"
            | "true"
            | "false"
            | "enum"
    )
}

/// Returns `true` if the identifier string is a strict-mode-only reserved
/// word per ES2024 §12.6.2.2. These words are valid identifiers in sloppy
/// mode but reserved in strict mode.
pub fn is_strict_mode_reserved_word(s: &str) -> bool {
    matches!(
        s,
        "implements"
            | "interface"
            | "package"
            | "private"
            | "protected"
            | "public"
            | "static"
            | "let"
            | "yield"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_should_identify_keywords() {
        assert!(Token::Break.is_keyword());
        assert!(Token::Const.is_keyword());
        assert!(Token::Async.is_keyword());
        assert!(!Token::Plus.is_keyword());
        assert!(!Token::Ident("foo".into()).is_keyword());
    }

    #[test]
    fn test_should_identify_assignment_operators() {
        assert!(Token::Eq.is_assignment_op());
        assert!(Token::PlusEq.is_assignment_op());
        assert!(Token::StarStarEq.is_assignment_op());
        assert!(Token::QuestionQuestionEq.is_assignment_op());
        assert!(!Token::Plus.is_assignment_op());
        assert!(!Token::EqEq.is_assignment_op());
    }

    #[test]
    fn test_should_identify_binary_operators() {
        assert!(Token::Plus.is_binary_op());
        assert!(Token::Star.is_binary_op());
        assert!(Token::AmpAmp.is_binary_op());
        assert!(Token::In.is_binary_op());
        assert!(!Token::Bang.is_binary_op());
        assert!(!Token::Eq.is_binary_op());
    }

    #[test]
    fn test_should_return_correct_precedence() {
        // Multiplication binds tighter than addition
        assert!(Token::Star.precedence() > Token::Plus.precedence());
        // Exponentiation binds tightest
        assert!(Token::StarStar.precedence() > Token::Star.precedence());
        // Comparison < shift
        assert!(Token::Lt.precedence() < Token::LtLt.precedence());
        // Logical OR is lowest
        assert!(Token::PipePipe.precedence() < Token::AmpAmp.precedence());
    }

    #[test]
    fn test_should_lookup_keywords() {
        assert_eq!(lookup_keyword("break"), Some(Token::Break));
        assert_eq!(lookup_keyword("const"), Some(Token::Const));
        assert_eq!(lookup_keyword("async"), Some(Token::Async));
        assert_eq!(lookup_keyword("null"), Some(Token::Null));
        assert_eq!(lookup_keyword("true"), Some(Token::True));
        assert_eq!(lookup_keyword("false"), Some(Token::False));
        assert_eq!(lookup_keyword("notakeyword"), None);
    }

    #[test]
    fn test_should_debug_format_tokens() {
        assert_eq!(format!("{:?}", Token::Plus), "+");
        assert_eq!(format!("{:?}", Token::Arrow), "=>");
        assert_eq!(format!("{:?}", Token::Eof), "EOF");
        assert_eq!(format!("{:?}", Token::Number(42.0)), "Number(42)");
        assert_eq!(
            format!("{:?}", Token::String("hi".into())),
            "String(\"hi\")"
        );
    }
}
