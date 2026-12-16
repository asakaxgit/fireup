//! Evaluating a rules expression.
//!
//! Semantics follow the public [rules language](https://firebase.google.com/docs/rules/rules-language)
//! and [conditions](https://firebase.google.com/docs/firestore/security/rules-conditions)
//! pages:
//!
//! * a condition allows a request only when it evaluates to `true`; anything
//!   else — `false`, a non-boolean, or an error — does not;
//! * reading a field a map does not have, or any field of `null`, is an error;
//! * `&&` and `||` tolerate an error on one side when the other side decides
//!   the result: `error || true` is `true` and `error && false` is `false`;
//! * `==` between different types is `false`, except that an `int` and a
//!   `float` compare as numbers.
//!
//! What the MVP does not serve — `diff()`, `matches()`, timestamp and duration
//! arithmetic, `math.*`, `getAfter()` — evaluates to an error, and so denies.
//! The full list is in the fidelity matrix in `docs/local/README.md`.
//!
//! `get()` and `exists()` read documents, which the evaluator cannot do
//! itself: it is synchronous, and the store is not. A lookup the
//! [`Documents`] it was given cannot answer stops evaluation with
//! [`Failure::Need`]; the caller fetches that document and evaluates again.
//! Evaluation is pure, so the second run takes the same path up to the same
//! lookup and continues past it.

use std::collections::BTreeMap;
use std::sync::Arc;

use prost_types::Timestamp;

use super::expr::{BinaryOp, Body, Expr, PathPart, TypeName};
use super::syntax::Function;

/// How deep function calls may nest. The documented limit is 20.
pub const MAX_CALL_DEPTH: usize = 20;

/// How many expression levels one evaluation may be inside at once, across
/// function calls. Each level is a stack frame; this keeps a ruleset of
/// deeply nested functions from exhausting the stack.
const MAX_EVAL_DEPTH: usize = 400;

/// A rules value.
#[derive(Debug, Clone)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    String(String),
    Bytes(Arc<Vec<u8>>),
    Timestamp(Timestamp),
    LatLng(f64, f64),
    List(Arc<Vec<Value>>),
    Map(Arc<BTreeMap<String, Value>>),
    /// A path's segments, e.g. `databases`, `(default)`, `documents`, ...
    Path(Arc<Vec<String>>),
}

impl Value {
    pub fn map(entries: BTreeMap<String, Value>) -> Self {
        Self::Map(Arc::new(entries))
    }

    pub fn list(items: Vec<Value>) -> Self {
        Self::List(Arc::new(items))
    }

    pub fn path(segments: Vec<String>) -> Self {
        Self::Path(Arc::new(segments))
    }

    /// The type name `is` would match, for messages.
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::Null => "null",
            Self::Bool(_) => "bool",
            Self::Int(_) => "int",
            Self::Float(_) => "float",
            Self::String(_) => "string",
            Self::Bytes(_) => "bytes",
            Self::Timestamp(_) => "timestamp",
            Self::LatLng(..) => "latlng",
            Self::List(_) => "list",
            Self::Map(_) => "map",
            Self::Path(_) => "path",
        }
    }

    fn is(&self, type_name: TypeName) -> bool {
        matches!(
            (type_name, self),
            (TypeName::Bool, Self::Bool(_))
                | (TypeName::Bytes, Self::Bytes(_))
                | (TypeName::Float, Self::Float(_))
                | (TypeName::Int, Self::Int(_))
                | (TypeName::LatLng, Self::LatLng(..))
                | (TypeName::List, Self::List(_))
                | (TypeName::Map, Self::Map(_))
                | (TypeName::Number, Self::Int(_) | Self::Float(_))
                | (TypeName::Path, Self::Path(_))
                | (TypeName::String, Self::String(_))
                | (TypeName::Timestamp, Self::Timestamp(_))
        )
    }
}

/// Rules equality: structural, with `int` and `float` compared as numbers
/// and different types unequal.
pub fn equal(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Null, Value::Null) => true,
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::Int(a), Value::Int(b)) => a == b,
        (Value::Float(a), Value::Float(b)) => a == b,
        (Value::Int(a), Value::Float(b)) | (Value::Float(b), Value::Int(a)) => {
            int_equals_float(*a, *b)
        }
        (Value::String(a), Value::String(b)) => a == b,
        (Value::Bytes(a), Value::Bytes(b)) => a == b,
        (Value::Timestamp(a), Value::Timestamp(b)) => a == b,
        (Value::LatLng(a, b), Value::LatLng(c, d)) => a == c && b == d,
        (Value::Path(a), Value::Path(b)) => a == b,
        (Value::List(a), Value::List(b)) => {
            a.len() == b.len() && a.iter().zip(b.iter()).all(|(a, b)| equal(a, b))
        }
        (Value::Map(a), Value::Map(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(key, value)| b.get(key).is_some_and(|other| equal(value, other)))
        }
        _ => false,
    }
}

