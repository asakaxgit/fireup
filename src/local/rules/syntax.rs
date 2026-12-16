//! Reading a Cloud Firestore Security Rules file into its structure.
//!
//! What is read is the structure the public [rules structure](https://firebase.google.com/docs/firestore/security/rules-structure)
//! and [rules language](https://firebase.google.com/docs/rules/rules-language)
//! pages describe:
//!
//! ```text
//! rules_version = '2';
//! service cloud.firestore {
//!   function signedIn() { return request.auth != null; }
//!   match /databases/{database}/documents {
//!     match /cities/{city} {
//!       allow read;
//!       allow create, update: if signedIn();
//!     }
//!   }
//! }
//! ```
//!
//! Conditions and function bodies are read into expression trees by
//! [`super::expr`], so a condition the evaluator could not read refuses the
//! file here, with its line and column. Nothing in this module decides a
//! request; [`super::eval`] does.
//!
//! Anything the parser does not recognise refuses the whole file, with a line
//! and column. A ruleset that half-loads would protect less than its author
//! wrote, so there is no partial result and no skipping ahead.

use std::fmt;

use super::expr::{self, Expr, ExprError};
use super::method::{AllowMethod, Method};
use super::path::{match_path, Bindings, PathPattern, RulesVersion, Segment};

/// A parsed rules file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rules {
    pub version: RulesVersion,
    /// Functions declared directly in the `service` block.
    pub functions: Vec<Function>,
    pub matches: Vec<Match>,
}

/// One `match` block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Match {
    /// The path this statement names, without its parents'.
    pub pattern: PathPattern,
    pub line: usize,
    pub functions: Vec<Function>,
    pub allows: Vec<Allow>,
    pub matches: Vec<Match>,
}

/// One `allow` statement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Allow {
    pub methods: Vec<AllowMethod>,
    /// The expression after `if`, or `None` for an unconditional `allow`.
    pub condition: Option<Condition>,
    pub line: usize,
}

impl Allow {
    pub fn covers(&self, method: Method) -> bool {
        self.methods.iter().any(|allow| allow.covers(method))
    }
}

/// A condition: its source text, where it starts, and what it parsed to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Condition {
    pub source: String,
    pub line: usize,
    pub column: usize,
    pub expr: Expr,
}

/// A `function` declaration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Function {
    pub name: String,
    pub params: Vec<String>,
    /// Everything between the body's braces, as source text.
    pub body: String,
    /// What the body parsed to.
    pub parsed: expr::Body,
    pub line: usize,
}

/// An `allow` statement that applies to a request, with what it needs to be
/// evaluated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applicable<'r> {
    pub allow: &'r Allow,
    /// Every wildcard on the path from the `service` block down, bound.
    pub bindings: Bindings,
    /// The functions the condition can call: the `service` block's first,
    /// then each enclosing `match` block's, innermost last.
    pub functions: Vec<&'r Function>,
}

impl Rules {
    /// Every `allow` statement naming `method` whose `match` path — joined
    /// with its parents' — matches all of `path`.
    ///
    /// `path` is the document's rules path, as built by
    /// [`super::path::document_path`]. More than one statement can apply: the
    /// docs' overlapping-match rule is that a request is allowed when any of
    /// them allows it.
    pub fn applicable<S: AsRef<str>>(&self, path: &[S], method: Method) -> Vec<Applicable<'_>> {
        let mut found = Vec::new();
        let mut functions: Vec<&Function> = self.functions.iter().collect();
        collect(
            &self.matches,
            path,
            method,
            self.version,
            &mut Vec::new(),
            &mut functions,
            &mut found,
        );
        found
    }
}

fn collect<'r, S: AsRef<str>>(
    matches: &'r [Match],
    path: &[S],
    method: Method,
    version: RulesVersion,
    prefix: &mut Vec<&'r Segment>,
    functions: &mut Vec<&'r Function>,
    found: &mut Vec<Applicable<'r>>,
) {
    for block in matches {
        let (prefix_len, functions_len) = (prefix.len(), functions.len());
        prefix.extend(&block.pattern.segments);
        functions.extend(&block.functions);

        if block.allows.iter().any(|allow| allow.covers(method)) {
            if let Some(bindings) = match_path(prefix, path, version) {
                found.extend(
                    block
                        .allows
                        .iter()
                        .filter(|allow| allow.covers(method))
                        .map(|allow| Applicable {
                            allow,
                            bindings: bindings.clone(),
                            functions: functions.clone(),
                        }),
                );
            }
        }
        collect(
            &block.matches,
            path,
            method,
            version,
            prefix,
            functions,
            found,
        );

        prefix.truncate(prefix_len);
        functions.truncate(functions_len);
    }
}

/// Why a rules file was refused, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub line: usize,
    pub column: usize,
    pub message: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.line, self.column, self.message)
    }
}

impl std::error::Error for ParseError {}

/// How deep `match` blocks may nest. The parser recurses once per level, so
/// without a cap a small request could exhaust the stack and abort the
/// process; real rulesets nest a handful deep.
const MAX_MATCH_DEPTH: usize = 100;

