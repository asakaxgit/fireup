//! Reading a rules condition, or a function body, into an expression tree.
//!
//! The grammar is the subset of the public [rules language](https://firebase.google.com/docs/rules/rules-language)
//! the evaluator serves:
//!
//! * literals — `null`, `true`, `false`, integers, floats, `'strings'` and
//!   `"strings"`, `[lists]` and `{'maps': ...}`;
//! * paths — `/databases/$(database)/documents/users/$(request.auth.uid)`;
//! * names, `.field` access, `[index]`, calls and method calls;
//! * `!` and unary `-`; `*` `/` `%`; `+` `-`; `<` `<=` `>` `>=` `==` `!=`
//!   `in` `is`; `&&`; `||`; and `? :`, in that order of binding;
//! * a function body of `let name = expr;` statements and one `return expr;`.
//!
//! Anything else is refused with the offset it was found at, so a ruleset the
//! evaluator could not read is refused when it is loaded rather than denying
//! every request at run time with no explanation.
//!
//! Trees are capped at [`MAX_DEPTH`] levels, and brackets, calls and unary
//! operators at [`MAX_NESTING`]. Parsing, evaluating and dropping a tree all
//! recurse, so without the caps one long `a && a && ...` or a run of `((((`
//! could exhaust the stack and abort the process.

use std::fmt;

/// How deep an expression tree may be.
pub const MAX_DEPTH: usize = 100;

/// How deeply brackets, calls and unary operators may nest. Lower than
/// [`MAX_DEPTH`] because the parser descends through every precedence level
/// for each one.
pub const MAX_NESTING: usize = 32;

/// One expression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Expr {
    Null,
    Bool(bool),
    Int(i64),
    /// A float literal, kept as its bits so that a tree compares exactly.
    Float(u64),
    String(String),
    List(Vec<Expr>),
    Map(Vec<(String, Expr)>),
    Path(Vec<PathPart>),
    Name(String),
    /// `target.field`
    Field(Box<Expr>, String),
    /// `target[index]`
    Index(Box<Expr>, Box<Expr>),
    /// `name(args)`: a declared function or a global one.
    Call(String, Vec<Expr>),
    /// `target.name(args)`
    Method(Box<Expr>, String, Vec<Expr>),
    Not(Box<Expr>),
    Negate(Box<Expr>),
    Binary(BinaryOp, Box<Expr>, Box<Expr>),
    /// `value is type`
    Is(Box<Expr>, TypeName),
    /// `condition ? then : otherwise`
    Ternary(Box<Expr>, Box<Expr>, Box<Expr>),
}

/// One segment of a path literal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathPart {
    Literal(String),
    /// `$(expr)`
    Interpolated(Expr),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    Or,
    And,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    In,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
}

impl BinaryOp {
    pub const fn symbol(self) -> &'static str {
        match self {
            Self::Or => "||",
            Self::And => "&&",
            Self::Eq => "==",
            Self::Ne => "!=",
            Self::Lt => "<",
            Self::Le => "<=",
            Self::Gt => ">",
            Self::Ge => ">=",
            Self::In => "in",
            Self::Add => "+",
            Self::Sub => "-",
            Self::Mul => "*",
            Self::Div => "/",
            Self::Rem => "%",
        }
    }
}

/// The type names `is` accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypeName {
    Bool,
    Bytes,
    Float,
    Int,
    LatLng,
    List,
    Map,
    Number,
    Path,
    String,
    Timestamp,
}

impl TypeName {
    fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "bool" => Self::Bool,
            "bytes" => Self::Bytes,
            "float" => Self::Float,
            "int" => Self::Int,
            "latlng" => Self::LatLng,
            "list" => Self::List,
            "map" => Self::Map,
            "number" => Self::Number,
            "path" => Self::Path,
            "string" => Self::String,
            "timestamp" => Self::Timestamp,
            _ => return None,
        })
    }
}

/// A function body: its `let` bindings in order, then what it returns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Body {
    pub lets: Vec<(String, Expr)>,
    pub returns: Expr,
}

/// Why an expression was refused, and the byte offset into its source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExprError {
    pub offset: usize,
    pub message: String,
}

impl fmt::Display for ExprError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

const DEFAULT_DATABASE: &str = "(default)";

/// Words that cannot name a variable.
const RESERVED: [&str; 7] = ["true", "false", "null", "in", "is", "let", "return"];