/// The floats an `i64` cast is exact for: every whole one in this range.
const INT_RANGE: std::ops::Range<f64> = -9_223_372_036_854_775_808.0..9_223_372_036_854_775_808.0;

/// Exact: `9007199254740993 == 9007199254740992.0` is `false`, which casting
/// the int to a float would get wrong.
fn int_equals_float(int: i64, float: f64) -> bool {
    float.fract() == 0.0 && INT_RANGE.contains(&float) && float as i64 == int
}

/// Why an expression did not produce a value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// The expression is an error, which denies. The message says why, for
    /// the denial and the log.
    Error(String),
    /// A `get()` or `exists()` needs this document — its path segments from
    /// `databases` on — before evaluation can go on.
    Need(Vec<String>),
}

fn error<T>(message: impl Into<String>) -> Result<T, Failure> {
    Err(Failure::Error(message.into()))
}

/// What a document lookup found.
pub enum Lookup {
    /// The document, as a `resource` value.
    Found(Value),
    Missing,
    /// Not fetched yet.
    Unknown,
    /// Not allowed: the lookup limit was reached, or the path is outside what
    /// `get()` may read.
    Refused(String),
}

/// The documents `get()` and `exists()` read.
pub trait Documents {
    /// `path` is a document path's segments from `databases` on.
    fn lookup(&self, path: &[String]) -> Lookup;
}

/// Everything one condition is evaluated against.
pub struct Scope<'a> {
    /// `request` and `resource`.
    pub globals: &'a BTreeMap<String, Value>,
    /// The match path's wildcard values.
    pub bindings: &'a BTreeMap<String, Value>,
    /// The functions in scope, outermost first.
    pub functions: &'a [&'a Function],
    /// The functions declared directly in the `service` block. They do not see
    /// wildcard values, which only exist inside a `match`.
    pub service_functions: &'a [Function],
    /// The database the request is for; `get()` reads only within it.
    pub database: &'a str,
    pub documents: &'a dyn Documents,
}

/// Evaluate `condition`. `Ok(true)` allows; everything else does not.
pub fn evaluate(condition: &Expr, scope: &Scope<'_>) -> Result<Value, Failure> {
    let mut evaluator = Evaluator {
        scope,
        calls: 0,
        depth: 0,
    };
    evaluator.eval(condition, &Frame::top())
}

/// The names visible at one point: a function's parameters and `let`s, and
/// whether the match path's wildcards are in view.
struct Frame {
    locals: Vec<(String, Value)>,
    sees_bindings: bool,
}

impl Frame {
    fn top() -> Self {
        Self {
            locals: Vec::new(),
            sees_bindings: true,
        }
    }

    fn get(&self, name: &str) -> Option<&Value> {
        self.locals
            .iter()
            .rev()
            .find(|(bound, _)| bound == name)
            .map(|(_, value)| value)
    }
}

struct Evaluator<'s, 'a> {
    scope: &'s Scope<'a>,
    calls: usize,
    depth: usize,
}

impl Evaluator<'_, '_> {
    fn eval(&mut self, expr: &Expr, frame: &Frame) -> Result<Value, Failure> {
        if self.depth >= MAX_EVAL_DEPTH {
            return error(format!(
                "evaluation went more than {MAX_EVAL_DEPTH} levels deep"
            ));
        }
        self.depth += 1;
        let result = self.eval_inner(expr, frame);
        self.depth -= 1;
        result
    }