/// Words that start a statement and so cannot appear in a condition. Meeting
/// one there means the `;` before it is missing.
const STATEMENT_KEYWORDS: [&str; 3] = ["allow", "match", "function"];

/// The service name a Firestore ruleset must declare.
const FIRESTORE_SERVICE: &str = "cloud.firestore";

/// Parse one rules file.
pub fn parse(source: &str) -> Result<Rules, ParseError> {
    let mut parser = Parser {
        source,
        pos: 0,
        version: RulesVersion::V1,
        depth: 0,
    };
    parser.version = parser.rules_version()?;

    parser.skip_trivia()?;
    let service_at = parser.pos;
    match parser.ident() {
        Some("service") => {}
        Some("rules_version") => {
            return Err(parser.error_at(
                service_at,
                "`rules_version` must come first, and only once".to_string(),
            ))
        }
        _ if parser.at_end() => {
            return Err(parser.error_at(
                service_at,
                format!("the file has no `service {FIRESTORE_SERVICE}` block"),
            ))
        }
        _ => {
            return Err(parser.error_at(
                service_at,
                format!(
                    "expected `service {FIRESTORE_SERVICE}`, found {}",
                    parser.found_at(service_at)
                ),
            ))
        }
    }
    parser.skip_trivia()?;
    let name_at = parser.pos;
    let name = parser.dotted_name()?;
    if name != FIRESTORE_SERVICE {
        return Err(parser.error_at(
            name_at,
            format!(
                "this is a `service {name}` ruleset; fireup local reads `service \
                 {FIRESTORE_SERVICE}` rules"
            ),
        ));
    }
    parser.expect('{', "to open the service block")?;
    let body = parser.block(BlockKind::Service, service_at, &mut Vec::new())?;

    parser.skip_trivia()?;
    if !parser.at_end() {
        return Err(parser.error_here(format!(
            "unexpected {} after the service block; a ruleset has one `service \
             {FIRESTORE_SERVICE}` block",
            parser.found()
        )));
    }

    Ok(Rules {
        version: parser.version,
        functions: body.functions,
        matches: body.matches,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlockKind {
    Service,
    Match,
}

#[derive(Default)]
struct Body {
    functions: Vec<Function>,
    allows: Vec<Allow>,
    matches: Vec<Match>,
}

/// Where a bracket-balanced scan stops.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Until {
    /// A `;` or a `}` outside any bracket, neither consumed: a condition.
    StatementEnd,
    /// The `}` closing the block already opened, consumed: a function body.
    BlockEnd,
}

struct Parser<'s> {
    source: &'s str,
    /// Byte offset of the next unread character.
    pos: usize,
    version: RulesVersion,
    /// How many `match` blocks enclose the cursor.
    depth: usize,
}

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

    fn position(&self, at: usize) -> (usize, usize) {
        let before = &self.source[..at];
        let line = before.matches('\n').count() + 1;
        let line_start = before.rfind('\n').map_or(0, |newline| newline + 1);
        (line, before[line_start..].chars().count() + 1)
    }

    fn line_at(&self, at: usize) -> usize {
        self.position(at).0
    }

    fn error_at(&self, at: usize, message: String) -> ParseError {
        let (line, column) = self.position(at);
        ParseError {
            line,
            column,
            message,
        }
    }

    fn error_here(&self, message: String) -> ParseError {
        self.error_at(self.pos, message)
    }

    /// An expression error, placed in the file: `start` is where the source
    /// the expression parser read begins.
    fn expr_error(&self, start: usize, error: ExprError) -> ParseError {
        self.error_at(start + error.offset, error.message)
    }

    /// What is at `at`, for an error message: a word, a character, or the end.
    fn found_at(&self, at: usize) -> String {
        let rest = &self.source[at..];
        match rest.chars().next() {
            None => "the end of the file".to_string(),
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

    /// Skip whitespace, `//` line comments and `/* */` block comments.
    fn skip_trivia(&mut self) -> Result<(), ParseError> {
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

    /// Consume `c` after any trivia, reporting whether it was there.
    fn eat(&mut self, c: char) -> Result<bool, ParseError> {
        self.skip_trivia()?;
        if self.peek() == Some(c) {
            self.pos += c.len_utf8();
            return Ok(true);
        }
        Ok(false)
    }

    fn expect(&mut self, c: char, purpose: &str) -> Result<(), ParseError> {
        if self.eat(c)? {
            return Ok(());
        }
        Err(self.error_here(format!("expected `{c}` {purpose}, found {}", self.found())))
    }

    /// An identifier starting exactly here — no trivia skipped.
    fn ident(&mut self) -> Option<&'s str> {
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

    /// An identifier after any trivia, or an error naming what it is for.
    fn expect_ident(&mut self, purpose: &str) -> Result<&'s str, ParseError> {
        self.skip_trivia()?;
        match self.ident() {
            Some(word) => Ok(word),
            None => Err(self.error_here(format!("expected {purpose}, found {}", self.found()))),
        }
    }

    /// `a.b.c`.
    fn dotted_name(&mut self) -> Result<String, ParseError> {
        let mut name = self.expect_ident("a service name")?.to_string();
        while self.peek() == Some('.') {
            self.pos += 1;
            let Some(part) = self.ident() else {
                return Err(
                    self.error_here(format!("expected a name after `.`, found {}", self.found()))
                );
            };
            name.push('.');
            name.push_str(part);
        }
        Ok(name)
    }

    /// `rules_version = '1' | '2';`, or version 1 when the file has none, as
    /// the docs specify.
    fn rules_version(&mut self) -> Result<RulesVersion, ParseError> {
        self.skip_trivia()?;
        let start = self.pos;
        if self.ident() != Some("rules_version") {
            self.pos = start;
            return Ok(RulesVersion::V1);
        }
        self.expect('=', "after `rules_version`")?;
        self.skip_trivia()?;
        let value_at = self.pos;
        let version = match self.string()? {
            Some("1") => RulesVersion::V1,
            Some("2") => RulesVersion::V2,
            Some(other) => {
                return Err(self.error_at(
                    value_at,
                    format!("unknown rules_version '{other}'; expected '1' or '2'"),
                ))
            }
            None => {
                return Err(self.error_at(
                    value_at,
                    format!(
                        "expected a quoted version such as '2' after `rules_version =`, found {}",
                        self.found_at(value_at)
                    ),
                ))
            }
        };
        self.expect(';', "after the rules_version")?;
        Ok(version)
    }

    /// A quoted string starting exactly here, without its quotes. Escapes are
    /// skipped over, not decoded: only `rules_version` reads a string's value.
    fn string(&mut self) -> Result<Option<&'s str>, ParseError> {
        let start = self.pos;
        let Some(quote @ ('\'' | '"')) = self.peek() else {
            return Ok(None);
        };
        self.skip_string(quote)?;
        Ok(Some(&self.source[start + 1..self.pos - 1]))
    }

    /// Step over a string whose opening `quote` is at the cursor.
    fn skip_string(&mut self, quote: char) -> Result<(), ParseError> {
        let start = self.pos;
        let mut chars = self.rest().char_indices().skip(1);
        while let Some((offset, c)) = chars.next() {
            match c {
                // A backslash escapes the next character, but never carries a
                // string onto the next line.
                '\\' => {
                    if matches!(chars.next(), None | Some((_, '\n'))) {
                        break;
                    }
                }
                '\n' => break,
                c if c == quote => {
                    self.pos += offset + c.len_utf8();
                    return Ok(());
                }
                _ => {}
            }
        }
        Err(self.error_at(start, "this string is never closed".to_string()))
    }

    /// Statements up to the `}` closing a block opened at `opened_at`.
    fn block(
        &mut self,
        kind: BlockKind,
        opened_at: usize,
        enclosing: &mut Vec<Segment>,
    ) -> Result<Body, ParseError> {
        let mut body = Body::default();
        loop {
            self.skip_trivia()?;
            if self.eat('}')? {
                return Ok(body);
            }
            if self.at_end() {
                return Err(self.error_at(
                    opened_at,
                    "this block is never closed; expected `}`".to_string(),
                ));
            }
            let at = self.pos;
            match self.ident() {
                Some("match") => {
                    let block = self.match_block(at, enclosing)?;
                    body.matches.push(block);
                }
                Some("allow") if kind == BlockKind::Match => body.allows.push(self.allow(at)?),
                Some("allow") => {
                    return Err(
                        self.error_at(at, "`allow` must be inside a `match` block".to_string())
                    )
                }
                Some("function") => {
                    let function = self.function(at)?;
                    if body.functions.iter().any(|f| f.name == function.name) {
                        return Err(self.error_at(
                            at,
                            format!(
                                "function `{}` is declared twice in this block",
                                function.name
                            ),
                        ));
                    }
                    body.functions.push(function);
                }
                _ => {
                    let expected = match kind {
                        BlockKind::Service => "`match` or `function`",
                        BlockKind::Match => "`match`, `allow` or `function`",
                    };
                    return Err(self.error_at(
                        at,
                        format!("expected {expected}, found {}", self.found_at(at)),
                    ));
                }
            }
        }
    }

    /// `match <path> { ... }`, with `match` already read.
    fn match_block(
        &mut self,
        at: usize,
        enclosing: &mut Vec<Segment>,
    ) -> Result<Match, ParseError> {
        self.skip_trivia()?;
        let path_at = self.pos;
        if self.depth == MAX_MATCH_DEPTH {
            return Err(self.error_at(
                at,
                format!("`match` blocks nest more than {MAX_MATCH_DEPTH} deep"),
            ));
        }
        let pattern = self.path()?;

        let recursive: Vec<usize> = pattern
            .segments
            .iter()
            .enumerate()
            .filter(|(_, segment)| matches!(segment, Segment::Recursive(_)))
            .map(|(index, _)| index)
            .collect();
        if recursive.len() > 1 {
            return Err(self.error_at(
                path_at,
                format!(
                    "`{pattern}` has more than one recursive wildcard; use at most one per match"
                ),
            ));
        }
        if self.version == RulesVersion::V1 {
            let recursive_not_last = recursive
                .first()
                .is_some_and(|index| index + 1 != pattern.segments.len());
            let under_recursive = enclosing
                .iter()
                .any(|segment| matches!(segment, Segment::Recursive(_)));
            if recursive_not_last || under_recursive {
                return Err(self.error_at(
                    path_at,
                    "under rules_version '1' a recursive wildcard must end the path, with no \
                     match nested below it; declare rules_version = '2' to use one elsewhere"
                        .to_string(),
                ));
            }
        }
        // Two recursive wildcards on one joined path could split the segments
        // between them more than one way, and no public source says which
        // split binds. Refused, as within a single match.
        let enclosing_recursive = enclosing
            .iter()
            .any(|segment| matches!(segment, Segment::Recursive(_)));
        if !recursive.is_empty() && enclosing_recursive {
            return Err(self.error_at(
                path_at,
                "an enclosing match already has a recursive wildcard; use at most one per path"
                    .to_string(),
            ));
        }
        for (index, segment) in pattern.segments.iter().enumerate() {
            let Some(name) = segment.variable() else {
                continue;
            };
            let earlier = enclosing
                .iter()
                .chain(&pattern.segments[..index])
                .any(|other| other.variable() == Some(name));
            if earlier {
                return Err(self.error_at(
                    path_at,
                    format!(
                        "wildcard `{name}` is already bound on this path; give it another name"
                    ),
                ));
            }
        }

        self.expect('{', "to open the match block")?;
        let enclosing_len = enclosing.len();
        enclosing.extend(pattern.segments.iter().cloned());
        self.depth += 1;
        let body = self.block(BlockKind::Match, at, enclosing);
        self.depth -= 1;
        enclosing.truncate(enclosing_len);
        let body = body?;

        Ok(Match {
            pattern,
            line: self.line_at(at),
            functions: body.functions,
            allows: body.allows,
            matches: body.matches,
        })
    }

    /// `/seg/{var}/{rest=**}` starting exactly here. Nothing may separate the
    /// segments.
    fn path(&mut self) -> Result<PathPattern, ParseError> {
        if self.peek() != Some('/') {
            return Err(self.error_here(format!(
                "expected a path starting with `/` after `match`, found {}",
                self.found()
            )));
        }
        let mut segments = Vec::new();
        while self.peek() == Some('/') {
            self.pos += 1;
            segments.push(self.segment()?);
        }
        Ok(PathPattern { segments })
    }

    fn segment(&mut self) -> Result<Segment, ParseError> {
        let start = self.pos;
        if self.peek() == Some('{') {
            self.pos += 1;
            let Some(name) = self.ident() else {
                return Err(self.error_here(format!(
                    "expected a wildcard name after `{{`, found {}",
                    self.found()
                )));
            };
            if let Some(rest) = self.rest().strip_prefix("=**}") {
                self.pos = self.source.len() - rest.len();
                return Ok(Segment::Recursive(name.to_string()));
            }
            if self.peek() == Some('}') {
                self.pos += 1;
                return Ok(Segment::Wildcard(name.to_string()));
            }
            return Err(self.error_at(
                start,
                format!("expected `}}` or `=**}}` to close the wildcard `{{{name}`"),
            ));
        }
        let len = self
            .rest()
            .find(|c: char| !is_literal_segment(c))
            .unwrap_or(self.rest().len());
        if len == 0 {
            return Err(self.error_here(format!(
                "expected a path segment — a name, `{{wildcard}}` or `{{wildcard=**}}` — found {}",
                self.found()
            )));
        }
        self.pos += len;
        Ok(Segment::Literal(self.source[start..self.pos].to_string()))
    }

    /// `allow m1, m2 [: if <condition>] ;`, with `allow` already read.
    fn allow(&mut self, at: usize) -> Result<Allow, ParseError> {
        let mut methods = Vec::new();
        loop {
            self.skip_trivia()?;
            let method_at = self.pos;
            let Some(word) = self.ident() else {
                return Err(self.error_here(format!(
                    "expected a method after `allow`, found {}",
                    self.found()
                )));
            };
            let Some(method) = AllowMethod::from_name(word) else {
                return Err(self.error_at(
                    method_at,
                    format!(
                        "unknown method `{word}`; expected one of {}",
                        AllowMethod::NAMES.join(", ")
                    ),
                ));
            };
            methods.push(method);
            if !self.eat(',')? {
                break;
            }
        }

        let condition = if self.eat(':')? {
            self.skip_trivia()?;
            let if_at = self.pos;
            if self.ident() != Some("if") {
                return Err(self.error_at(
                    if_at,
                    format!("expected `if` after `:`, found {}", self.found_at(if_at)),
                ));
            }
            Some(self.condition()?)
        } else {
            None
        };

        // A statement ends at `;`, or at the `}` closing its block.
        if !self.eat(';')? && self.peek() != Some('}') {
            return Err(self.error_here(format!(
                "expected `;` or `: if <condition>` after the methods, found {}",
                self.found()
            )));
        }
        Ok(Allow {
            methods,
            condition,
            line: self.line_at(at),
        })
    }

    fn condition(&mut self) -> Result<Condition, ParseError> {
        self.skip_trivia()?;
        let start = self.pos;
        let source = self.balanced(Until::StatementEnd, start)?.trim();
        if source.is_empty() {
            return Err(self.error_at(start, "expected a condition after `if`".to_string()));
        }
        let expr = expr::parse(source).map_err(|error| self.expr_error(start, error))?;
        let (line, column) = self.position(start);
        Ok(Condition {
            source: source.to_string(),
            line,
            column,
            expr,
        })
    }

    /// `function name(a, b) { ... }`, with `function` already read.
    fn function(&mut self, at: usize) -> Result<Function, ParseError> {
        let name = self.expect_ident("a function name")?.to_string();
        self.expect('(', "after the function name")?;
        let mut params: Vec<String> = Vec::new();
        if !self.eat(')')? {
            loop {
                self.skip_trivia()?;
                let param_at = self.pos;
                let param = self.expect_ident("a parameter name")?;
                if params.iter().any(|p| p == param) {
                    return Err(
                        self.error_at(param_at, format!("parameter `{param}` is declared twice"))
                    );
                }
                params.push(param.to_string());
                if !self.eat(',')? {
                    self.expect(')', "to close the parameter list")?;
                    break;
                }
            }
        }
        self.expect('{', "to open the function body")?;
        let body_at = self.pos;
        let body = self.balanced(Until::BlockEnd, body_at)?;
        let returns = body
            .split(|c: char| !is_ident_continue(c))
            .any(|word| word == "return");
        if !returns {
            return Err(self.error_at(at, format!("function `{name}` has no `return`")));
        }
        let parsed = expr::parse_body(body).map_err(|error| self.expr_error(body_at, error))?;
        Ok(Function {
            name,
            params,
            body: body.trim().to_string(),
            parsed,
            line: self.line_at(at),
        })
    }

    /// Source from the cursor up to where `until` says, checking that every
    /// bracket and string in between closes. `start` is where the construct
    /// began, for an error that runs off the end.
    fn balanced(&mut self, until: Until, start: usize) -> Result<&'s str, ParseError> {
        let from = self.pos;
        let mut open: Vec<(char, usize)> = Vec::new();
        // The last character that is not whitespace or a comment, so that a
        // field such as `data.match` is not mistaken for a statement.
        let mut previous: Option<char> = None;
        loop {
            let Some(c) = self.peek() else {
                let what = match until {
                    Until::StatementEnd => "this condition never ends; expected `;`",
                    Until::BlockEnd => "this function body is never closed; expected `}`",
                };
                return Err(self.error_at(start, what.to_string()));
            };
            match c {
                '\'' | '"' => {
                    self.skip_string(c)?;
                    previous = Some(c);
                    continue;
                }
                c if is_ident_start(c) => {
                    let at = self.pos;
                    let word = self.ident().unwrap_or_default();
                    if previous != Some('.') && STATEMENT_KEYWORDS.contains(&word) {
                        return Err(self.error_at(at, format!("expected `;` before `{word}`")));
                    }
                    previous = word.chars().last();
                    continue;
                }
                '/' if self.rest().starts_with("//") || self.rest().starts_with("/*") => {
                    self.skip_trivia()?;
                    continue;
                }
                '(' | '[' | '{' => open.push((c, self.pos)),
                ')' | ']' | '}' => match open.pop() {
                    Some((opener, opened_at)) => {
                        if closer_of(opener) != c {
                            return Err(self.error_here(format!(
                                "`{c}` does not close the `{opener}` at line {}",
                                self.line_at(opened_at)
                            )));
                        }
                    }
                    None if c == '}' => {
                        let text = &self.source[from..self.pos];
                        if until == Until::BlockEnd {
                            self.pos += 1;
                        }
                        return Ok(text);
                    }
                    None => {
                        return Err(self.error_here(format!("`{c}` has no opening bracket")));
                    }
                },
                ';' if open.is_empty() && until == Until::StatementEnd => {
                    return Ok(&self.source[from..self.pos]);
                }
                _ => {}
            }
            if !c.is_whitespace() {
                previous = Some(c);
            }
            self.pos += c.len_utf8();
        }
    }
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_ident_continue(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Characters a literal `match` segment may hold. Brackets, quotes, `*`, `=`
/// and `$` are left out so that a mistyped wildcard or an expression is
/// refused rather than read as a document id.
fn is_literal_segment(c: char) -> bool {
    !c.is_whitespace() && !"/{}[]*=$;,:'\"`\\".contains(c)
}

fn closer_of(opener: char) -> char {
    match opener {
        '(' => ')',
        '[' => ']',
        _ => '}',
    }
}

#[cfg(test)]
mod tests {
    use super::super::path::{document_path, Binding};
    use super::*;

    /// The first example on the public rules structure page, plus a nested
    /// subcollection and a recursive wildcard.
    const CITIES: &str = r#"rules_version = '2';
service cloud.firestore {
  // A comment, and a /* block */ comment.
  function signedIn() {
    return request.auth != null;
  }
  match /databases/{database}/documents {
    match /cities/{city} {
      allow read;
      allow create, update: if signedIn() && request.resource.data.name is string;
      allow delete: if false;

      match /landmarks/{landmark} {
        function owner(uid) { let id = uid; return request.auth.uid == id; }
        allow read, write: if owner(resource.data.owner);
      }
    }
    match /{document=**} {
      allow get: if exists(/databases/$(database)/documents/admins/$(request.auth.uid));
    }
  }
}
"#;

    fn path(database: &str, rest: &str) -> Vec<String> {
        let segments: Vec<&str> = rest.split('/').filter(|s| !s.is_empty()).collect();
        document_path(database, &segments)
    }

    fn conditions(rules: &Rules, path: &[String], method: Method) -> Vec<Option<String>> {
        rules
            .applicable(path, method)
            .into_iter()
            .map(|applicable| {
                applicable
                    .allow
                    .condition
                    .as_ref()
                    .map(|c| c.source.clone())
            })
            .collect()
    }

    fn error(source: &str) -> ParseError {
        parse(source).expect_err(&format!("{source:?} must be refused"))
    }

    #[test]
    fn the_structure_is_read() {
        let rules = parse(CITIES).expect("parses");
        assert_eq!(rules.version, RulesVersion::V2);
        assert_eq!(rules.functions.len(), 1);
        assert_eq!(rules.functions[0].name, "signedIn");
        assert_eq!(rules.functions[0].body, "return request.auth != null;");

        let [documents] = rules.matches.as_slice() else {
            panic!("one top-level match: {:?}", rules.matches);
        };
        assert_eq!(
            documents.pattern.to_string(),
            "/databases/{database}/documents"
        );
        let [cities, everything] = documents.matches.as_slice() else {
            panic!("two nested matches");
        };
        assert_eq!(cities.pattern.to_string(), "/cities/{city}");
        assert_eq!(everything.pattern.to_string(), "/{document=**}");
        assert_eq!(cities.allows.len(), 3);
        assert_eq!(cities.allows[0].methods, [AllowMethod::Read]);
        assert_eq!(
            cities.allows[0].condition, None,
            "`allow read;` has no condition"
        );
        assert_eq!(
            cities.allows[1].methods,
            [AllowMethod::Create, AllowMethod::Update]
        );
        let condition = cities.allows[1].condition.as_ref().expect("a condition");
        assert_eq!(
            condition.source,
            "signedIn() && request.resource.data.name is string"
        );
        assert_eq!((condition.line, condition.column), (10, 32));

        let landmarks = &cities.matches[0];
        assert_eq!(landmarks.functions[0].params, ["uid"]);
        assert_eq!(landmarks.allows[0].line, 15);
    }

    #[test]
    fn a_document_gets_every_matching_allow_with_its_wildcards_bound() {
        let rules = parse(CITIES).expect("parses");
        let sf = path("(default)", "cities/SF");

        // `get` on a city: `allow read` under cities and `allow get` under the
        // recursive wildcard both apply — overlapping matches.
        let found = rules.applicable(&sf, Method::Get);
        assert_eq!(found.len(), 2);
        assert_eq!(
            found[0].bindings,
            vec![
                ("database".into(), Binding::Segment("(default)".into())),
                ("city".into(), Binding::Segment("SF".into())),
            ]
        );
        assert_eq!(
            found[1].bindings,
            vec![
                ("database".into(), Binding::Segment("(default)".into())),
                (
                    "document".into(),
                    Binding::Path(vec!["cities".into(), "SF".into()])
                ),
            ]
        );
        // `list` reaches only `allow read`.
        assert_eq!(conditions(&rules, &sf, Method::List), [None]);
        assert_eq!(
            conditions(&rules, &sf, Method::Delete),
            [Some("false".to_string())]
        );
    }

    #[test]
    fn a_parent_match_does_not_cover_its_subcollections() {
        let rules = parse(CITIES).expect("parses");
        let bridge = path("(default)", "cities/SF/landmarks/bridge");

        // `delete` on a landmark: only the landmarks block's `write`; the
        // cities block's `delete: if false` is not consulted.
        let found = rules.applicable(&bridge, Method::Delete);
        assert_eq!(found.len(), 1);
        assert_eq!(
            found[0].allow.condition.as_ref().expect("condition").source,
            "owner(resource.data.owner)"
        );
        // Functions in scope: the service's, then the landmarks block's.
        let names: Vec<&str> = found[0].functions.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["signedIn", "owner"]);
    }

    #[test]
    fn a_document_no_match_names_gets_nothing() {
        let source = "rules_version = '2';\nservice cloud.firestore {\n  match \
                      /databases/{database}/documents {\n    match /cities/{city} { allow read; }\n  }\n}\n";
        let rules = parse(source).expect("parses");
        assert!(rules
            .applicable(&path("(default)", "users/alice"), Method::Get)
            .is_empty());
        assert!(rules
            .applicable(&path("(default)", "cities/SF"), Method::Create)
            .is_empty());
        // The documents root itself is not a document a rule can name here.
        assert!(rules
            .applicable(&path("(default)", ""), Method::Get)
            .is_empty());
    }

    #[test]
    fn the_database_wildcard_binds_named_databases() {
        let rules = parse(CITIES).expect("parses");
        let found = rules.applicable(&path("tenant-a", "cities/SF"), Method::List);
        assert_eq!(
            found[0].bindings[0],
            ("database".into(), Binding::Segment("tenant-a".into()))
        );
    }

    #[test]
    fn a_collection_group_match_covers_the_collection_at_any_depth() {
        let source = "rules_version = '2';\nservice cloud.firestore {\n  match \
                      /databases/{database}/documents {\n    match /{path=**}/posts/{post} {\n      \
                      allow read;\n    }\n  }\n}\n";
        let rules = parse(source).expect("parses");
        for (document, depth) in [("posts/p1", 0), ("users/alice/posts/p1", 2)] {
            let found = rules.applicable(&path("(default)", document), Method::Get);
            assert_eq!(found.len(), 1, "{document}");
            let Binding::Path(covered) = &found[0].bindings[1].1 else {
                panic!("path is a path");
            };
            assert_eq!(covered.len(), depth, "{document}");
        }
        assert!(rules
            .applicable(&path("(default)", "users/alice"), Method::Get)
            .is_empty());
    }

    #[test]
    fn without_a_version_a_recursive_wildcard_needs_a_segment() {
        // Version 1 is the default: `{document=**}` matches one or more.
        let source = "service cloud.firestore {\n  match /databases/{database}/documents {\n    \
                      match /cities/{document=**} { allow read; }\n  }\n}\n";
        let rules = parse(source).expect("parses");
        assert_eq!(rules.version, RulesVersion::V1);
        assert_eq!(
            rules
                .applicable(&path("(default)", "cities/SF/landmarks/x"), Method::Get)
                .len(),
            1
        );
        // Under version 2 the same block would also cover the path
        // `/cities`; under version 1 it does not.
        assert!(rules
            .applicable(&path("(default)", "cities"), Method::Get)
            .is_empty());
        let v2 = parse(&format!("rules_version = '2';\n{source}")).expect("parses");
        assert_eq!(
            v2.applicable(&path("(default)", "cities"), Method::Get)
                .len(),
            1
        );
    }

    #[test]
    fn an_empty_service_and_the_loaders_minimal_file_parse() {
        for source in [
            "rules_version = '2';\nservice cloud.firestore {}\n",
            "service cloud.firestore {\n}",
            "rules_version = \"1\"; service cloud.firestore { match /{document=**} { allow read, write: if true; } }",
        ] {
            parse(source).unwrap_or_else(|error| panic!("{source:?}: {error}"));
        }
    }

    #[test]
    fn a_statement_may_end_at_the_closing_brace() {
        let rules = parse("service cloud.firestore { match /a/{b} { allow read: if true } }")
            .expect("parses");
        let allow = &rules.matches[0].allows[0];
        assert_eq!(allow.condition.as_ref().expect("condition").source, "true");
    }

    #[test]
    fn brackets_and_strings_inside_a_condition_are_balanced_not_split() {
        let source = r#"service cloud.firestore { match /a/{b} {
            allow update: if request.resource.data.keys().hasOnly(['x;', "}"]) && {'k': 1}.k == 1;
        } }"#;
        let rules = parse(source).expect("parses");
        assert_eq!(
            rules.matches[0].allows[0]
                .condition
                .as_ref()
                .expect("condition")
                .source,
            r#"request.resource.data.keys().hasOnly(['x;', "}"]) && {'k': 1}.k == 1"#
        );
    }

    #[test]
    fn broken_files_are_refused_with_a_line_and_column() {
        for (source, line, column, expected) in [
            ("", 1, 1, "no `service cloud.firestore` block"),
            ("rules_version = '3';\nservice cloud.firestore {}", 1, 17, "unknown rules_version '3'"),
            ("rules_version = '2'\nservice cloud.firestore {}", 2, 1, "expected `;`"),
            ("service firebase.storage {}", 1, 9, "`service firebase.storage`"),
            ("service cloud.firestore {", 1, 1, "never closed"),
            ("service cloud.firestore {} service cloud.firestore {}", 1, 28, "one `service"),
            ("service cloud.firestore {\n  allow read;\n}", 2, 3, "inside a `match`"),
            ("service cloud.firestore {\n  match /a/{b} {\n    allow reed;\n  }\n}", 3, 11, "unknown method `reed`"),
            ("service cloud.firestore {\n  match /a/{b} {\n    allow read: true;\n  }\n}", 3, 17, "expected `if`"),
            ("service cloud.firestore {\n  match /a/{b} {\n    allow read: if ;\n  }\n}", 3, 20, "expected a condition"),
            ("service cloud.firestore {\n  match /a/{b} {\n    allow read: if (a;\n  }\n}", 4, 3, "does not close the `(`"),
            ("service cloud.firestore {\n  match /a/{b} {\n    allow read: if a);\n  }\n}", 3, 21, "has no opening bracket"),
            ("service cloud.firestore {\n  match /a/{b} {\n    allow read: if 'x;\n  }\n}", 3, 20, "string is never closed"),
            ("service cloud.firestore {\n  match /a/{b} {\n    allow read: if true\n", 3, 20, "never ends"),
            ("service cloud.firestore {\n  match /a/{b} {\n    deny read;\n  }\n}", 3, 5, "found `deny`"),
            ("service cloud.firestore {\n  match a/{b} { }\n}", 2, 9, "starting with `/`"),
            ("service cloud.firestore {\n  match /a/ { }\n}", 2, 12, "expected a path segment"),
            ("service cloud.firestore {\n  match /a/** { }\n}", 2, 12, "expected a path segment"),
            ("service cloud.firestore {\n  match /a/{b=*} { }\n}", 2, 12, "close the wildcard"),
            ("service cloud.firestore {\n  match /a/{} { }\n}", 2, 13, "wildcard name"),
            ("service cloud.firestore {\n  match /{a=**}/b/{c=**} { }\n}", 2, 9, "more than one recursive"),
            ("service cloud.firestore {\n  match /{a=**}/b/{c} { }\n}", 2, 9, "must end the path"),
            ("rules_version = '2';\nservice cloud.firestore {\n  match /{a=**} {\n    match /b/{c=**} { }\n  }\n}", 4, 11, "at most one per path"),
            ("service cloud.firestore {\n  match /a/{b} {\n    allow read: if false\n    allow write;\n  }\n}", 4, 5, "expected `;` before `allow`"),
            ("service cloud.firestore {\n  match /a/{b} {\n    allow read: if false\n    match /c/{d} { allow write; }\n  }\n}", 4, 5, "expected `;` before `match`"),
            ("service cloud.firestore {\n  function f() { return 1\n  function g() { return 2; } }\n}", 3, 3, "expected `;` before `function`"),
            ("service cloud.firestore {\n  match /a/{b} {\n    allow read: if x == 'a\\\n';\n  }\n}", 3, 25, "string is never closed"),
            ("service cloud.firestore {\n  match /{a=**} {\n    match /b/{c} { }\n  }\n}", 3, 11, "must end the path"),
            ("service cloud.firestore {\n  match /a/{id} {\n    match /b/{id} { }\n  }\n}", 3, 11, "`id` is already bound"),
            ("service cloud.firestore {\n  function f() { true }\n}", 2, 3, "has no `return`"),
            ("service cloud.firestore {\n  function f(a, a) { return a; }\n}", 2, 17, "declared twice"),
            ("service cloud.firestore {\n  function f() { return 1; }\n  function f() { return 2; }\n}", 3, 3, "declared twice"),
            ("service cloud.firestore {\n  function f() { return (1; }\n}", 2, 29, "does not close"),
            ("service cloud.firestore { /* never closed }", 1, 27, "comment is never closed"),
            ("match /a/{b} { allow read; }", 1, 1, "expected `service cloud.firestore`"),
            ("service cloud.firestore {}\nrules_version = '2';", 2, 1, "unexpected `rules_version`"),
        ] {
            let refused = error(source);
            assert!(
                refused.message.contains(expected),
                "{source:?}: {refused} should mention {expected:?}"
            );
            assert_eq!(
                (refused.line, refused.column),
                (line, column),
                "{source:?}: {refused}"
            );
        }
    }

    #[test]
    fn statement_words_are_fields_or_strings_inside_a_condition() {
        let source = "service cloud.firestore { match /a/{b} {\n  allow read: if \
                      resource.data.match == 'allow' && request.resource.data.function \
                      in {'match': 1};\n} }";
        let rules = parse(source).expect("parses");
        assert!(rules.matches[0].allows[0]
            .condition
            .as_ref()
            .expect("condition")
            .source
            .ends_with("in {'match': 1}"));
    }

    #[test]
    fn match_blocks_nest_only_so_deep() {
        let nested = |depth: usize| {
            format!(
                "service cloud.firestore {{ {}{} }}",
                "match /a {".repeat(depth),
                "}".repeat(depth)
            )
        };
        parse(&nested(MAX_MATCH_DEPTH)).expect("the deepest allowed nesting parses");
        let refused = error(&nested(MAX_MATCH_DEPTH + 1));
        assert!(refused.message.contains("nest more than"), "{refused}");

        // Far deeper than the stack could recurse is refused, not a crash.
        let refused = error(&nested(100_000));
        assert!(refused.message.contains("nest more than"), "{refused}");
    }

    #[test]
    fn an_error_reads_as_line_column_message() {
        let refused = error("service cloud.firestore {\n  match /a/{b} {\n    allow reed;\n  }\n}");
        assert!(
            refused
                .to_string()
                .starts_with("3:11: unknown method `reed`"),
            "{refused}"
        );
    }
}