/// Parse a condition.
pub fn parse(source: &str) -> Result<Expr, ExprError> {
    let mut parser = Parser { source, pos: 0 };
    let (expr, _) = parser.expression(0)?;
    parser.skip_trivia()?;
    if !parser.at_end() {
        return Err(parser.error_here(format!("unexpected {}", parser.found())));
    }
    Ok(expr)
}

/// Parse a function body: `let` statements, then `return`.
pub fn parse_body(source: &str) -> Result<Body, ExprError> {
    let mut parser = Parser { source, pos: 0 };
    let mut lets: Vec<(String, Expr)> = Vec::new();
    loop {
        parser.skip_trivia()?;
        let at = parser.pos;
        match parser.word() {
            Some("let") => {
                parser.skip_trivia()?;
                let name_at = parser.pos;
                let name = match parser.word() {
                    Some(name) if !RESERVED.contains(&name) => name.to_string(),
                    _ => {
                        return Err(parser.error_at(
                            name_at,
                            format!(
                                "expected a name after `let`, found {}",
                                parser.found_at(name_at)
                            ),
                        ))
                    }
                };
                if lets.iter().any(|(bound, _)| *bound == name) {
                    return Err(parser.error_at(name_at, format!("`{name}` is bound twice")));
                }
                parser.expect('=', "after the `let` name")?;
                let (value, _) = parser.expression(0)?;
                parser.expect(';', "after the `let` value")?;
                lets.push((name, value));
            }
            Some("return") => {
                let (returns, _) = parser.expression(0)?;
                // The `;` after the return value is optional in the docs'
                // examples, but nothing may follow it.
                parser.skip_trivia()?;
                if parser.peek() == Some(';') {
                    parser.pos += 1;
                }
                parser.skip_trivia()?;
                if !parser.at_end() {
                    return Err(parser
                        .error_here(format!("unexpected {} after the `return`", parser.found())));
                }
                return Ok(Body { lets, returns });
            }
            _ if parser.at_end() => {
                return Err(parser.error_at(at, "the function has no `return`".to_string()))
            }
            _ => {
                return Err(parser.error_at(
                    at,
                    format!("expected `let` or `return`, found {}", parser.found_at(at)),
                ))
            }
        }
    }
}

struct Parser<'s> {
    source: &'s str,
    pos: usize,
}

/// An expression and how deep its tree is.
type Parsed = (Expr, usize);

impl<'s> Parser<'s> {
    fn rest(&self) -> &'s str {
        &self.source[self.pos..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn at_end(&self) -> bool {
        self.pos == self.source.len()
    }

    fn error_at(&self, offset: usize, message: String) -> ExprError {
        ExprError { offset, message }
    }

    fn error_here(&self, message: String) -> ExprError {
        self.error_at(self.pos, message)
    }

    fn found_at(&self, at: usize) -> String {
        let rest = &self.source[at..];
        match rest.chars().next() {
            None => "the end of the condition".to_string(),
            Some(c) if is_ident_start(c) => {
                let word = rest
                    .split(|c: char| !is_ident_continue(c))
                    .next()
                    .unwrap_or_default();
                format!("`{word}`")
            }
            Some(c) => format!("`{c}`"),
        }
    }

    fn found(&self) -> String {
        self.found_at(self.pos)
    }

    fn skip_trivia(&mut self) -> Result<(), ExprError> {
        loop {
            let rest = self.rest();
            let trimmed = rest.trim_start();
            self.pos += rest.len() - trimmed.len();
            if trimmed.starts_with("//") {
                self.pos += trimmed.find('\n').unwrap_or(trimmed.len());
            } else if let Some(comment) = trimmed.strip_prefix("/*") {
                let Some(end) = comment.find("*/") else {
                    return Err(self.error_here("this comment is never closed".to_string()));
                };
                self.pos += 2 + end + 2;
            } else {
                return Ok(());
            }
        }
    }

    fn eat(&mut self, token: &str) -> Result<bool, ExprError> {
        self.skip_trivia()?;
        if self.rest().starts_with(token) {
            self.pos += token.len();
            return Ok(true);
        }
        Ok(false)
    }

    fn expect(&mut self, c: char, purpose: &str) -> Result<(), ExprError> {
        self.skip_trivia()?;
        if self.peek() == Some(c) {
            self.pos += 1;
            return Ok(());
        }
        Err(self.error_here(format!("expected `{c}` {purpose}, found {}", self.found())))
    }

    /// An identifier-shaped word starting exactly here.
    fn word(&mut self) -> Option<&'s str> {
        let rest = self.rest();
        if !rest.chars().next().is_some_and(is_ident_start) {
            return None;
        }
        let len = rest
            .find(|c: char| !is_ident_continue(c))
            .unwrap_or(rest.len());
        self.pos += len;
        Some(&rest[..len])
    }