    fn eval_inner(&mut self, expr: &Expr, frame: &Frame) -> Result<Value, Failure> {
        match expr {
            Expr::Null => Ok(Value::Null),
            Expr::Bool(value) => Ok(Value::Bool(*value)),
            Expr::Int(value) => Ok(Value::Int(*value)),
            Expr::Float(bits) => Ok(Value::Float(f64::from_bits(*bits))),
            Expr::String(value) => Ok(Value::String(value.clone())),
            Expr::List(items) => Ok(Value::list(
                items
                    .iter()
                    .map(|item| self.eval(item, frame))
                    .collect::<Result<_, _>>()?,
            )),
            Expr::Map(entries) => Ok(Value::map(
                entries
                    .iter()
                    .map(|(key, value)| Ok((key.clone(), self.eval(value, frame)?)))
                    .collect::<Result<_, Failure>>()?,
            )),
            Expr::Path(parts) => self.path(parts, frame),
            Expr::Name(name) => self.name(name, frame),
            Expr::Field(target, name) => {
                let target = self.eval(target, frame)?;
                field(&target, name)
            }
            Expr::Index(target, index) => {
                let target = self.eval(target, frame)?;
                let index = self.eval(index, frame)?;
                self.index(&target, &index)
            }
            Expr::Call(name, args) => self.call(name, args, frame),
            Expr::Method(target, name, args) => {
                let target = self.eval(target, frame)?;
                let args = args
                    .iter()
                    .map(|arg| self.eval(arg, frame))
                    .collect::<Result<Vec<_>, _>>()?;
                method(&target, name, &args)
            }
            Expr::Not(operand) => match self.eval(operand, frame)? {
                Value::Bool(value) => Ok(Value::Bool(!value)),
                other => error(format!("`!` needs a bool, not a {}", other.type_name())),
            },
            Expr::Negate(operand) => match self.eval(operand, frame)? {
                Value::Int(value) => value
                    .checked_neg()
                    .map(Value::Int)
                    .ok_or_else(|| Failure::Error("integer overflow".into())),
                Value::Float(value) => Ok(Value::Float(-value)),
                other => error(format!("`-` needs a number, not a {}", other.type_name())),
            },
            Expr::Binary(BinaryOp::And, left, right) => self.logical(false, left, right, frame),
            Expr::Binary(BinaryOp::Or, left, right) => self.logical(true, left, right, frame),
            Expr::Binary(op, left, right) => {
                let left = self.eval(left, frame)?;
                let right = self.eval(right, frame)?;
                binary(*op, &left, &right)
            }
            Expr::Is(operand, type_name) => {
                Ok(Value::Bool(self.eval(operand, frame)?.is(*type_name)))
            }
            Expr::Ternary(condition, then, otherwise) => match self.eval(condition, frame)? {
                Value::Bool(true) => self.eval(then, frame),
                Value::Bool(false) => self.eval(otherwise, frame),
                other => error(format!(
                    "a `? :` condition must be a bool, not a {}",
                    other.type_name()
                )),
            },
        }
    }

    /// `&&` (`decides` false) or `||` (`decides` true), with an error on one
    /// side forgiven when the other side alone decides the result. A pending
    /// lookup is never forgiven: until the document is fetched nobody knows
    /// what that side is.
    fn logical(
        &mut self,
        decides: bool,
        left: &Expr,
        right: &Expr,
        frame: &Frame,
    ) -> Result<Value, Failure> {
        let symbol = if decides { "||" } else { "&&" };
        let left = match self.eval(left, frame) {
            Ok(Value::Bool(value)) if value == decides => return Ok(Value::Bool(decides)),
            Ok(Value::Bool(_)) => Ok(()),
            Ok(other) => Err(format!(
                "`{symbol}` needs bools, not a {}",
                other.type_name()
            )),
            Err(Failure::Error(message)) => Err(message),
            Err(need) => return Err(need),
        };
        match self.eval(right, frame) {
            Ok(Value::Bool(value)) if value == decides => Ok(Value::Bool(decides)),
            Ok(Value::Bool(value)) => match left {
                Ok(()) => Ok(Value::Bool(value)),
                Err(message) => error(message),
            },
            Ok(other) => error(format!(
                "`{symbol}` needs bools, not a {}",
                other.type_name()
            )),
            Err(failure) => Err(failure),
        }
    }

    fn name(&self, name: &str, frame: &Frame) -> Result<Value, Failure> {
        if let Some(value) = frame.get(name) {
            return Ok(value.clone());
        }
        if frame.sees_bindings {
            if let Some(value) = self.scope.bindings.get(name) {
                return Ok(value.clone());
            }
        }
        if let Some(value) = self.scope.globals.get(name) {
            return Ok(value.clone());
        }
        error(format!("`{name}` is not defined here"))
    }

    fn path(&mut self, parts: &[PathPart], frame: &Frame) -> Result<Value, Failure> {
        let mut segments = Vec::with_capacity(parts.len());
        for part in parts {
            match part {
                PathPart::Literal(text) => segments.push(text.clone()),
                PathPart::Interpolated(expr) => match self.eval(expr, frame)? {
                    Value::String(text) if !text.is_empty() && !text.contains('/') => {
                        segments.push(text)
                    }
                    Value::String(text) => {
                        return error(format!(
                            "`$(...)` gave {text:?}, which is not one path segment"
                        ))
                    }
                    Value::Path(inner) => segments.extend(inner.iter().cloned()),
                    other => {
                        return error(format!(
                            "`$(...)` needs a string or a path, not a {}",
                            other.type_name()
                        ))
                    }
                },
            }
        }
        Ok(Value::path(segments))
    }

    fn index(&self, target: &Value, index: &Value) -> Result<Value, Failure> {
        match (target, index) {
            (Value::List(items), Value::Int(at)) => usize::try_from(*at)
                .ok()
                .and_then(|at| items.get(at))
                .cloned()
                .ok_or_else(|| {
                    Failure::Error(format!("index {at} is outside a list of {}", items.len()))
                }),
            (Value::Map(_), Value::String(key)) => field(target, key),
            (Value::Path(segments), Value::Int(at)) => usize::try_from(*at)
                .ok()
                .and_then(|at| segments.get(at))
                .map(|segment| Value::String(segment.clone()))
                .ok_or_else(|| Failure::Error(format!("index {at} is outside the path"))),
            _ => error(format!(
                "a {} cannot be indexed by a {}",
                target.type_name(),
                index.type_name()
            )),
        }
    }

    fn call(&mut self, name: &str, args: &[Expr], frame: &Frame) -> Result<Value, Failure> {
        let args = args
            .iter()
            .map(|arg| self.eval(arg, frame))
            .collect::<Result<Vec<_>, _>>()?;
        match name {
            "get" | "exists" => return self.read_document(name, &args),
            "getAfter" | "existsAfter" => {
                return error(format!("{name}() is not served by fireup local yet"))
            }
            _ => {}
        }
        if let Some(function) = self
            .scope
            .functions
            .iter()
            .rev()
            .find(|function| function.name == name)
        {
            return self.call_declared(function, args);
        }
        match (name, args.as_slice()) {
            ("int", [value]) => to_int(value),
            ("float", [value]) => to_float(value),
            ("string", [value]) => to_string(value),
            ("debug", [value]) => Ok(value.clone()),
            ("path", [Value::String(text)]) => Ok(Value::path(
                text.trim_start_matches('/')
                    .split('/')
                    .map(str::to_string)
                    .collect(),
            )),
            _ => error(format!(
                "`{name}()` with {} argument(s) is not a function fireup local knows",
                args.len()
            )),
        }
    }

    fn call_declared(&mut self, function: &Function, args: Vec<Value>) -> Result<Value, Failure> {
        if args.len() != function.params.len() {
            return error(format!(
                "`{}()` takes {} argument(s), not {}",
                function.name,
                function.params.len(),
                args.len()
            ));
        }
        if self.calls >= MAX_CALL_DEPTH {
            return error(format!(
                "function calls nest more than {MAX_CALL_DEPTH} deep"
            ));
        }
        let declared_in_service = self
            .scope
            .service_functions
            .as_ptr_range()
            .contains(&std::ptr::from_ref(function));
        let mut frame = Frame {
            locals: function.params.iter().cloned().zip(args).collect(),
            sees_bindings: !declared_in_service,
        };
        self.calls += 1;
        let result = self.run_body(&function.parsed, &mut frame);
        self.calls -= 1;
        result
    }

    fn run_body(&mut self, body: &Body, frame: &mut Frame) -> Result<Value, Failure> {
        for (name, expr) in &body.lets {
            let value = self.eval(expr, frame)?;
            frame.locals.push((name.clone(), value));
        }
        self.eval(&body.returns, frame)
    }

    fn read_document(&self, name: &str, args: &[Value]) -> Result<Value, Failure> {
        let [Value::Path(path)] = args else {
            return error(format!("{name}() takes one path"));
        };
        let documents = path.get(3..).unwrap_or_default();
        let shaped = path.len() >= 5
            && path[0] == "databases"
            && path[2] == "documents"
            && documents.len() % 2 == 0
            && documents.iter().all(|segment| !segment.is_empty());
        if !shaped {
            return error(format!(
                "{name}() needs a document path such as /databases/$(database)/documents/c/d, \
                 not /{}",
                path.join("/")
            ));
        }
        if path[1] != self.scope.database {
            return error(format!(
                "{name}() reads only this request's database ({}), not {}",
                self.scope.database, path[1]
            ));
        }
        let exists = name == "exists";
        match self.scope.documents.lookup(path) {
            Lookup::Found(resource) => Ok(if exists { Value::Bool(true) } else { resource }),
            Lookup::Missing => Ok(if exists {
                Value::Bool(false)
            } else {
                Value::Null
            }),
            Lookup::Unknown => Err(Failure::Need(path.to_vec())),
            Lookup::Refused(reason) => error(reason),
        }
    }
}