    /// Whether the keyword `word` is next, consuming it if so.
    fn eat_keyword(&mut self, word: &str) -> Result<bool, ExprError> {
        self.skip_trivia()?;
        let start = self.pos;
        if self.word() == Some(word) {
            return Ok(true);
        }
        self.pos = start;
        Ok(false)
    }

    /// One more level of nesting below `depth`.
    fn deeper(&self, at: usize, depth: usize) -> Result<usize, ExprError> {
        if depth >= MAX_NESTING {
            return Err(self.error_at(
                at,
                format!("brackets, calls and operators nest more than {MAX_NESTING} deep here"),
            ));
        }
        Ok(depth + 1)
    }

    /// `depth` is how many brackets, calls and unary operators enclose this
    /// expression.
    fn expression(&mut self, depth: usize) -> Result<Parsed, ExprError> {
        self.skip_trivia()?;
        let at = self.pos;
        let (condition, condition_depth) = self.or(depth)?;
        if !self.eat("?")? {
            return Ok((condition, condition_depth));
        }
        let inner = self.deeper(at, depth)?;
        let (then, then_depth) = self.expression(inner)?;
        self.expect(':', "in `? :`")?;
        let (otherwise, otherwise_depth) = self.expression(inner)?;
        let tree = 1 + condition_depth.max(then_depth).max(otherwise_depth);
        self.check_depth(at, tree)?;
        Ok((
            Expr::Ternary(Box::new(condition), Box::new(then), Box::new(otherwise)),
            tree,
        ))
    }

    /// Refuse a tree that is too deep.
    fn check_depth(&self, at: usize, tree: usize) -> Result<(), ExprError> {
        if tree > MAX_DEPTH {
            return Err(self.error_at(
                at,
                format!("this expression nests more than {MAX_DEPTH} deep"),
            ));
        }
        Ok(())
    }