fn field(target: &Value, name: &str) -> Result<Value, Failure> {
    match target {
        Value::Map(entries) => entries
            .get(name)
            .cloned()
            .ok_or_else(|| Failure::Error(format!("the map has no field `{name}`"))),
        Value::Null => error(format!("`.{name}` of null")),
        other => error(format!("a {} has no field `{name}`", other.type_name())),
    }
}

fn binary(op: BinaryOp, left: &Value, right: &Value) -> Result<Value, Failure> {
    use Value::{Float, Int};
    let mismatch = || {
        Failure::Error(format!(
            "`{}` does not take a {} and a {}",
            op.symbol(),
            left.type_name(),
            right.type_name()
        ))
    };
    let overflow = || Failure::Error("integer overflow".to_string());
    Ok(match op {
        BinaryOp::Eq => Value::Bool(equal(left, right)),
        BinaryOp::Ne => Value::Bool(!equal(left, right)),
        BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
            let ordering = compare(left, right).ok_or_else(mismatch)?;
            Value::Bool(match op {
                BinaryOp::Lt => ordering.is_lt(),
                BinaryOp::Le => ordering.is_le(),
                BinaryOp::Gt => ordering.is_gt(),
                _ => ordering.is_ge(),
            })
        }
        BinaryOp::In => match right {
            Value::List(items) => Value::Bool(items.iter().any(|item| equal(item, left))),
            Value::Map(entries) => match left {
                Value::String(key) => Value::Bool(entries.contains_key(key)),
                _ => return Err(mismatch()),
            },
            _ => return Err(mismatch()),
        },
        BinaryOp::Add => match (left, right) {
            (Int(a), Int(b)) => Int(a.checked_add(*b).ok_or_else(overflow)?),
            (Value::String(a), Value::String(b)) => Value::String(format!("{a}{b}")),
            (Value::List(a), Value::List(b)) => {
                Value::list(a.iter().chain(b.iter()).cloned().collect())
            }
            _ => Float(
                floats(left, right)
                    .ok_or_else(mismatch)
                    .map(|(a, b)| a + b)?,
            ),
        },
        BinaryOp::Sub => match (left, right) {
            (Int(a), Int(b)) => Int(a.checked_sub(*b).ok_or_else(overflow)?),
            _ => Float(
                floats(left, right)
                    .ok_or_else(mismatch)
                    .map(|(a, b)| a - b)?,
            ),
        },
        BinaryOp::Mul => match (left, right) {
            (Int(a), Int(b)) => Int(a.checked_mul(*b).ok_or_else(overflow)?),
            _ => Float(
                floats(left, right)
                    .ok_or_else(mismatch)
                    .map(|(a, b)| a * b)?,
            ),
        },
        BinaryOp::Div => match (left, right) {
            (Int(_), Int(0)) => return error("division by zero"),
            (Int(a), Int(b)) => Int(a.checked_div(*b).ok_or_else(overflow)?),
            _ => Float(
                floats(left, right)
                    .ok_or_else(mismatch)
                    .map(|(a, b)| a / b)?,
            ),
        },
        BinaryOp::Rem => match (left, right) {
            (Int(_), Int(0)) => return error("modulo by zero"),
            (Int(a), Int(b)) => Int(a.checked_rem(*b).ok_or_else(overflow)?),
            _ => Float(
                floats(left, right)
                    .ok_or_else(mismatch)
                    .map(|(a, b)| a % b)?,
            ),
        },
        BinaryOp::And | BinaryOp::Or => unreachable!("evaluated by `logical`"),
    })
}

/// Both sides as floats, when both are numbers.
fn floats(left: &Value, right: &Value) -> Option<(f64, f64)> {
    let float = |value: &Value| match value {
        Value::Int(int) => Some(*int as f64),
        Value::Float(float) => Some(*float),
        _ => None,
    };
    Some((float(left)?, float(right)?))
}

fn compare(left: &Value, right: &Value) -> Option<std::cmp::Ordering> {
    match (left, right) {
        (Value::Int(a), Value::Int(b)) => Some(a.cmp(b)),
        (Value::String(a), Value::String(b)) => Some(a.cmp(b)),
        (Value::Timestamp(a), Value::Timestamp(b)) => {
            Some((a.seconds, a.nanos).cmp(&(b.seconds, b.nanos)))
        }
        _ => {
            let (a, b) = floats(left, right)?;
            a.partial_cmp(&b)
        }
    }
}

fn method(target: &Value, name: &str, args: &[Value]) -> Result<Value, Failure> {
    let list_arg = |args: &[Value]| -> Result<Arc<Vec<Value>>, Failure> {
        match args {
            [Value::List(items)] => Ok(items.clone()),
            _ => error(format!("`{name}()` takes one list")),
        }
    };
    match (target, name, args) {
        (Value::String(text), "size", []) => Ok(Value::Int(text.chars().count() as i64)),
        (Value::String(text), "lower", []) => Ok(Value::String(text.to_lowercase())),
        (Value::String(text), "upper", []) => Ok(Value::String(text.to_uppercase())),
        (Value::String(text), "trim", []) => Ok(Value::String(text.trim().to_string())),
        (Value::Bytes(bytes), "size", []) => Ok(Value::Int(bytes.len() as i64)),
        (Value::List(items), "size", []) => Ok(Value::Int(items.len() as i64)),
        (Value::List(items), "hasAll", _) => {
            let wanted = list_arg(args)?;
            Ok(Value::Bool(
                wanted
                    .iter()
                    .all(|want| items.iter().any(|item| equal(item, want))),
            ))
        }
        (Value::List(items), "hasAny", _) => {
            let wanted = list_arg(args)?;
            Ok(Value::Bool(
                wanted
                    .iter()
                    .any(|want| items.iter().any(|item| equal(item, want))),
            ))
        }
        (Value::List(items), "hasOnly", _) => {
            let allowed = list_arg(args)?;
            Ok(Value::Bool(items.iter().all(|item| {
                allowed.iter().any(|allow| equal(item, allow))
            })))
        }
        (Value::List(items), "concat", _) => {
            let more = list_arg(args)?;
            Ok(Value::list(
                items.iter().chain(more.iter()).cloned().collect(),
            ))
        }
        (Value::Map(entries), "size", []) => Ok(Value::Int(entries.len() as i64)),
        (Value::Map(entries), "keys", []) => Ok(Value::list(
            entries.keys().cloned().map(Value::String).collect(),
        )),
        (Value::Map(entries), "values", []) => Ok(Value::list(entries.values().cloned().collect())),
        (Value::Map(_), "get", [key, default]) => map_get(target, key, default),
        _ => error(format!(
            "`{name}()` on a {} with {} argument(s) is not served by fireup local",
            target.type_name(),
            args.len()
        )),
    }
}

/// `map.get(key, default)`, where `key` is a field name or a list of them
/// naming a nested field.
fn map_get(map: &Value, key: &Value, default: &Value) -> Result<Value, Failure> {
    let keys: Vec<&str> = match key {
        Value::String(key) => vec![key.as_str()],
        Value::List(keys) => keys
            .iter()
            .map(|key| match key {
                Value::String(key) => Ok(key.as_str()),
                other => error(format!(
                    "a map key must be a string, not a {}",
                    other.type_name()
                )),
            })
            .collect::<Result<_, _>>()?,
        other => {
            return error(format!(
                "`get()` takes a key or a list of keys, not a {}",
                other.type_name()
            ))
        }
    };
    let mut current = map;
    for key in keys {
        let Value::Map(entries) = current else {
            return Ok(default.clone());
        };
        match entries.get(key) {
            Some(value) => current = value,
            None => return Ok(default.clone()),
        }
    }
    Ok(current.clone())
}

fn to_int(value: &Value) -> Result<Value, Failure> {
    match value {
        Value::Int(int) => Ok(Value::Int(*int)),
        Value::Float(float) if INT_RANGE.contains(float) => Ok(Value::Int(float.trunc() as i64)),
        Value::String(text) => text
            .trim()
            .parse()
            .map(Value::Int)
            .map_err(|_| Failure::Error(format!("int() cannot read {text:?}"))),
        other => error(format!("int() cannot convert a {}", other.type_name())),
    }
}

fn to_float(value: &Value) -> Result<Value, Failure> {
    match value {
        Value::Int(int) => Ok(Value::Float(*int as f64)),
        Value::Float(float) => Ok(Value::Float(*float)),
        Value::String(text) => text
            .trim()
            .parse()
            .map(Value::Float)
            .map_err(|_| Failure::Error(format!("float() cannot read {text:?}"))),
        other => error(format!("float() cannot convert a {}", other.type_name())),
    }
}