    /// One left-associative level of binary operators.
    fn binary_level(
        &mut self,
        depth: usize,
        operators: &[(&str, BinaryOp)],
        next: fn(&mut Self, usize) -> Result<Parsed, ExprError>,
    ) -> Result<Parsed, ExprError> {
        self.skip_trivia()?;
        let at = self.pos;
        let (mut left, mut left_depth) = next(self, depth)?;
        'operators: loop {
            self.skip_trivia()?;
            for (token, op) in operators {
                if !self.rest().starts_with(token) {
                    continue;
                }
                self.pos += token.len();
                let (right, right_depth) = next(self, depth)?;
                left_depth = 1 + left_depth.max(right_depth);
                self.check_depth(at, left_depth)?;
                left = Expr::Binary(*op, Box::new(left), Box::new(right));
                continue 'operators;
            }
            return Ok((left, left_depth));
        }
    }

    fn or(&mut self, depth: usize) -> Result<Parsed, ExprError> {
        self.binary_level(depth, &[("||", BinaryOp::Or)], Self::and)
    }

    fn and(&mut self, depth: usize) -> Result<Parsed, ExprError> {
        self.binary_level(depth, &[("&&", BinaryOp::And)], Self::relation)
    }

    fn relation(&mut self, depth: usize) -> Result<Parsed, ExprError> {
        self.skip_trivia()?;
        let at = self.pos;
        let (mut left, mut left_depth) = self.additive(depth)?;
        loop {
            self.skip_trivia()?;
            let op = if self.rest().starts_with("==") {
                self.pos += 2;
                BinaryOp::Eq
            } else if self.rest().starts_with("!=") {
                self.pos += 2;
                BinaryOp::Ne
            } else if self.rest().starts_with("<=") {
                self.pos += 2;
                BinaryOp::Le
            } else if self.rest().starts_with(">=") {
                self.pos += 2;
                BinaryOp::Ge
            } else if self.rest().starts_with('<') {
                self.pos += 1;
                BinaryOp::Lt
            } else if self.rest().starts_with('>') {
                self.pos += 1;
                BinaryOp::Gt
            } else if self.eat_keyword("in")? {
                BinaryOp::In
            } else if self.eat_keyword("is")? {
                self.skip_trivia()?;
                let type_at = self.pos;
                let name = self.word().unwrap_or_default();
                let Some(type_name) = TypeName::from_name(name) else {
                    return Err(self.error_at(
                        type_at,
                        format!(
                            "expected a type name after `is`, found {}",
                            self.found_at(type_at)
                        ),
                    ));
                };
                left_depth += 1;
                self.check_depth(at, left_depth)?;
                left = Expr::Is(Box::new(left), type_name);
                continue;
            } else {
                return Ok((left, left_depth));
            };
            let (right, right_depth) = self.additive(depth)?;
            left_depth = 1 + left_depth.max(right_depth);
            self.check_depth(at, left_depth)?;
            left = Expr::Binary(op, Box::new(left), Box::new(right));
        }
    }

    fn additive(&mut self, depth: usize) -> Result<Parsed, ExprError> {
        self.binary_level(
            depth,
            &[("+", BinaryOp::Add), ("-", BinaryOp::Sub)],
            Self::multiplicative,
        )
    }

    fn multiplicative(&mut self, depth: usize) -> Result<Parsed, ExprError> {
        self.skip_trivia()?;
        let at = self.pos;
        let (mut left, mut left_depth) = self.unary(depth)?;
        loop {
            self.skip_trivia()?;
            // A `/` here is division; `//` and `/*` were trivia.
            let op = match self.peek() {
                Some('*') => BinaryOp::Mul,
                Some('/') => BinaryOp::Div,
                Some('%') => BinaryOp::Rem,
                _ => return Ok((left, left_depth)),
            };
            self.pos += 1;
            let (right, right_depth) = self.unary(depth)?;
            left_depth = 1 + left_depth.max(right_depth);
            self.check_depth(at, left_depth)?;
            left = Expr::Binary(op, Box::new(left), Box::new(right));
        }
    }

    fn unary(&mut self, depth: usize) -> Result<Parsed, ExprError> {
        self.skip_trivia()?;
        let at = self.pos;
        let negate = match self.peek() {
            Some('!') if !self.rest().starts_with("!=") => false,
            Some('-') => true,
            _ => return self.postfix(depth),
        };
        self.pos += 1;
        // `-1` is a literal rather than a negation, so that
        // `-9223372036854775808` can be written.
        if negate && self.peek().is_some_and(|c| c.is_ascii_digit()) {
            return Ok((self.number(true)?, 1));
        }
        let inner = self.deeper(at, depth)?;
        let (operand, operand_depth) = self.unary(inner)?;
        let expr = if negate {
            Expr::Negate(Box::new(operand))
        } else {
            Expr::Not(Box::new(operand))
        };
        Ok((expr, operand_depth + 1))
    }

    fn postfix(&mut self, depth: usize) -> Result<Parsed, ExprError> {
        self.skip_trivia()?;
        let at = self.pos;
        let (mut expr, mut expr_depth) = self.primary(depth)?;
        loop {
            self.skip_trivia()?;
            match self.peek() {
                Some('.') => {
                    self.pos += 1;
                    self.skip_trivia()?;
                    let name_at = self.pos;
                    let Some(name) = self.word() else {
                        return Err(self.error_at(
                            name_at,
                            format!(
                                "expected a name after `.`, found {}",
                                self.found_at(name_at)
                            ),
                        ));
                    };
                    let name = name.to_string();
                    self.skip_trivia()?;
                    if self.peek() == Some('(') {
                        self.pos += 1;
                        let inner = self.deeper(at, depth)?;
                        let (args, args_depth) = self.arguments(inner, ')')?;
                        expr_depth = 1 + expr_depth.max(args_depth);
                        expr = Expr::Method(Box::new(expr), name, args);
                    } else {
                        expr_depth += 1;
                        expr = Expr::Field(Box::new(expr), name);
                    }
                }
                Some('[') => {
                    self.pos += 1;
                    let inner = self.deeper(at, depth)?;
                    let (index, index_depth) = self.expression(inner)?;
                    self.expect(']', "to close the index")?;
                    expr_depth = 1 + expr_depth.max(index_depth);
                    expr = Expr::Index(Box::new(expr), Box::new(index));
                }
                _ => return Ok((expr, expr_depth)),
            }
            self.check_depth(at, expr_depth)?;
        }
    }

    /// Comma-separated expressions up to `close`, the opener already read. A
    /// trailing comma is allowed.
    fn arguments(&mut self, depth: usize, close: char) -> Result<(Vec<Expr>, usize), ExprError> {
        let mut items = Vec::new();
        let mut deepest = 0;
        loop {
            self.skip_trivia()?;
            if self.peek() == Some(close) {
                self.pos += 1;
                return Ok((items, deepest));
            }
            let (item, item_depth) = self.expression(depth)?;
            deepest = deepest.max(item_depth);
            items.push(item);
            self.skip_trivia()?;
            if self.peek() == Some(',') {
                self.pos += 1;
                continue;
            }
            if self.peek() == Some(close) {
                self.pos += 1;
                return Ok((items, deepest));
            }
            return Err(
                self.error_here(format!("expected `,` or `{close}`, found {}", self.found()))
            );
        }
    }

    fn primary(&mut self, depth: usize) -> Result<Parsed, ExprError> {
        self.skip_trivia()?;
        let at = self.pos;
        let Some(c) = self.peek() else {
            return Err(self.error_here("expected an expression, found the end".to_string()));
        };
        match c {
            '(' => {
                self.pos += 1;
                let inner = self.deeper(at, depth)?;
                let (expr, expr_depth) = self.expression(inner)?;
                self.expect(')', "to close the `(`")?;
                Ok((expr, expr_depth))
            }
            '[' => {
                self.pos += 1;
                let inner = self.deeper(at, depth)?;
                let (items, items_depth) = self.arguments(inner, ']')?;
                Ok((Expr::List(items), items_depth + 1))
            }
            '{' => {
                self.pos += 1;
                let inner = self.deeper(at, depth)?;
                self.map(inner)
            }
            '\'' | '"' => Ok((Expr::String(self.string()?), 1)),
            '/' => {
                let inner = self.deeper(at, depth)?;
                self.path(inner)
            }
            c if c.is_ascii_digit()
                || (c == '.' && self.rest()[1..].starts_with(|c: char| c.is_ascii_digit())) =>
            {
                Ok((self.number(false)?, 1))
            }
            c if is_ident_start(c) => {
                let word = self.word().unwrap_or_default();
                match word {
                    "null" => return Ok((Expr::Null, 1)),
                    "true" => return Ok((Expr::Bool(true), 1)),
                    "false" => return Ok((Expr::Bool(false), 1)),
                    _ if RESERVED.contains(&word) => {
                        return Err(self.error_at(at, format!("unexpected `{word}`")))
                    }
                    _ => {}
                }
                let name = word.to_string();
                self.skip_trivia()?;
                if self.peek() == Some('(') {
                    self.pos += 1;
                    let inner = self.deeper(at, depth)?;
                    let (args, args_depth) = self.arguments(inner, ')')?;
                    return Ok((Expr::Call(name, args), args_depth + 1));
                }
                Ok((Expr::Name(name), 1))
            }
            _ => Err(self.error_here(format!("expected an expression, found {}", self.found()))),
        }
    }

    /// `{'key': value, ...}`, the `{` already read.
    fn map(&mut self, depth: usize) -> Result<Parsed, ExprError> {
        let mut entries: Vec<(String, Expr)> = Vec::new();
        let mut deepest = 0;
        loop {
            self.skip_trivia()?;
            if self.peek() == Some('}') {
                self.pos += 1;
                return Ok((Expr::Map(entries), deepest + 1));
            }
            let key_at = self.pos;
            if !matches!(self.peek(), Some('\'' | '"')) {
                return Err(
                    self.error_here(format!("expected a quoted map key, found {}", self.found()))
                );
            }
            let key = self.string()?;
            if entries.iter().any(|(existing, _)| *existing == key) {
                return Err(self.error_at(key_at, format!("map key '{key}' appears twice")));
            }
            self.expect(':', "after the map key")?;
            let (value, value_depth) = self.expression(depth)?;
            deepest = deepest.max(value_depth);
            entries.push((key, value));
            self.skip_trivia()?;
            match self.peek() {
                Some(',') => self.pos += 1,
                Some('}') => {}
                _ => {
                    return Err(self.error_here(format!(
                        "expected `,` or `}}` in the map, found {}",
                        self.found()
                    )))
                }
            }
        }
    }

    /// A quoted string at the cursor, decoded.
    fn string(&mut self) -> Result<String, ExprError> {
        let start = self.pos;
        let quote = self.peek().unwrap_or('\'');
        let mut value = String::new();
        let mut chars = self.rest().char_indices().skip(1);
        while let Some((offset, c)) = chars.next() {
            match c {
                '\\' => {
                    let escaped = match chars.next() {
                        Some((_, 'n')) => '\n',
                        Some((_, 't')) => '\t',
                        Some((_, 'r')) => '\r',
                        Some((_, '0')) => '\0',
                        Some((_, c @ ('\\' | '\'' | '"' | '/'))) => c,
                        Some((escape_at, 'u')) => {
                            let digits = self
                                .rest()
                                .get(escape_at + 1..escape_at + 5)
                                .unwrap_or_default();
                            let decoded = u32::from_str_radix(digits, 16)
                                .ok()
                                .filter(|_| digits.len() == 4)
                                .and_then(char::from_u32);
                            let Some(decoded) = decoded else {
                                return Err(self.error_at(
                                    self.pos + escape_at - 1,
                                    "`\\u` needs four hex digits naming a character".to_string(),
                                ));
                            };
                            for _ in 0..4 {
                                chars.next();
                            }
                            decoded
                        }
                        Some((escape_at, other)) => {
                            return Err(self.error_at(
                                self.pos + escape_at - 1,
                                format!("unknown escape `\\{other}`"),
                            ))
                        }
                        None => break,
                    };
                    value.push(escaped);
                }
                '\n' => break,
                c if c == quote => {
                    self.pos += offset + c.len_utf8();
                    return Ok(value);
                }
                c => value.push(c),
            }
        }
        Err(self.error_at(start, "this string is never closed".to_string()))
    }

    /// A number at the cursor; `negative` when a `-` was just read before it.
    fn number(&mut self, negative: bool) -> Result<Expr, ExprError> {
        let start = self.pos;
        let rest = self.rest();
        let mut len = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        let mut float = false;
        // A `.` followed by a digit continues the number; one followed by a
        // name is a method call on an integer.
        if rest[len..].starts_with('.') && rest[len + 1..].starts_with(|c: char| c.is_ascii_digit())
        {
            float = true;
            len += 1;
            len += rest[len..]
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(rest.len() - len);
        }
        if rest[len..].starts_with(['e', 'E']) {
            let mut exponent = len + 1;
            if rest[exponent..].starts_with(['+', '-']) {
                exponent += 1;
            }
            let digits = rest[exponent..]
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(rest.len() - exponent);
            if digits > 0 {
                float = true;
                len = exponent + digits;
            }
        }
        let text = &rest[..len];
        self.pos += len;
        if self.peek().is_some_and(is_ident_start) {
            return Err(self.error_at(
                start,
                format!("`{text}` followed by {} is not a number", self.found()),
            ));
        }
        let signed = if negative {
            format!("-{text}")
        } else {
            text.to_string()
        };
        if float {
            let value: f64 = signed
                .parse()
                .map_err(|_| self.error_at(start, format!("`{text}` is not a number")))?;
            return Ok(Expr::Float(value.to_bits()));
        }
        let value: i64 = signed
            .parse()
            .map_err(|_| self.error_at(start, format!("`{signed}` does not fit in an int")))?;
        Ok(Expr::Int(value))
    }

    /// `/seg/$(expr)/seg` at the cursor.
    fn path(&mut self, depth: usize) -> Result<Parsed, ExprError> {
        let start = self.pos;
        let mut parts = Vec::new();
        let mut deepest = 0;
        while self.peek() == Some('/')
            && !self.rest().starts_with("//")
            && !self.rest().starts_with("/*")
        {
            self.pos += 1;
            if self.rest().starts_with("$(") {
                self.pos += 2;
                let (expr, expr_depth) = self.expression(depth)?;
                self.expect(')', "to close the `$(`")?;
                deepest = deepest.max(expr_depth);
                parts.push(PathPart::Interpolated(expr));
                continue;
            }
            // The default database's id has brackets in it, which no other
            // literal segment may.
            if self.rest().starts_with(DEFAULT_DATABASE) {
                parts.push(PathPart::Literal(DEFAULT_DATABASE.to_string()));
                self.pos += DEFAULT_DATABASE.len();
                continue;
            }
            let len = self
                .rest()
                .find(|c: char| !is_path_literal(c))
                .unwrap_or(self.rest().len());
            if len == 0 {
                return Err(self.error_here(format!(
                    "expected a path segment or `$(...)`, found {}",
                    self.found()
                )));
            }
            parts.push(PathPart::Literal(self.rest()[..len].to_string()));
            self.pos += len;
        }
        if parts.is_empty() {
            return Err(self.error_at(start, "expected a path after `/`".to_string()));
        }
        Ok((Expr::Path(parts), deepest + 1))
    }
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_ident_continue(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Characters a literal segment of a path expression may hold.
fn is_path_literal(c: char) -> bool {
    c.is_ascii_alphanumeric() || "_-.~%@+".contains(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(text: &str) -> Box<Expr> {
        Box::new(Expr::Name(text.to_string()))
    }

    fn field(target: Box<Expr>, text: &str) -> Box<Expr> {
        Box::new(Expr::Field(target, text.to_string()))
    }

    #[test]
    fn precedence_runs_from_ternary_down_to_postfix() {
        let expr = parse("a || b && !c == 1 + 2 * 3").expect("parses");
        let product = Expr::Binary(
            BinaryOp::Mul,
            Box::new(Expr::Int(2)),
            Box::new(Expr::Int(3)),
        );
        let sum = Expr::Binary(BinaryOp::Add, Box::new(Expr::Int(1)), Box::new(product));
        let equal = Expr::Binary(BinaryOp::Eq, Box::new(Expr::Not(name("c"))), Box::new(sum));
        let and = Expr::Binary(BinaryOp::And, name("b"), Box::new(equal));
        assert_eq!(expr, Expr::Binary(BinaryOp::Or, name("a"), Box::new(and)));

        assert!(matches!(
            parse("a ? b : c ? d : e").expect("parses"),
            Expr::Ternary(_, _, otherwise) if matches!(*otherwise, Expr::Ternary(..))
        ));
    }

    #[test]
    fn member_access_index_and_method_calls_chain() {
        let expr = parse("request.resource.data.tags[0].size()").expect("parses");
        let data = field(field(name("request"), "resource"), "data");
        let tags = field(data, "tags");
        let first = Expr::Index(tags, Box::new(Expr::Int(0)));
        assert_eq!(
            expr,
            Expr::Method(Box::new(first), "size".to_string(), Vec::new())
        );
    }

    #[test]
    fn paths_interpolate_and_end_where_the_path_does() {
        let expr =
            parse("exists(/databases/$(database)/documents/admins/$(request.auth.uid)) == true")
                .expect("parses");
        let Expr::Binary(BinaryOp::Eq, call, _) = expr else {
            panic!("not an equality: {expr:?}");
        };
        let Expr::Call(function, args) = *call else {
            panic!("not a call");
        };
        assert_eq!(function, "exists");
        assert_eq!(
            args,
            [Expr::Path(vec![
                PathPart::Literal("databases".into()),
                PathPart::Interpolated(Expr::Name("database".into())),
                PathPart::Literal("documents".into()),
                PathPart::Literal("admins".into()),
                PathPart::Interpolated(*field(field(name("request"), "auth"), "uid")),
            ])]
        );
    }

    #[test]
    fn literals_cover_every_documented_shape() {
        assert_eq!(parse("null").unwrap(), Expr::Null);
        assert_eq!(parse("-3").unwrap(), Expr::Int(-3));
        assert_eq!(parse("-9223372036854775808").unwrap(), Expr::Int(i64::MIN));
        assert_eq!(parse("1.5").unwrap(), Expr::Float(1.5f64.to_bits()));
        assert_eq!(parse("2e3").unwrap(), Expr::Float(2000f64.to_bits()));
        assert_eq!(parse("9223372036854775807").unwrap(), Expr::Int(i64::MAX));
        assert!(
            parse("9223372036854775808").is_err(),
            "only its negation fits"
        );
        assert!(parse(r#"'a' "b""#).is_err(), "two strings in a row");
        assert_eq!(parse(r"'it\'s'").unwrap(), Expr::String("it's".into()));
        assert_eq!(parse(r#""é""#).unwrap(), Expr::String("é".into()));
        assert_eq!(
            parse("{'k': [1, 'two',], \"m\": {}}").unwrap(),
            Expr::Map(vec![
                (
                    "k".into(),
                    Expr::List(vec![Expr::Int(1), Expr::String("two".into())])
                ),
                ("m".into(), Expr::Map(Vec::new())),
            ])
        );
    }

    #[test]
    fn in_and_is_are_words_not_prefixes() {
        assert_eq!(
            parse("'a' in index").unwrap(),
            Expr::Binary(
                BinaryOp::In,
                Box::new(Expr::String("a".into())),
                name("index")
            )
        );
        assert_eq!(
            parse("x is string").unwrap(),
            Expr::Is(name("x"), TypeName::String)
        );
        assert_eq!(parse("island").unwrap(), Expr::Name("island".into()));
    }

    #[test]
    fn a_function_body_reads_lets_then_return() {
        let body = parse_body("let uid = request.auth.uid;\n  return uid == owner;").unwrap();
        assert_eq!(body.lets.len(), 1);
        assert_eq!(body.lets[0].0, "uid");
        assert_eq!(
            body.returns,
            Expr::Binary(BinaryOp::Eq, name("uid"), name("owner"))
        );
        assert!(
            parse_body("return true").is_ok(),
            "the last `;` is optional"
        );
    }

    #[test]
    fn refusals_say_where() {
        for (source, offset, expected) in [
            ("a ==", 4, "expected an expression"),
            ("a b", 2, "unexpected `b`"),
            ("x is strin", 5, "expected a type name"),
            ("'open", 0, "never closed"),
            ("a.", 2, "expected a name after `.`"),
            ("f(a b)", 4, "expected `,` or `)`"),
            ("{k: 1}", 1, "quoted map key"),
            ("{'k': 1, 'k': 2}", 9, "appears twice"),
            ("99999999999999999999", 0, "does not fit"),
            ("12ab", 0, "not a number"),
            ("'\\q'", 1, "unknown escape"),
            ("return", 0, "unexpected `return`"),
        ] {
            let error = parse(source).expect_err(source);
            assert!(error.message.contains(expected), "{source:?}: {error:?}");
            assert_eq!(error.offset, offset, "{source:?}: {error:?}");
        }
        for (source, expected) in [
            ("let a = 1;", "no `return`"),
            ("let a = 1; let a = 2; return a;", "bound twice"),
            ("return a; return b;", "after the `return`"),
            ("if (a) { return a; }", "expected `let` or `return`"),
        ] {
            let error = parse_body(source).expect_err(source);
            assert!(error.message.contains(expected), "{source:?}: {error:?}");
        }
    }

    #[test]
    fn deep_trees_are_refused_however_they_are_built() {
        let chain = vec!["a"; MAX_DEPTH + 2].join(" && ");
        let error = parse(&chain).expect_err("a long chain");
        assert!(error.message.contains("nests more than"), "{error:?}");

        let nested = format!(
            "{}a{}",
            "(".repeat(MAX_NESTING + 2),
            ")".repeat(MAX_NESTING + 2)
        );
        assert!(parse(&nested)
            .expect_err("deep brackets")
            .message
            .contains("nest more"));

        let negations = format!("{}a", "!".repeat(MAX_NESTING + 2));
        assert!(parse(&negations).is_err());

        let calls = format!(
            "{}a{}",
            "f(".repeat(MAX_NESTING + 2),
            ")".repeat(MAX_NESTING + 2)
        );
        assert!(parse(&calls).is_err());

        let fields = format!("a{}", ".b".repeat(MAX_DEPTH + 2));
        assert!(parse(&fields).is_err());

        let shallow = vec!["a"; MAX_DEPTH / 2].join(" && ");
        assert!(parse(&shallow).is_ok());
    }

    #[test]
    fn comments_are_trivia_inside_a_condition() {
        assert_eq!(
            parse("a /* why */ && // because\n b").unwrap(),
            Expr::Binary(BinaryOp::And, name("a"), name("b"))
        );
        assert_eq!(
            parse("a / b").unwrap(),
            Expr::Binary(BinaryOp::Div, name("a"), name("b"))
        );
    }
}