fn to_string(value: &Value) -> Result<Value, Failure> {
    Ok(Value::String(match value {
        Value::Null => "null".to_string(),
        Value::Bool(value) => value.to_string(),
        Value::Int(value) => value.to_string(),
        Value::Float(value) => value.to_string(),
        Value::String(value) => value.clone(),
        Value::Path(segments) => format!("/{}", segments.join("/")),
        other => return error(format!("string() cannot convert a {}", other.type_name())),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local::rules::expr;

    struct NoDocuments;

    impl Documents for NoDocuments {
        fn lookup(&self, _path: &[String]) -> Lookup {
            Lookup::Unknown
        }
    }

    struct OneDocument;

    impl Documents for OneDocument {
        fn lookup(&self, path: &[String]) -> Lookup {
            if path.last().map(String::as_str) == Some("alice") {
                let data = BTreeMap::from([("role".to_string(), Value::String("admin".into()))]);
                Lookup::Found(Value::map(BTreeMap::from([(
                    "data".to_string(),
                    Value::map(data),
                )])))
            } else {
                Lookup::Missing
            }
        }
    }

    fn globals() -> BTreeMap<String, Value> {
        let token = BTreeMap::from([("admin".to_string(), Value::Bool(true))]);
        let auth = BTreeMap::from([
            ("uid".to_string(), Value::String("alice".into())),
            ("token".to_string(), Value::map(token)),
        ]);
        let data = BTreeMap::from([
            ("owner".to_string(), Value::String("alice".into())),
            ("count".to_string(), Value::Int(3)),
            (
                "tags".to_string(),
                Value::list(vec![Value::String("a".into()), Value::String("b".into())]),
            ),
        ]);
        BTreeMap::from([
            (
                "request".to_string(),
                Value::map(BTreeMap::from([("auth".to_string(), Value::map(auth))])),
            ),
            (
                "resource".to_string(),
                Value::map(BTreeMap::from([("data".to_string(), Value::map(data))])),
            ),
        ])
    }

    fn run_with(
        source: &str,
        functions: &[Function],
        documents: &dyn Documents,
    ) -> Result<Value, Failure> {
        let globals = globals();
        let bindings = BTreeMap::from([
            ("database".to_string(), Value::String("(default)".into())),
            ("userId".to_string(), Value::String("alice".into())),
        ]);
        let in_scope: Vec<&Function> = functions.iter().collect();
        let scope = Scope {
            globals: &globals,
            bindings: &bindings,
            functions: &in_scope,
            service_functions: &[],
            database: "(default)",
            documents,
        };
        evaluate(&expr::parse(source).expect("parses"), &scope)
    }

    fn run(source: &str) -> Result<Value, Failure> {
        run_with(source, &[], &NoDocuments)
    }

    fn allows(source: &str) -> bool {
        matches!(run(source), Ok(Value::Bool(true)))
    }

    fn function(name: &str, params: &[&str], body: &str) -> Function {
        Function {
            name: name.to_string(),
            params: params.iter().map(|p| p.to_string()).collect(),
            body: body.to_string(),
            parsed: expr::parse_body(body).expect("body parses"),
            line: 1,
        }
    }

    #[test]
    fn auth_and_data_fields_compare() {
        assert!(allows("request.auth != null"));
        assert!(allows("request.auth.uid == userId"));
        assert!(allows("request.auth.uid == resource.data.owner"));
        assert!(allows("request.auth.token.admin == true"));
        assert!(!allows("request.auth.uid == 'bob'"));
        assert!(allows(
            "resource.data.count > 2 && resource.data.count <= 3.0"
        ));
        assert!(allows(
            "'a' in resource.data.tags && 'owner' in resource.data"
        ));
        assert!(allows(
            "resource.data.count is int && resource.data.count is number"
        ));
        assert!(allows(
            "resource.data.tags.hasAll(['a']) && resource.data.keys().size() == 3"
        ));
        assert!(allows("resource.data.get('missing', 7) == 7"));
        assert!(allows(
            "1 == 1.0 && !(1 == '1') && 7 / 2 == 3 && 7 % 2 == 1"
        ));
    }

    #[test]
    fn a_missing_field_is_an_error_and_errors_deny() {
        assert!(matches!(
            run("resource.data.nope == 1"),
            Err(Failure::Error(message)) if message.contains("no field `nope`")
        ));
        assert!(matches!(run("null.x"), Err(Failure::Error(_))));
        // An error is never `true`, even negated.
        assert!(!allows("!(resource.data.nope == 1)"));
    }

    #[test]
    fn and_or_forgive_an_error_only_when_the_other_side_decides() {
        assert!(allows("resource.data.nope || true"));
        assert!(allows("true || resource.data.nope"));
        assert!(matches!(
            run("resource.data.nope && false"),
            Ok(Value::Bool(false))
        ));
        assert!(run("resource.data.nope || false").is_err());
        assert!(run("resource.data.nope && true").is_err());
        assert!(run("1 || false").is_err(), "non-bools are errors");
    }

    #[test]
    fn declared_functions_bind_parameters_lets_and_wildcards() {
        let functions = [
            function("signedIn", &[], "return request.auth != null;"),
            function(
                "isOwner",
                &["uid"],
                "let me = request.auth.uid; return signedIn() && me == uid && uid == userId;",
            ),
        ];
        assert!(matches!(
            run_with("isOwner('alice')", &functions, &NoDocuments),
            Ok(Value::Bool(true))
        ));
        assert!(matches!(
            run_with("isOwner()", &functions, &NoDocuments),
            Err(Failure::Error(message)) if message.contains("takes 1 argument")
        ));
    }

    #[test]
    fn a_service_level_function_does_not_see_wildcards() {
        let service = [function("owner", &[], "return userId;")];
        let globals = globals();
        let bindings = BTreeMap::from([("userId".to_string(), Value::String("alice".into()))]);
        let in_scope: Vec<&Function> = service.iter().collect();
        let scope = Scope {
            globals: &globals,
            bindings: &bindings,
            functions: &in_scope,
            service_functions: &service,
            database: "(default)",
            documents: &NoDocuments,
        };
        let result = evaluate(&expr::parse("owner() == 'alice'").unwrap(), &scope);
        assert!(matches!(result, Err(Failure::Error(message)) if message.contains("not defined")));
    }

    #[test]
    fn recursion_stops_at_the_call_depth_limit() {
        let functions = [function("loop", &[], "return loop();")];
        assert!(matches!(
            run_with("loop()", &functions, &NoDocuments),
            Err(Failure::Error(message)) if message.contains("nest more than")
        ));
    }

    #[test]
    fn get_and_exists_ask_for_a_document_they_have_not_seen() {
        assert_eq!(
            run("exists(/databases/$(database)/documents/admins/$(request.auth.uid))").unwrap_err(),
            Failure::Need(
                ["databases", "(default)", "documents", "admins", "alice"]
                    .map(String::from)
                    .to_vec()
            )
        );
        assert!(matches!(
            run_with(
                "get(/databases/$(database)/documents/users/alice).data.role == 'admin' \
                 && !exists(/databases/$(database)/documents/users/bob)",
                &[],
                &OneDocument
            ),
            Ok(Value::Bool(true))
        ));
    }

    #[test]
    fn a_pending_lookup_is_not_forgiven_by_or() {
        assert!(matches!(
            run("exists(/databases/(default)/documents/a/b) || true"),
            Err(Failure::Need(_))
        ));
    }

    #[test]
    fn get_reads_only_documents_of_this_database() {
        for source in [
            "exists(/databases/other/documents/a/b)",
            "exists(/databases/(default)/documents/a)",
            "exists(/elsewhere/a/b)",
            "get('a/b')",
        ] {
            assert!(matches!(run(source), Err(Failure::Error(_))), "{source}");
        }
        assert!(matches!(
            run("exists(/databases/$(database)/documents/a/$('b/c'))"),
            Err(Failure::Error(message)) if message.contains("not one path segment")
        ));
    }

    #[test]
    fn arithmetic_overflow_and_division_by_zero_are_errors() {
        for source in [
            "9223372036854775807 + 1 > 0",
            "-9223372036854775808 - 1 > 0",
            "1 / 0 == 0",
            "1 % 0 == 0",
            "-9223372036854775808 / -1 > 0",
        ] {
            assert!(matches!(run(source), Err(Failure::Error(_))), "{source}");
        }
    }

    #[test]
    fn deferred_features_are_errors_rather_than_guesses() {
        for source in [
            "resource.data.diff(resource.data).affectedKeys().size() == 0",
            "'abc'.matches('a.*')",
            "getAfter(/databases/(default)/documents/a/b) == null",
            "math.abs(-1) == 1",
        ] {
            assert!(matches!(run(source), Err(Failure::Error(_))), "{source}");
        }
    }

    #[test]
    fn int_and_float_equality_is_exact() {
        assert!(allows("9007199254740992 == 9007199254740992.0"));
        assert!(!allows("9007199254740993 == 9007199254740992.0"));
    }
}
