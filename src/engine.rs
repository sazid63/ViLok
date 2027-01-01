mod big_decimal;
mod dictionary;
mod library;
mod library_csv;
#[cfg(feature = "candidate-graph-library")]
mod library_graph;
#[cfg(feature = "candidate-integer-helpers")]
mod library_integer;
mod library_json;
#[cfg(feature = "candidate-markup-data")]
mod library_markup;
mod library_math;
mod library_matrix;
#[cfg(feature = "candidate-numerical-helpers")]
mod library_numerics;
#[cfg(feature = "candidate-pattern-matching")]
mod library_pattern;
mod library_stats;
mod library_text;
mod library_text_extra;
mod library_units;
#[cfg(feature = "candidate-uri-utils")]
mod library_uri;
mod modules;
mod nested;
mod parser;
mod queue;
mod set;
/// Proposal-only scoped references and read-only rename plans over checked source.
pub mod symbols;
mod table;
mod tuple;
use crate::big_decimal_prototype::{BigDecimal, Limits as BigLimits};
use big_decimal::{EvalBudget, big_fault};
mod fixed;
mod statistics;
use fixed::{Fixed, FixedKind, FixedPosition};
pub use modules::{MODULES_ARE_OPT_IN, Module, ModuleProject, check_module_names};

use crate::budget::{self, AnswerError, AnswerReader, Budgets, LimitedWriter};
use crate::decimal::{Decimal, DecimalError};
use crate::list::{ElementKind, IterationError, List, ListElement, ListLimits, RunBudget};
use crate::record::{FieldSpec, Record, RecordLimits, RecordRunBudget, RecordSchema, RecordValue};

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Number,
    BigDecimal,
    Quantity,
    Text,
    Boolean,
    List(ElementKind),
    Fixed(FixedKind),
    Nested(nested::Shape),
    Queue(queue::Shape),
    Dictionary(ElementKind),
    Table,
    Tuple(tuple::Shape),
    Set(ElementKind),
    Record,
}

fn kind_name_for_inspection(kind: Kind) -> &'static str {
    match kind {
        Kind::Number => "number",
        Kind::BigDecimal => "big decimal",
        Kind::Quantity => "quantity",
        Kind::Text => "text",
        Kind::Boolean => "boolean",
        Kind::List(ElementKind::Text) => "list of text",
        Kind::List(ElementKind::Number | ElementKind::Decimal) => "list of numbers",
        Kind::List(ElementKind::Boolean) => "list of booleans",
        Kind::Fixed(kind) => kind.description(),
        Kind::Nested(_) => "nested collection",
        Kind::Queue(shape) => shape.description(),
        Kind::Dictionary(_) => "dictionary",
        Kind::Table => "table",
        Kind::Tuple(_) => "tuple",
        Kind::Set(_) => "set",
        Kind::Record => "record",
    }
}

#[derive(Clone, Debug)]
enum Value {
    Number(Decimal),
    BigDecimal(Rc<BigDecimal>),
    Quantity(Rc<library_units::QuantityValue>),
    Text(Rc<str>),
    Boolean(bool),
    List(Rc<RefCell<List<ListElement>>>),
    Record(Rc<RefCell<Record>>),
    Fixed(Rc<RefCell<Fixed>>),
    Nested(Rc<nested::Nested>),
    Queue(Rc<RefCell<queue::Queue>>),
    Dictionary(Rc<RefCell<dictionary::Dictionary>>),
    Table(Rc<RefCell<table::Table>>),
    Tuple(Rc<tuple::Tuple>),
    Set(Rc<RefCell<set::OrderedSet>>),
}

impl Value {
    fn kind(&self) -> Kind {
        match self {
            Self::Number(_) => Kind::Number,
            Self::BigDecimal(_) => Kind::BigDecimal,
            Self::Quantity(_) => Kind::Quantity,
            Self::Text(_) => Kind::Text,
            Self::Boolean(_) => Kind::Boolean,
            Self::List(list) => Kind::List(
                list.borrow()
                    .kind()
                    .expect("language lists retain their type when empty"),
            ),
            Self::Fixed(v) => Kind::Fixed(v.borrow().kind),
            Self::Nested(v) => Kind::Nested(v.shape),
            Self::Queue(v) => Kind::Queue(v.borrow().shape),
            Self::Dictionary(v) => Kind::Dictionary(v.borrow().kind),
            Self::Table(_) => Kind::Table,
            Self::Tuple(v) => Kind::Tuple(v.shape),
            Self::Set(v) => Kind::Set(v.borrow().kind),
            Self::Record(_) => Kind::Record,
        }
    }

    fn as_text(&self, limit: usize, budget: &EvalBudget) -> Result<String, String> {
        match self {
            Self::Text(text) => Ok(text.to_string()),
            Self::Number(number) => Ok(number.to_string()),
            Self::BigDecimal(number) if number.rendered_bytes() <= limit => {
                budget
                    .spend(Some(number.rendered_bytes()))
                    .map_err(|fault| fault.why)?;
                Ok(number.to_string())
            }
            Self::BigDecimal(_) => {
                Err("The big decimal text exceeds the host's value size limit.".into())
            }
            Self::Quantity(value) => value
                .display(limit, &budget.lists)
                .map_err(|fault| fault.why),
            Self::Boolean(value) => Ok(if *value { "yes" } else { "no" }.to_string()),
            Self::List(list) => list
                .borrow()
                .display_within(limit)
                .map_err(|error| error.to_string()),
            Self::Nested(_) => Err("Read a scalar leaf from the nested collection.".into()),
            Self::Table(_) => {
                Err("Read a table cell or row count before using a table as a value.".into())
            }
            Self::Tuple(value) => value
                .display(limit, &budget.lists)
                .map_err(|fault| fault.why),
            Self::Set(_) => Err("Show a set directly or read its size.".into()),
            Self::Dictionary(_) => {
                Err("Read a key or a list of keys before using a dictionary as a value.".into())
            }
            Self::Queue(_) => Err("Dequeue a scalar before using a queue as a value.".into()),
            Self::Fixed(_) => Err("Select an array item or a matrix cell to show.".into()),
            Self::Record(record) => record
                .borrow()
                .display_within(limit)
                .map_err(|error| error.to_string()),
        }
    }
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Number(left), Self::Number(right)) => left == right,
            (Self::BigDecimal(left), Self::BigDecimal(right)) => left == right,
            (Self::Text(left), Self::Text(right)) => left == right,
            (Self::Boolean(left), Self::Boolean(right)) => left == right,
            (Self::Tuple(a), Self::Tuple(b)) => a.fields == b.fields,
            (Self::Record(left), Self::Record(right)) => {
                let left = left.borrow();
                let right = right.borrow();
                if left.len() != right.len() {
                    return false;
                }
                left.iter().zip(right.iter()).all(|(left, right)| {
                    left.name() == right.name() && left.value() == right.value()
                })
            }
            _ => false,
        }
    }
}

enum Term<'a> {
    Literal(Value),
    Name(&'a str),
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Sign {
    Add,
    Sub,
    Mul,
    Div,
    With,
}

enum Expression<'a> {
    Single(Term<'a>),
    LibraryCall(&'a str, Vec<Term<'a>>),
    TypeOf(Kind, Option<&'a str>),
    Chain(Sign, Vec<Expression<'a>>),
    BigFromText(Box<Expression<'a>>),
    BigChain(Sign, Vec<Expression<'a>>),
    BigDivide(Box<Expression<'a>>, Box<Expression<'a>>, usize),
    Round(Box<Expression<'a>>, u32),
    Boolean(Box<Condition<'a>>),
    List(Vec<Term<'a>>, ElementKind),
    ListEmpty(ElementKind),
    TupleMake(Vec<Term<'a>>, tuple::Shape),
    TupleGet(&'a str, usize),
    FixedFill(Box<fixed::Fill<'a>>),
    MatrixOperation(Box<fixed::MatrixOperation<'a>>),
    NestedMake(Box<nested::Spec<'a>>),
    NestedLength(&'a str),
    NestedLeaf(&'a str, Vec<Term<'a>>),
    FixedGet(&'a str, Box<FixedPosition<'a>>),
    FixedExtent(&'a str, bool),
    TableCell(&'a str, &'a str, Box<Term<'a>>),
    TableRows(&'a str),
    SetSize(&'a str),
    SetDisplay(&'a str),
    ListLength(&'a str),
    ListItem(&'a str, Term<'a>),
    ListEnd(&'a str, bool),
    ListCopy(&'a str),
    ListReverse(&'a str),
    ListCombine(&'a str, &'a str),
    ListSort(&'a str),
    ListUnique(&'a str),
    ListRange(&'a str, Term<'a>, Term<'a>),
    ListPosition(Box<Expression<'a>>, &'a str),
    ListCount(Box<Expression<'a>>, &'a str),
    TextPosition(Box<Expression<'a>>, &'a str),
    TextCount(Box<Expression<'a>>, &'a str),
    ListSum(&'a str),
    ListMinimum(&'a str),
    ListMaximum(&'a str),
    ListAverage(&'a str),
    ListModes(&'a str),
    ListStatistic(&'a str, statistics::Statistic<'a>),
    RecordField(&'a str, &'a str),
    RecordFields(&'a str),
    Absolute(Box<Expression<'a>>),
    Remainder(Box<Expression<'a>>, Box<Expression<'a>>),
    Power(Box<Expression<'a>>, Box<Expression<'a>>),
    SquareRoot(Box<Expression<'a>>),
    Percent(Box<Expression<'a>>, Box<Expression<'a>>),
    RoundUp(Box<Expression<'a>>),
    RoundDown(Box<Expression<'a>>),
    Smaller(Box<Expression<'a>>, Box<Expression<'a>>),
    Larger(Box<Expression<'a>>, Box<Expression<'a>>),
    NumberFromText(Box<Expression<'a>>),
    TextFromNumber(Box<Expression<'a>>),
    TextFromBoolean(Box<Expression<'a>>),
    BooleanFromText(Box<Expression<'a>>),
    TextPad(Box<Expression<'a>>, Box<Expression<'a>>, bool),
    ErrorMessage,
    TextLength(Box<Expression<'a>>),
    Uppercase(Box<Expression<'a>>),
    Lowercase(Box<Expression<'a>>),
    Trimmed(Box<Expression<'a>>),
    TextRepeat(Box<Expression<'a>>, Box<Expression<'a>>),
    TextRemove(Box<Expression<'a>>, Box<Expression<'a>>),
    TextBefore(Box<Expression<'a>>, Box<Expression<'a>>),
    TextAfter(Box<Expression<'a>>, Box<Expression<'a>>),
    /// Text, then the separator, or `None` to split at runs of white space.
    Split(Box<Expression<'a>>, Option<Box<Expression<'a>>>),
    Joined(&'a str, Box<Expression<'a>>),
    /// Position, then the text.
    Letter(Box<Expression<'a>>, Box<Expression<'a>>),
    FirstLetter(Box<Expression<'a>>),
    LastLetter(Box<Expression<'a>>),
    /// First position, last position, then the text.
    Letters(
        Box<Expression<'a>>,
        Box<Expression<'a>>,
        Box<Expression<'a>>,
    ),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RangeDirection {
    Ascending,
    Descending,
}

#[derive(Clone, Debug, PartialEq)]
enum BlockFlow {
    Normal,
    Break,
    Continue,
    Return(Value),
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum ComparisonOp {
    Is,
    IsNot,
    MoreThan,
    LessThan,
    AtLeast,
    AtMost,
    Contains,
    StartsWith,
    EndsWith,
}

struct Comparison<'a> {
    left: Box<Expression<'a>>,
    op: ComparisonOp,
    right: Box<Expression<'a>>,
}

enum Condition<'a> {
    Static(bool, Option<&'a str>),
    Check(Comparison<'a>),
    Value(Term<'a>),
    In(Box<Expression<'a>>, &'a str),
    Between(
        Box<Expression<'a>>,
        Box<Expression<'a>>,
        Box<Expression<'a>>,
        bool,
    ),
    Empty(Box<Expression<'a>>, bool),
    Not(Box<Condition<'a>>),
    All(Vec<Condition<'a>>),
    Any(Vec<Condition<'a>>),
}

enum Action<'a> {
    Set(&'a str, Expression<'a>),
    QueueCreate(&'a str, queue::Shape),
    QueueEnqueue(&'a str, Term<'a>, Option<Term<'a>>),
    QueueDequeue(&'a str, &'a str),
    DictionaryCreate(&'a str, ElementKind),
    DictionarySet(&'a str, Term<'a>, Box<Expression<'a>>),
    DictionaryGet(&'a str, &'a str, Term<'a>),
    DictionaryRemove(&'a str, Term<'a>),
    DictionaryKeys(&'a str, &'a str),
    DictionaryCount(&'a str, &'a str),
    TableCreate(&'a str, Vec<(&'a str, Kind)>),
    TableAdd(&'a str, Vec<Expression<'a>>),
    TableUpdate(&'a str, &'a str, Box<(Term<'a>, Expression<'a>)>),
    TableRemove(&'a str, Term<'a>),
    TupleUnpack(&'a str, Vec<&'a str>),
    SetCreate(&'a str, ElementKind),
    SetAdd(&'a str, Box<Expression<'a>>),
    SetRemove(&'a str, Box<Expression<'a>>),
    Keep(&'a str, Expression<'a>),
    RecordCreate(&'a str, Vec<RecordEntry<'a>>),
    RecordSet(&'a str, &'a str, Expression<'a>),
    RecordClear(&'a str),
    RecordCopy(&'a str, &'a str),
    Show(Expression<'a>),
    Fail(Expression<'a>),
    Ask(&'a str, Kind),
    ListAdd(&'a str, Expression<'a>),
    ListInsert(&'a str, Term<'a>, Expression<'a>),
    FixedReplace(&'a str, FixedPosition<'a>, Expression<'a>),
    ListClear(&'a str),
    ListRemove(&'a str, Term<'a>),
    ListReplace(&'a str, Term<'a>, Expression<'a>),
    /// `replace every old with new in name` on a text name.
    TextReplace(&'a str, Expression<'a>, Expression<'a>),
    TaskAssign(&'a str, &'a str, Vec<Expression<'a>>),
    ListMap(&'a str, &'a str, &'a str),
    ListFilter(&'a str, &'a str, &'a str),
    ProcedureCall(&'a str, Vec<Expression<'a>>),
    If(Condition<'a>, Program<'a>, Program<'a>, Vec<&'a str>),
    Repeat(Expression<'a>, Program<'a>),
    RepeatWhile(Condition<'a>, Program<'a>),
    RepeatUntil(Condition<'a>, Program<'a>),
    ForEach(&'a str, &'a str, Program<'a>),
    Range(
        &'a str,
        Expression<'a>,
        Expression<'a>,
        Expression<'a>,
        RangeDirection,
        Program<'a>,
    ),
    Break,
    Continue,
    GiveBack(Expression<'a>),
    /// `try` ... `otherwise` ... `end try`: skip a failed step and run the other block.
    Try(Program<'a>, Program<'a>, Vec<&'a str>),
}

struct RecordEntry<'a> {
    name: &'a str,
    expression: Expression<'a>,
    kind: Kind,
}

struct Step<'a> {
    line: usize,
    action: Action<'a>,
}

#[derive(Clone)]
struct TaskParameter<'a> {
    name: &'a str,
    kind: Kind,
}

struct TaskDefinition<'a> {
    name: &'a str,
    parameters: Vec<TaskParameter<'a>>,
    return_kind: Kind,
    body: Program<'a>,
}

struct ProcedureDefinition<'a> {
    name: &'a str,
    parameters: Vec<TaskParameter<'a>>,
    body: Program<'a>,
}

pub struct Program<'a> {
    steps: Vec<Step<'a>>,
    tasks: Vec<TaskDefinition<'a>>,
    procedures: Vec<ProcedureDefinition<'a>>,
}

type Values<'a> = HashMap<&'a str, Value>;

/// Why a step stopped while the program ran.
///
/// `skippable` marks an ordinary failure caused by the program's own data,
/// such as dividing by zero or asking for an item a list does not have. Only
/// those can be skipped by a `try` block. Everything else, such as
/// the step limit, output or answer budgets, memory, a closed answer box or a
/// failed write, stops the run. The safe default is "stops the run": a plain
/// `String` error becomes a stop through `From<String>`, so a new error that
/// nobody classified can never be skipped by accident.
#[derive(Debug)]
struct Fault {
    why: String,
    skippable: bool,
}

impl Fault {
    fn skippable(why: impl Into<String>) -> Self {
        Self {
            why: why.into(),
            skippable: true,
        }
    }

    fn in_call(self, kind: &str, name: &str) -> Self {
        Self {
            why: format!("{kind} '{name}': {}", self.why),
            skippable: self.skippable,
        }
    }
}

impl From<String> for Fault {
    fn from(why: String) -> Self {
        Self {
            why,
            skippable: false,
        }
    }
}

impl From<&str> for Fault {
    fn from(why: &str) -> Self {
        why.to_string().into()
    }
}

impl Term<'_> {
    fn get(&self, values: &Values) -> Value {
        match self {
            Self::Literal(value) => value.clone(),
            Self::Name(name) => values[name].clone(),
        }
    }

    fn number(&self, values: &Values) -> Decimal {
        let Value::Number(n) = self.get(values) else {
            unreachable!("check requires a number here")
        };
        n
    }
}

fn decimal_error(error: DecimalError) -> &'static str {
    match error {
        DecimalError::DivisionByZero => "You cannot divide by zero.",
        DecimalError::RemainderByZero => "You cannot find a remainder after dividing by zero.",
        DecimalError::ResultTooLarge | DecimalError::LiteralTooLarge => "The result is too large.",
        DecimalError::ResultTooSmall | DecimalError::LiteralTooSmall => "The result is too small.",
        _ => "The number is not in the supported range.",
    }
}

fn number_from_text_error(error: DecimalError) -> String {
    match error {
        DecimalError::Empty | DecimalError::InvalidFormat => {
            "This text is not a supported number. Write it like \"12\" or \"2.50\".".into()
        }
        DecimalError::ExponentNotSupported => {
            "Write the full number instead of exponent notation, like 2500.".into()
        }
        DecimalError::TooManyFractionDigits => {
            "This number has more than 18 decimal places.".into()
        }
        DecimalError::LiteralTooLarge => {
            "This number is too large. Numbers stay below 9223372036854775808.".into()
        }
        DecimalError::LiteralTooSmall => {
            "This number is too small. The smallest number is -9223372036854775808.".into()
        }
        _ => decimal_error(error).to_string(),
    }
}

fn snapshot_list(values: &Values, name: &str) -> Result<Vec<ListElement>, Fault> {
    let Some(Value::List(list)) = values.get(name) else {
        unreachable!("check requires a list here");
    };
    list.borrow()
        .snapshot()
        .map_err(|error| Fault::from(error.to_string()))
}

fn private_value(value: &Value, list_budget: &EvalBudget) -> Result<Value, Fault> {
    match value {
        Value::List(list) => {
            let list = list.borrow();
            let kind = list
                .kind()
                .expect("language lists retain their type when empty");
            let elements = list
                .snapshot()
                .map_err(|error| Fault::from(error.to_string()))?;
            derived_list(elements, kind, list_budget)
        }
        _ => Ok(value.clone()),
    }
}

fn list_element_kind(values: &Values<'_>, name: &str) -> ElementKind {
    let Some(Value::List(list)) = values.get(name) else {
        unreachable!("checked list expressions use a list here")
    };
    list.borrow()
        .kind()
        .expect("language lists retain their type when empty")
}

fn derived_list(
    elements: Vec<ListElement>,
    kind: ElementKind,
    list_budget: &EvalBudget,
) -> Result<Value, Fault> {
    let mut list = List::new_typed(kind, ListLimits::default(), &list_budget.lists);
    for element in elements {
        list.add(element)
            .map_err(|error| Fault::from(error.to_string()))?;
    }
    Ok(Value::List(Rc::new(RefCell::new(list))))
}

fn numeric_element(element: &ListElement) -> Option<Decimal> {
    element
        .as_decimal()
        .or_else(|| element.as_number().map(Decimal::from))
}

fn checked_math(sign: Sign, left: Decimal, right: Decimal) -> Result<Decimal, &'static str> {
    match sign {
        Sign::Add => left.checked_add(right).map_err(decimal_error),
        Sign::Sub => left.checked_sub(right).map_err(decimal_error),
        Sign::Mul => left.checked_mul(right).map_err(decimal_error),
        Sign::Div => left.checked_div(right).map_err(decimal_error),
        Sign::With => unreachable!("with is handled as text"),
    }
}

impl Expression<'_> {
    fn evaluate(
        &self,
        values: &Values,
        value_limit: usize,
        list_budget: &EvalBudget,
    ) -> Result<Value, Fault> {
        match self {
            Self::BigChain(sign, parts) => {
                let Value::BigDecimal(mut total) =
                    parts[0].evaluate(values, value_limit, list_budget)?
                else {
                    unreachable!("checked big decimal")
                };
                for part in &parts[1..] {
                    let Value::BigDecimal(next) =
                        part.evaluate(values, value_limit, list_budget)?
                    else {
                        unreachable!("checked big decimal")
                    };
                    let limits = BigLimits::default();
                    let result = match sign {
                        Sign::Add | Sign::Sub => {
                            list_budget.spend(total.aligned_work(&next))?;
                            if *sign == Sign::Add {
                                total.checked_add(&next, limits)
                            } else {
                                total.checked_sub(&next, limits)
                            }
                        }
                        Sign::Mul => {
                            list_budget.spend(total.multiplication_work(&next))?;
                            total.checked_mul(&next, limits)
                        }
                        _ => unreachable!("checked explicit precision"),
                    }
                    .map_err(big_fault)?;
                    total = Rc::new(result);
                }
                Ok(Value::BigDecimal(total))
            }
            Self::Chain(Sign::With, parts) => {
                let mut joined = String::new();
                for (index, part) in parts.iter().enumerate() {
                    if index > 0 {
                        joined.push(' ');
                    }
                    let text = part
                        .evaluate(values, value_limit, list_budget)?
                        .as_text(value_limit, list_budget)?;
                    if joined.len().saturating_add(text.len()) > value_limit {
                        return Err("The joined text is too large. Use shorter text.".into());
                    }
                    joined.push_str(&text);
                }
                Ok(Value::Text(joined.into()))
            }
            Self::Chain(sign, parts) => {
                let Value::Number(mut total) =
                    parts[0].evaluate(values, value_limit, list_budget)?
                else {
                    unreachable!("check requires a number here")
                };
                for part in &parts[1..] {
                    let Value::Number(right) = part.evaluate(values, value_limit, list_budget)?
                    else {
                        unreachable!("check requires a number here")
                    };
                    total = checked_math(*sign, total, right).map_err(Fault::skippable)?;
                }
                Ok(Value::Number(total))
            }
            _ => self.evaluate_non_chain(values, value_limit, list_budget),
        }
    }

    // Arithmetic grouping can nest to the documented depth. Keep the larger
    // non-chain evaluator's frame off the stack for recursively evaluated chains.
    #[inline(never)]
    fn evaluate_non_chain(
        &self,
        values: &Values,
        value_limit: usize,
        list_budget: &EvalBudget,
    ) -> Result<Value, Fault> {
        match self {
            Self::Chain(_, _) | Self::BigChain(_, _) => unreachable!("chain dispatch"),
            Self::Single(term) => Ok(term.get(values)),
            Self::LibraryCall(name, terms) => {
                library::call(name, terms, values, value_limit, list_budget)
            }
            Self::TupleMake(terms, shape) => {
                let mut fields = Vec::new();
                fields
                    .try_reserve_exact(terms.len())
                    .map_err(|_| Fault::from("Could not reserve tuple fields."))?;
                for term in terms {
                    fields.push(term.get(values));
                }
                Ok(Value::Tuple(Rc::new(tuple::Tuple::new(
                    fields,
                    *shape,
                    &list_budget.lists,
                )?)))
            }
            Self::TupleGet(name, position) => {
                tuple::lookup(values, name)?.get(*position, &list_budget.lists)
            }
            Self::Boolean(condition) => Ok(Value::Boolean(condition.evaluate(
                values,
                value_limit,
                list_budget,
            )?)),
            Self::TypeOf(kind, _) => Ok(Value::Text(Rc::from(kind_name_for_inspection(*kind)))),
            Self::BigFromText(source) => {
                let Value::Text(raw) = source.evaluate(values, value_limit, list_budget)? else {
                    unreachable!("checked text")
                };
                list_budget.spend(Some(raw.len()))?;
                BigDecimal::parse(&raw, BigLimits::default())
                    .map(|v| Value::BigDecimal(Rc::new(v)))
                    .map_err(big_fault)
            }
            Self::BigDivide(a, b, places) => {
                let Value::BigDecimal(a) = a.evaluate(values, value_limit, list_budget)? else {
                    unreachable!("checked big decimal")
                };
                let Value::BigDecimal(b) = b.evaluate(values, value_limit, list_budget)? else {
                    unreachable!("checked big decimal")
                };
                list_budget.spend(a.division_work(&b, *places))?;
                a.checked_div(&b, *places, BigLimits::default())
                    .map(|v| Value::BigDecimal(Rc::new(v)))
                    .map_err(big_fault)
            }
            Self::Round(expression, places) => {
                let Value::Number(number) =
                    expression.evaluate(values, value_limit, list_budget)?
                else {
                    unreachable!("check requires a number here")
                };
                number
                    .round_to(*places)
                    .map(Value::Number)
                    .map_err(|error| Fault::skippable(decimal_error(error)))
            }
            Self::NestedMake(spec) => Ok(Value::Nested(Rc::new(nested::Nested::create(
                spec,
                values,
                &list_budget.lists,
            )?))),
            Self::NestedLength(name) => {
                let Some(Value::Nested(v)) = values.get(name) else {
                    return Err("Expected a nested collection.".to_owned().into());
                };
                let n = i64::try_from(v.len())
                    .map_err(|_| "Collection is too large to count.".to_owned())?;
                Ok(Value::Number(Decimal::from(n)))
            }
            Self::NestedLeaf(name, path) => {
                let Some(Value::Nested(v)) = values.get(name) else {
                    return Err("Expected a nested collection.".to_owned().into());
                };
                v.leaf(path, values, &list_budget.lists)
            }
            Self::FixedFill(spec) => {
                let fixed::Fill {
                    kind,
                    first,
                    second,
                    fill,
                } = spec.as_ref();
                let fixed = Fixed::filled(
                    *kind,
                    first.number(values),
                    second.as_ref().map(|v| v.number(values)),
                    fill.get(values),
                    &list_budget.lists,
                )?;
                Ok(Value::Fixed(Rc::new(RefCell::new(fixed))))
            }
            Self::TableCell(name, column, row) => table::lookup(values, name)?.borrow().get(
                row.number(values),
                column,
                &list_budget.lists,
            ),
            Self::TableRows(name) => {
                let count = table::lookup(values, name)?.borrow().row_count();
                Ok(Value::Number(Decimal::from(count as i64)))
            }
            Self::MatrixOperation(operation) => Ok(Value::Fixed(Rc::new(RefCell::new(
                operation.evaluate(values, &list_budget.lists)?,
            )))),
            Self::FixedGet(name, position) => {
                let fixed = fixed::lookup(values, name)?.borrow();
                let offset = fixed.offset(position, values)?;
                fixed.read(offset, &list_budget.lists)
            }
            Self::SetSize(name) => Ok(Value::Number(Decimal::from(
                set::lookup(values, name)?.borrow().len() as i64,
            ))),
            Self::SetDisplay(name) => Ok(Value::Text(Rc::from(
                set::lookup(values, name)?
                    .borrow()
                    .display(value_limit, &list_budget.lists)?,
            ))),
            Self::FixedExtent(name, columns) => {
                let fixed = fixed::lookup(values, name)?.borrow();
                let n = if *columns { fixed.columns } else { fixed.first };
                let n = i64::try_from(n)
                    .map_err(|_| "This dimension is too large to count.".to_owned())?;
                Ok(Value::Number(Decimal::from(n)))
            }
            Self::List(items, kind) => {
                let mut list = List::new_typed(*kind, ListLimits::default(), &list_budget.lists);
                for item in items {
                    let element = list_element(item.get(values))?;
                    list.add(element).map_err(|error| error.to_string())?;
                }
                Ok(Value::List(Rc::new(RefCell::new(list))))
            }
            Self::ListEmpty(kind) => {
                let list = List::new_typed(*kind, ListLimits::default(), &list_budget.lists);
                Ok(Value::List(Rc::new(RefCell::new(list))))
            }
            Self::ListLength(name) => {
                let Some(Value::List(list)) = values.get(name) else {
                    unreachable!("check requires a list here")
                };
                let length = i64::try_from(list.borrow().len())
                    .map_err(|_| "This list is too long to count.".to_string())?;
                Ok(Value::Number(Decimal::from(length)))
            }
            Self::ListItem(name, index) => {
                let Some(Value::List(list)) = values.get(name) else {
                    unreachable!("check requires a list here")
                };
                let list = list.borrow();
                let index = list_index(index.number(values)).map_err(Fault::skippable)?;
                let index = checked_list_index(index, list.len()).map_err(Fault::skippable)?;
                let item = list.get(index).map_err(|error| error.to_string())?.clone();
                Ok(value_from_list_element(item))
            }
            Self::ListEnd(name, first) => {
                let Some(Value::List(list)) = values.get(name) else {
                    unreachable!("check requires a list here")
                };
                let list = list.borrow();
                if list.is_empty() {
                    return Err(Fault::skippable(if *first {
                        "This list is empty, so it has no first item."
                    } else {
                        "This list is empty, so it has no last item."
                    }));
                }
                let index = if *first { 0 } else { list.len() - 1 };
                let item = list.get(index).map_err(|error| error.to_string())?.clone();
                Ok(value_from_list_element(item))
            }
            Self::ListCopy(name) => {
                let elements = snapshot_list(values, name)?;
                derived_list(elements, list_element_kind(values, name), list_budget)
            }
            Self::ListReverse(name) => {
                let mut elements = snapshot_list(values, name)?;
                elements.reverse();
                derived_list(elements, list_element_kind(values, name), list_budget)
            }
            Self::ListCombine(left, right) => {
                let mut elements = snapshot_list(values, left)?;
                elements.extend(snapshot_list(values, right)?);
                derived_list(elements, list_element_kind(values, left), list_budget)
            }
            Self::ListSort(name) => {
                let mut elements = snapshot_list(values, name)?;
                let kind = list_element_kind(values, name);
                match kind {
                    ElementKind::Text => {
                        elements.sort_by(|left, right| left.as_text().cmp(&right.as_text()))
                    }
                    ElementKind::Number | ElementKind::Decimal => {
                        elements.sort_by_key(numeric_element)
                    }
                    ElementKind::Boolean => {
                        return Err(Fault::skippable(
                            "Only text or numeric lists can be sorted.",
                        ));
                    }
                }
                derived_list(elements, kind, list_budget)
            }
            Self::ListUnique(name) => {
                let elements = snapshot_list(values, name)?;
                let kind = list_element_kind(values, name);
                let mut unique = Vec::new();
                unique
                    .try_reserve_exact(elements.len())
                    .map_err(|_| Fault::from("Not enough memory to copy this list."))?;
                for element in elements {
                    if !unique.contains(&element) {
                        unique.push(element);
                    }
                }
                derived_list(unique, kind, list_budget)
            }
            Self::ListRange(name, start, end) => {
                let elements = snapshot_list(values, name)?;
                let start = list_index(start.number(values)).map_err(Fault::skippable)?;
                let end = list_index(end.number(values)).map_err(Fault::skippable)?;
                if start > end {
                    return Err(Fault::skippable(
                        "The first item position is after the last item position.",
                    ));
                }
                let len = elements.len();
                let start = checked_list_index(start, len).map_err(Fault::skippable)?;
                let end = checked_list_index(end, len).map_err(Fault::skippable)?;
                derived_list(
                    elements[start..=end].to_vec(),
                    list_element_kind(values, name),
                    list_budget,
                )
            }
            Self::ListPosition(value, name) => {
                let wanted = value.evaluate(values, value_limit, list_budget)?;
                let wanted = list_element(wanted).map_err(Fault::from)?;
                let elements = snapshot_list(values, name)?;
                let position = elements
                    .iter()
                    .position(|element| element == &wanted)
                    .map_or(0, |index| index + 1);
                Ok(Value::Number(Decimal::from(position as i64)))
            }
            Self::ListCount(value, name) => {
                let wanted = value.evaluate(values, value_limit, list_budget)?;
                let wanted = list_element(wanted).map_err(Fault::from)?;
                let elements = snapshot_list(values, name)?;
                let count = elements
                    .iter()
                    .filter(|element| *element == &wanted)
                    .count();
                Ok(Value::Number(Decimal::from(count as i64)))
            }
            Self::TextPosition(needle, name) => {
                let Value::Text(needle) = needle.evaluate(values, value_limit, list_budget)? else {
                    unreachable!("check requires text here")
                };
                let Some(Value::Text(text)) = values.get(name) else {
                    unreachable!("check requires text here")
                };
                if needle.is_empty() {
                    return Err(Fault::skippable("Search text must not be empty."));
                }
                let position = text
                    .find(&*needle)
                    .map_or(0, |byte| text[..byte].chars().count() + 1);
                let position = i64::try_from(position)
                    .map_err(|_| Fault::from("This text is too long to search."))?;
                Ok(Value::Number(Decimal::from(position)))
            }
            Self::TextCount(needle, name) => {
                let Value::Text(needle) = needle.evaluate(values, value_limit, list_budget)? else {
                    unreachable!("check requires text here")
                };
                let Some(Value::Text(text)) = values.get(name) else {
                    unreachable!("check requires text here")
                };
                if needle.is_empty() {
                    return Err(Fault::skippable("Search text must not be empty."));
                }
                let count = i64::try_from(text.match_indices(&*needle).count())
                    .map_err(|_| Fault::from("This text has too many matches to count."))?;
                Ok(Value::Number(Decimal::from(count)))
            }
            Self::ListSum(name) => {
                let elements = snapshot_list(values, name)?;
                let mut total = Decimal::ZERO;
                for element in &elements {
                    let number = numeric_element(element)
                        .ok_or_else(|| Fault::skippable("Only numeric lists can be summed."))?;
                    total = total
                        .checked_add(number)
                        .map_err(|error| Fault::skippable(decimal_error(error)))?;
                }
                Ok(Value::Number(total))
            }
            Self::ListMinimum(name) => {
                let elements = snapshot_list(values, name)?;
                let mut minimum = None;
                for element in &elements {
                    let number = numeric_element(element)
                        .ok_or_else(|| Fault::skippable("Only numeric lists have a minimum."))?;
                    minimum = Some(minimum.map_or(number, |current: Decimal| current.min(number)));
                }
                minimum
                    .map(Value::Number)
                    .ok_or_else(|| Fault::skippable("This list is empty, so there is no minimum."))
            }
            Self::ListMaximum(name) => {
                let elements = snapshot_list(values, name)?;
                let mut maximum = None;
                for element in &elements {
                    let number = numeric_element(element)
                        .ok_or_else(|| Fault::skippable("Only numeric lists have a maximum."))?;
                    maximum = Some(maximum.map_or(number, |current: Decimal| current.max(number)));
                }
                maximum
                    .map(Value::Number)
                    .ok_or_else(|| Fault::skippable("This list is empty, so there is no maximum."))
            }
            Self::ListModes(name) => statistics::modes(values, name),
            Self::ListStatistic(name, operation) => statistics::evaluate(values, name, operation),
            Self::ListAverage(name) => {
                let elements = snapshot_list(values, name)?;
                if elements.is_empty() {
                    return Err(Fault::skippable(
                        "This list is empty, so there is no average.",
                    ));
                }
                let mut total = Decimal::ZERO;
                for element in &elements {
                    let number = numeric_element(element)
                        .ok_or_else(|| Fault::skippable("Only numeric lists have an average."))?;
                    total = total
                        .checked_add(number)
                        .map_err(|error| Fault::skippable(decimal_error(error)))?;
                }
                let count = Decimal::from(
                    i64::try_from(elements.len())
                        .map_err(|_| Fault::from("This list is too long to average."))?,
                );
                total
                    .checked_div(count)
                    .map(Value::Number)
                    .map_err(|error| Fault::skippable(decimal_error(error)))
            }
            Self::RecordField(record_name, field_name) => {
                let Some(Value::Record(record)) = values.get(record_name) else {
                    unreachable!("check requires a record here")
                };
                record
                    .borrow()
                    .get(field_name)
                    .cloned()
                    .map(value_from_record_value)
                    .ok_or_else(|| {
                        format!("This record does not have a field named '{field_name}'.")
                    })
                    .map_err(Fault::skippable)
            }
            Self::RecordFields(record_name) => {
                let Some(Value::Record(record)) = values.get(record_name) else {
                    unreachable!("check requires a record here")
                };
                let fields = record
                    .borrow()
                    .snapshot()
                    .map_err(|error| Fault::skippable(error.to_string()))?;
                let elements = fields
                    .iter()
                    .map(|field| ListElement::text_rc(Rc::from(field.name())))
                    .collect::<Vec<_>>();
                derived_list(elements, ElementKind::Text, list_budget)
            }
            Self::Absolute(expression) => {
                let Value::Number(number) =
                    expression.evaluate(values, value_limit, list_budget)?
                else {
                    unreachable!("check requires a number here")
                };
                number
                    .checked_abs()
                    .map(Value::Number)
                    .map_err(|error| Fault::skippable(decimal_error(error)))
            }
            Self::Power(base, exponent) => {
                let Value::Number(base) = base.evaluate(values, value_limit, list_budget)? else {
                    unreachable!("check requires a number here")
                };
                let Value::Number(exponent) =
                    exponent.evaluate(values, value_limit, list_budget)?
                else {
                    unreachable!("check requires a number here")
                };
                let Some(exponent) = exponent.to_i64() else {
                    return Err(Fault::skippable(
                        "The power exponent must be a whole number.",
                    ));
                };
                if exponent < 0 {
                    return Err(Fault::skippable("The power exponent cannot be negative."));
                }
                let mut result = Decimal::parse("1").expect("1 is valid");
                let mut remaining = exponent as u64;
                let mut factor = base;
                while remaining > 0 {
                    if remaining % 2 == 1 {
                        result = result
                            .checked_mul(factor)
                            .map_err(|error| Fault::skippable(decimal_error(error)))?;
                    }
                    remaining /= 2;
                    if remaining > 0 {
                        factor = factor
                            .checked_mul(factor)
                            .map_err(|error| Fault::skippable(decimal_error(error)))?;
                    }
                }
                Ok(Value::Number(result))
            }
            Self::SquareRoot(expression) => {
                let Value::Number(number) =
                    expression.evaluate(values, value_limit, list_budget)?
                else {
                    unreachable!("check requires a number here")
                };
                if number.is_negative() {
                    return Err(Fault::skippable(
                        "A square root needs a zero or positive number.",
                    ));
                }
                if number.is_zero() {
                    return Ok(Value::Number(Decimal::ZERO));
                }
                let mut guess = if number > Decimal::parse("1").expect("1 is valid") {
                    number
                } else {
                    Decimal::parse("1").expect("1 is valid")
                };
                for _ in 0..64 {
                    let quotient = number
                        .checked_div(guess)
                        .map_err(|error| Fault::skippable(decimal_error(error)))?;
                    let next = guess
                        .checked_add(quotient)
                        .and_then(|sum| sum.checked_div(Decimal::parse("2").expect("2 is valid")))
                        .map_err(|error| Fault::skippable(decimal_error(error)))?;
                    if next == guess {
                        break;
                    }
                    guess = next;
                }
                Ok(Value::Number(guess))
            }
            Self::Percent(percent, value) => {
                let (Value::Number(percent), Value::Number(value)) = (
                    percent.evaluate(values, value_limit, list_budget)?,
                    value.evaluate(values, value_limit, list_budget)?,
                ) else {
                    unreachable!("check requires numbers here")
                };
                percent
                    .checked_mul(value)
                    .and_then(|answer| {
                        answer.checked_div(Decimal::parse("100").expect("100 is valid"))
                    })
                    .map(Value::Number)
                    .map_err(|error| Fault::skippable(decimal_error(error)))
            }
            Self::RoundUp(expression) => {
                let Value::Number(number) =
                    expression.evaluate(values, value_limit, list_budget)?
                else {
                    unreachable!("check requires a number here")
                };
                number
                    .round_up()
                    .map(Value::Number)
                    .map_err(|error| Fault::skippable(decimal_error(error)))
            }
            Self::RoundDown(expression) => {
                let Value::Number(number) =
                    expression.evaluate(values, value_limit, list_budget)?
                else {
                    unreachable!("check requires a number here")
                };
                number
                    .round_down()
                    .map(Value::Number)
                    .map_err(|error| Fault::skippable(decimal_error(error)))
            }
            Self::Remainder(left, right) => {
                let Value::Number(left) = left.evaluate(values, value_limit, list_budget)? else {
                    unreachable!("check requires a number here")
                };
                let Value::Number(right) = right.evaluate(values, value_limit, list_budget)? else {
                    unreachable!("check requires a number here")
                };
                left.checked_rem(right)
                    .map(Value::Number)
                    .map_err(|error| Fault::skippable(decimal_error(error)))
            }
            Self::Smaller(left, right) | Self::Larger(left, right) => {
                let Value::Number(left) = left.evaluate(values, value_limit, list_budget)? else {
                    unreachable!("check requires a number here")
                };
                let Value::Number(right) = right.evaluate(values, value_limit, list_budget)? else {
                    unreachable!("check requires a number here")
                };
                let choose_left = match self {
                    Self::Smaller(_, _) => left <= right,
                    Self::Larger(_, _) => left >= right,
                    _ => unreachable!(),
                };
                Ok(Value::Number(if choose_left { left } else { right }))
            }
            Self::NumberFromText(expression) => {
                let Value::Text(text) = expression.evaluate(values, value_limit, list_budget)?
                else {
                    unreachable!("check requires text here")
                };
                if text.len() > MAX_NUMBER_TEXT_BYTES {
                    return Err(
                        "This text is too long to convert. Keep it to 64 bytes or fewer.".into(),
                    );
                }
                Decimal::parse(text.trim())
                    .map(Value::Number)
                    .map_err(|error| Fault::skippable(number_from_text_error(error)))
            }
            Self::TextFromNumber(expression) => {
                let value = expression.evaluate(values, value_limit, list_budget)?;
                Ok(Value::Text(value.as_text(value_limit, list_budget)?.into()))
            }
            Self::TextFromBoolean(expression) => {
                let Value::Boolean(value) =
                    expression.evaluate(values, value_limit, list_budget)?
                else {
                    unreachable!("check requires yes or no here")
                };
                Ok(Value::Text(if value { "yes" } else { "no" }.into()))
            }
            Self::BooleanFromText(expression) => {
                let Value::Text(text) = expression.evaluate(values, value_limit, list_budget)?
                else {
                    unreachable!("check requires text here")
                };
                match text.as_ref() {
                    "yes" => Ok(Value::Boolean(true)),
                    "no" => Ok(Value::Boolean(false)),
                    _ => Err(Fault::skippable(
                        "Use exactly \"yes\" or \"no\" to convert text to a boolean.",
                    )),
                }
            }
            Self::TextPad(text, width, left) => {
                let text = text.text(values, value_limit, list_budget)?;
                let width = width.number_value(values, value_limit, list_budget)?;
                let Some(width) = width.to_i64() else {
                    return Err(Fault::skippable(
                        "Text padding needs 0 or a positive whole-number width.",
                    ));
                };
                if width < 0 {
                    return Err(Fault::skippable(
                        "Text padding needs 0 or a positive whole-number width.",
                    ));
                }
                let count = i64::try_from(text.chars().count())
                    .map_err(|_| Fault::from("This text is too long to pad."))?;
                if width <= count {
                    return Ok(Value::Text(text));
                }
                let padding_size = (width - count) as u128;
                let total_size = text.len() as u128 + padding_size;
                if total_size > value_limit as u128 {
                    return Err(Fault::from(
                        "The padded text is too large. Use a smaller width.",
                    ));
                }
                let total_size = usize::try_from(total_size)
                    .map_err(|_| Fault::from("The padded text is too large."))?;
                let padding_size = usize::try_from(padding_size)
                    .map_err(|_| Fault::skippable("The text padding width is too large."))?;
                let mut padded = String::new();
                padded
                    .try_reserve_exact(total_size)
                    .map_err(|_| Fault::from("There is not enough memory to pad this text."))?;
                if *left {
                    for _ in 0..padding_size {
                        padded.push(' ');
                    }
                    padded.push_str(&text);
                } else {
                    padded.push_str(&text);
                    for _ in 0..padding_size {
                        padded.push(' ');
                    }
                }
                Ok(Value::Text(padded.into()))
            }
            Self::ErrorMessage => {
                let Some(Value::Text(message)) = values.get("__vilok_error_message") else {
                    return Err(Fault::skippable(
                        "Use 'error message' only inside the 'otherwise' steps of 'try'.",
                    ));
                };
                Ok(Value::Text(message.clone()))
            }
            Self::TextLength(expression) => {
                let Value::Text(text) = expression.evaluate(values, value_limit, list_budget)?
                else {
                    unreachable!("check requires text here")
                };
                let length = i64::try_from(text.chars().count())
                    .map_err(|_| "This text is too long to count.".to_string())?;
                Ok(Value::Number(Decimal::from(length)))
            }
            Self::Uppercase(expression) | Self::Lowercase(expression) => {
                let Value::Text(text) = expression.evaluate(values, value_limit, list_budget)?
                else {
                    unreachable!("check requires text here")
                };
                let upper = matches!(self, Self::Uppercase(_));
                change_case(&text, upper, value_limit).map(|text| Value::Text(text.into()))
            }
            Self::Trimmed(expression) => {
                let text = expression.text(values, value_limit, list_budget)?;
                Ok(Value::Text(text.trim().into()))
            }
            Self::TextRepeat(text, count) => {
                let text = text.text(values, value_limit, list_budget)?;
                let count = count.number_value(values, value_limit, list_budget)?;
                let Some(count) = count.to_i64() else {
                    return Err(Fault::skippable("Use a whole-number repeat count."));
                };
                if count < 0 {
                    return Err(Fault::skippable(
                        "The text repeat count cannot be negative.",
                    ));
                }
                let count = usize::try_from(count)
                    .map_err(|_| Fault::skippable("The text repeat count is too large."))?;
                let bytes = text
                    .len()
                    .checked_mul(count)
                    .ok_or_else(|| Fault::from("The repeated text is too large."))?;
                if bytes > value_limit {
                    return Err(Fault::from(
                        "The repeated text is too large. Use shorter text.",
                    ));
                }
                Ok(Value::Text(text.repeat(count).into()))
            }
            Self::TextRemove(text, remove) => {
                let text = text.text(values, value_limit, list_budget)?;
                let remove = remove.text(values, value_limit, list_budget)?;
                if remove.is_empty() {
                    return Err(Fault::skippable("Remove at least one character."));
                }
                let changed = text.replace(remove.as_ref(), "");
                if changed.len() > value_limit {
                    return Err(Fault::from(
                        "The changed text is too large. Use shorter text.",
                    ));
                }
                Ok(Value::Text(changed.into()))
            }
            Self::TextBefore(text, separator) => {
                let text = text.text(values, value_limit, list_budget)?;
                let separator = separator.text(values, value_limit, list_budget)?;
                if separator.is_empty() {
                    return Err(Fault::skippable(
                        "Use a separator with at least one character.",
                    ));
                }
                let result = text
                    .split_once(separator.as_ref())
                    .map_or(text.as_ref(), |(before, _)| before);
                Ok(Value::Text(result.to_string().into()))
            }
            Self::TextAfter(text, separator) => {
                let text = text.text(values, value_limit, list_budget)?;
                let separator = separator.text(values, value_limit, list_budget)?;
                if separator.is_empty() {
                    return Err(Fault::skippable(
                        "Use a separator with at least one character.",
                    ));
                }
                let result = text
                    .split_once(separator.as_ref())
                    .map_or("", |(_, after)| after);
                Ok(Value::Text(result.to_string().into()))
            }
            Self::Split(expression, separator) => {
                let text = expression.text(values, value_limit, list_budget)?;
                let separator = match separator {
                    Some(separator) => Some(separator.text(values, value_limit, list_budget)?),
                    None => None,
                };
                split_text(&text, separator.as_deref(), list_budget)
            }
            Self::Joined(name, separator) => {
                let separator = separator.text(values, value_limit, list_budget)?;
                let Some(Value::List(list)) = values.get(name) else {
                    unreachable!("check requires a list here")
                };
                let list = list.borrow();
                let mut joined = String::new();
                for index in 0..list.len() {
                    let item = list.get(index).map_err(|error| error.to_string())?;
                    let piece =
                        value_from_list_element(item.clone()).as_text(value_limit, list_budget)?;
                    let extra = if index > 0 { separator.len() } else { 0 };
                    if joined
                        .len()
                        .saturating_add(extra)
                        .saturating_add(piece.len())
                        > value_limit
                    {
                        return Err("The joined text is too large. Use shorter text.".into());
                    }
                    if index > 0 {
                        joined.push_str(&separator);
                    }
                    joined.push_str(&piece);
                }
                Ok(Value::Text(joined.into()))
            }
            Self::Letter(position, text) => {
                let position =
                    letter_position(position.number_value(values, value_limit, list_budget)?)?;
                let text = text.text(values, value_limit, list_budget)?;
                letter_range(&text, position, position)
            }
            Self::FirstLetter(text) => {
                let text = text.text(values, value_limit, list_budget)?;
                text.chars()
                    .next()
                    .map(|letter| Value::Text(letter.to_string().into()))
                    .ok_or_else(|| {
                        Fault::skippable("This text is empty, so it has no first letter.")
                    })
            }
            Self::LastLetter(text) => {
                let text = text.text(values, value_limit, list_budget)?;
                text.chars()
                    .next_back()
                    .map(|letter| Value::Text(letter.to_string().into()))
                    .ok_or_else(|| {
                        Fault::skippable("This text is empty, so it has no last letter.")
                    })
            }
            Self::Letters(first, last, text) => {
                let first =
                    letter_position(first.number_value(values, value_limit, list_budget)?)?;
                let last = letter_position(last.number_value(values, value_limit, list_budget)?)?;
                if last < first {
                    return Err(Fault::skippable(format!(
                        "Letters {first} through {last} run backwards. Put the smaller number first."
                    )));
                }
                let text = text.text(values, value_limit, list_budget)?;
                letter_range(&text, first, last)
            }
        }
    }
}

impl Expression<'_> {
    fn text(
        &self,
        values: &Values,
        value_limit: usize,
        list_budget: &EvalBudget,
    ) -> Result<Rc<str>, Fault> {
        let Value::Text(text) = self.evaluate(values, value_limit, list_budget)? else {
            unreachable!("check requires text here")
        };
        Ok(text)
    }

    fn number_value(
        &self,
        values: &Values,
        value_limit: usize,
        list_budget: &EvalBudget,
    ) -> Result<Decimal, Fault> {
        let Value::Number(number) = self.evaluate(values, value_limit, list_budget)? else {
            unreachable!("check requires a number here")
        };
        Ok(number)
    }
}

/// A letter number: a positive whole number, counted from 1.
fn letter_position(number: Decimal) -> Result<usize, Fault> {
    match number.to_i64().and_then(|n| usize::try_from(n).ok()) {
        Some(position) if position >= 1 && number.is_whole() => Ok(position),
        _ => Err(Fault::skippable(
            "Use a positive whole number for a letter number, like 1.",
        )),
    }
}

/// Characters `first` through `last` (counted from 1, both included).
///
/// The result is a slice of the original text, so it can never be larger
/// than the text it came from.
fn letter_range(text: &str, first: usize, last: usize) -> Result<Value, Fault> {
    let length = text.chars().count();
    if last > length {
        return Err(Fault::skippable(format!(
            "This text has {length} letters, so there is no letter {last}."
        )));
    }
    let start = text
        .char_indices()
        .nth(first - 1)
        .map_or(text.len(), |(i, _)| i);
    let end = text.char_indices().nth(last).map_or(text.len(), |(i, _)| i);
    Ok(Value::Text(text[start..end].into()))
}

/// Splits text into a bounded list of text.
///
/// `None` splits at runs of white space and skips empty pieces. A separator
/// keeps empty pieces between separators. Lists cannot be empty, so text with
/// no words is a failure a `try` can catch. List caps stop the run.
fn split_text(
    text: &str,
    separator: Option<&str>,
    list_budget: &EvalBudget,
) -> Result<Value, Fault> {
    if separator == Some("") {
        return Err(Fault::skippable(
            "Split at something with at least one character, like \",\".",
        ));
    }
    let mut list = List::new_typed(ElementKind::Text, ListLimits::default(), &list_budget.lists);
    let mut add = |piece: &str| -> Result<(), Fault> {
        let element = ListElement::text(piece).map_err(|error| error.to_string())?;
        list.add(element).map_err(|error| error.to_string())?;
        Ok(())
    };
    match separator {
        Some(separator) => text.split(separator).try_for_each(&mut add)?,
        None => text.split_whitespace().try_for_each(&mut add)?,
    }
    if list.is_empty() {
        return Err(Fault::skippable(
            "This text has no words, so there is no list to make.",
        ));
    }
    Ok(Value::List(Rc::new(RefCell::new(list))))
}

/// Replaces every match of `old` in `text`, left to right, in one pass.
///
/// The result is built piece by piece and stops with the joined-text budget
/// message before it grows past `value_limit`.
fn replace_every(text: &str, old: &str, new: &str, value_limit: usize) -> Result<String, Fault> {
    if old.is_empty() {
        return Err(Fault::skippable(
            "Look for at least one character to replace.",
        ));
    }
    let mut changed = String::new();
    let mut push = |piece: &str| -> Result<(), Fault> {
        if changed.len().saturating_add(piece.len()) > value_limit {
            return Err("The changed text is too large. Use shorter text.".into());
        }
        changed
            .try_reserve(piece.len())
            .map_err(|_| "Not enough memory to change this text.".to_string())?;
        changed.push_str(piece);
        Ok(())
    };
    let mut rest = text;
    while let Some(found) = rest.find(old) {
        push(&rest[..found])?;
        push(new)?;
        rest = &rest[found + old.len()..];
    }
    push(rest)?;
    Ok(changed)
}

/// Changes the case of every character with Rust's standard Unicode rules.
///
/// The result can be longer than the input (`ß` becomes `SS`), so it is built
/// one character at a time and stops with the joined-text budget message
/// before it grows past `value_limit`. Nothing is truncated.
fn change_case(text: &str, upper: bool, value_limit: usize) -> Result<String, Fault> {
    let mut changed = String::new();
    changed
        .try_reserve(text.len().min(value_limit))
        .map_err(|_| "Not enough memory to change this text.".to_string())?;
    let mut buffer = [0; 4];
    for character in text.chars() {
        let mut push = |piece: char| -> Result<(), Fault> {
            let encoded = piece.encode_utf8(&mut buffer);
            if changed.len().saturating_add(encoded.len()) > value_limit {
                return Err("The changed text is too large. Use shorter text.".into());
            }
            changed.push_str(encoded);
            Ok(())
        };
        if upper {
            character.to_uppercase().try_for_each(&mut push)?;
        } else {
            character.to_lowercase().try_for_each(&mut push)?;
        }
    }
    Ok(changed)
}

fn list_element(value: Value) -> Result<ListElement, String> {
    match value {
        Value::Text(text) => Ok(ListElement::text_rc(text)),
        Value::Number(number) => Ok(ListElement::decimal(number)),
        Value::Boolean(value) => Ok(ListElement::boolean(value)),
        Value::Nested(_) => Err("An ordinary list cannot hold nested collections.".into()),
        Value::Table(_) => Err("An ordinary list cannot hold a table.".into()),
        Value::Tuple(_) => Err("An ordinary list cannot hold a tuple.".into()),
        Value::Set(_) => Err("An ordinary list cannot hold a set.".into()),
        Value::Dictionary(_) => Err("An ordinary list cannot hold a dictionary.".into()),
        Value::Queue(_) => Err("An ordinary list cannot hold a queue.".into()),
        Value::BigDecimal(_) => Err("Lists cannot contain big decimals yet.".into()),
        Value::Quantity(_) => Err("A list cannot hold quantities.".into()),
        Value::Fixed(_) => Err("A list cannot hold a fixed collection.".into()),
        Value::List(_) => Err("Lists cannot contain other lists.".into()),
        Value::Record(_) => Err("Lists cannot contain records yet.".into()),
    }
}

fn value_from_list_element(value: ListElement) -> Value {
    match value {
        ListElement::Text(text) => Value::Text(text),
        ListElement::Number(number) => Value::Number(Decimal::from(number)),
        ListElement::Decimal(number) => Value::Number(number),
        ListElement::Boolean(value) => Value::Boolean(value),
    }
}

fn record_value(value: Value) -> Result<RecordValue, String> {
    match value {
        Value::Text(text) => Ok(RecordValue::text_rc(text)),
        Value::Number(number) => Ok(RecordValue::decimal(number)),
        Value::Boolean(value) => Ok(RecordValue::boolean(value)),
        Value::BigDecimal(_)
        | Value::Quantity(_)
        | Value::Nested(_)
        | Value::Table(_)
        | Value::Tuple(_)
        | Value::Set(_)
        | Value::Dictionary(_)
        | Value::Queue(_)
        | Value::Fixed(_)
        | Value::List(_)
        | Value::Record(_) => Err(
            "Record fields can hold text, numbers or yes/no values, not another collection.".into(),
        ),
    }
}

fn value_from_record_value(value: RecordValue) -> Value {
    match value {
        RecordValue::Text(text) => Value::Text(text),
        RecordValue::Number(number) => Value::Number(Decimal::from(number)),
        RecordValue::Decimal(number) => Value::Number(number),
        RecordValue::Boolean(value) => Value::Boolean(value),
    }
}

fn list_index(index: Decimal) -> Result<i64, String> {
    let Some(index) = index.to_i64() else {
        return Err("Use a positive whole number for an item number, like 1.".into());
    };
    if index <= 0 {
        return Err("Item numbers start at 1. Use a positive whole number.".into());
    }
    Ok(index - 1)
}

fn checked_list_index(index: i64, len: usize) -> Result<usize, String> {
    let requested = index + 1;
    let len = i64::try_from(len).unwrap_or(i64::MAX);
    if requested > len {
        return Err(format!(
            "Item number {requested} does not exist in this list of {len} items. Item numbers start at 1."
        ));
    }
    usize::try_from(index)
        .map_err(|_| "Use a positive whole number for an item number, like 1.".into())
}

fn list_value_mut<'a>(
    values: &'a mut Values<'_>,
    name: &str,
) -> &'a mut Rc<RefCell<List<ListElement>>> {
    let Some(Value::List(list)) = values.get_mut(name) else {
        unreachable!("check requires a list here")
    };
    list
}

fn record_value_mut<'a>(values: &'a mut Values<'_>, name: &str) -> &'a mut Rc<RefCell<Record>> {
    let Some(Value::Record(record)) = values.get_mut(name) else {
        unreachable!("check requires a record here")
    };
    record
}

impl Comparison<'_> {
    fn evaluate(
        &self,
        values: &Values,
        value_limit: usize,
        list_budget: &EvalBudget,
    ) -> Result<bool, Fault> {
        let left = self.left.evaluate(values, value_limit, list_budget)?;
        let right = self.right.evaluate(values, value_limit, list_budget)?;
        if let (Value::Tuple(a), Value::Tuple(b)) = (&left, &right) {
            list_budget
                .lists
                .charge_steps(a.work().saturating_add(b.work()))
                .map_err(|e| e.to_string())?;
        }
        if let (Value::BigDecimal(a), Value::BigDecimal(b)) = (&left, &right) {
            list_budget.spend(a.aligned_work(b))?;
            let order = a.checked_cmp(b, BigLimits::default()).map_err(big_fault)?;
            return Ok(match self.op {
                ComparisonOp::Is => order.is_eq(),
                ComparisonOp::IsNot => !order.is_eq(),
                ComparisonOp::MoreThan => order.is_gt(),
                ComparisonOp::LessThan => order.is_lt(),
                ComparisonOp::AtLeast => order.is_ge(),
                ComparisonOp::AtMost => order.is_le(),
                _ => unreachable!("checked numeric comparison"),
            });
        }
        Ok(match self.op {
            ComparisonOp::Is => left == right,
            ComparisonOp::IsNot => left != right,
            ComparisonOp::MoreThan => match (left, right) {
                (Value::Number(a), Value::Number(b)) => a > b,
                _ => unreachable!("check requires numbers here"),
            },
            ComparisonOp::LessThan => match (left, right) {
                (Value::Number(a), Value::Number(b)) => a < b,
                _ => unreachable!("check requires numbers here"),
            },
            ComparisonOp::AtLeast => match (left, right) {
                (Value::Number(a), Value::Number(b)) => a >= b,
                _ => unreachable!("check requires numbers here"),
            },
            ComparisonOp::AtMost => match (left, right) {
                (Value::Number(a), Value::Number(b)) => a <= b,
                _ => unreachable!("check requires numbers here"),
            },
            ComparisonOp::Contains => match (left, right) {
                (Value::Text(a), Value::Text(b)) => a.contains(&*b),
                _ => unreachable!("check requires text here"),
            },
            ComparisonOp::StartsWith => match (left, right) {
                (Value::Text(a), Value::Text(b)) => a.starts_with(&*b),
                _ => unreachable!("check requires text here"),
            },
            ComparisonOp::EndsWith => match (left, right) {
                (Value::Text(a), Value::Text(b)) => a.ends_with(&*b),
                _ => unreachable!("check requires text here"),
            },
        })
    }
}

impl Condition<'_> {
    fn evaluate(
        &self,
        values: &Values,
        value_limit: usize,
        list_budget: &EvalBudget,
    ) -> Result<bool, Fault> {
        match self {
            Self::Static(value, _) => Ok(*value),
            Self::Check(comparison) => comparison.evaluate(values, value_limit, list_budget),
            Self::Value(term) => Ok(matches!(term.get(values), Value::Boolean(true))),
            Self::In(value, target) => {
                let value = value.evaluate(values, value_limit, list_budget)?;
                match values.get(target) {
                    Some(Value::Set(set)) => set.borrow().contains(value, &list_budget.lists),
                    Some(Value::List(list)) => {
                        let item = list_element(value).map_err(Fault::from)?;
                        Ok(list.borrow().contains(&item))
                    }
                    Some(Value::Record(record)) => {
                        let Value::Text(field) = value else {
                            unreachable!("check requires text for a record field");
                        };
                        Ok(record.borrow().contains(field.as_ref()))
                    }
                    _ => unreachable!("check requires a list or record here"),
                }
            }
            Self::Between(value, lower, upper, negated) => {
                let value = value.evaluate(values, value_limit, list_budget)?;
                let lower = lower.evaluate(values, value_limit, list_budget)?;
                let upper = upper.evaluate(values, value_limit, list_budget)?;
                let (Value::Number(value), Value::Number(lower), Value::Number(upper)) =
                    (value, lower, upper)
                else {
                    unreachable!("check requires numbers here");
                };
                let matched = value >= lower && value <= upper;
                Ok(if *negated { !matched } else { matched })
            }
            Self::Empty(value, negated) => {
                let value = value.evaluate(values, value_limit, list_budget)?;
                let Value::Text(value) = value else {
                    unreachable!("check requires text here");
                };
                let matched = value.is_empty();
                Ok(if *negated { !matched } else { matched })
            }
            Self::Not(condition) => Ok(!condition.evaluate(values, value_limit, list_budget)?),
            Self::All(conditions) => {
                for condition in conditions {
                    if !condition.evaluate(values, value_limit, list_budget)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            Self::Any(conditions) => {
                for condition in conditions {
                    if condition.evaluate(values, value_limit, list_budget)? {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
        }
    }
}

type ActionExecutor<'a, 'io> =
    fn(&mut Run<'a, 'io>, &usize, &Action<'a>, usize) -> Result<BlockFlow, Fault>;

struct Run<'a, 'io> {
    values: Values<'a>,
    constants: std::collections::HashSet<&'a str>,
    tasks: &'a [TaskDefinition<'a>],
    procedures: &'a [ProcedureDefinition<'a>],
    reader: AnswerReader<'io>,
    output: LimitedWriter<'io>,
    value_limit: usize,
    list_budget: EvalBudget,
    record_budget: RecordRunBudget,
    started: usize,
    completed: usize,
    task_depth: usize,
    task_frame: bool,
}

const WRITE_ERROR: &str = "Could not show the result. Check that your terminal is open.";
const MAX_NUMBER_TEXT_BYTES: usize = 64;
const MAX_TASK_CALL_DEPTH: usize = 16;
const MAX_TASK_FRAME_VALUES: usize = 256;

impl<'a> Run<'a, '_> {
    fn reject_constant(&self, name: &str) -> Result<(), String> {
        if self.constants.contains(name) {
            Err(format!(
                "'{name}' is a constant and cannot be changed. Use 'set' with a different name."
            ))
        } else {
            Ok(())
        }
    }
    fn prepare_value(&mut self, name: &'a str) -> Result<(), String> {
        if self.constants.contains(name) {
            return Err(format!(
                "'{name}' is a constant and cannot be changed. Use 'set' with a different name."
            ));
        }
        if !self.values.contains_key(name) {
            if self.task_frame && self.values.len() >= MAX_TASK_FRAME_VALUES {
                return Err(format!(
                    "A task call can hold at most {MAX_TASK_FRAME_VALUES} input and local values."
                ));
            }
            self.values
                .try_reserve(1)
                .map_err(|_| "Not enough memory to store this value.".to_string())?;
        }
        Ok(())
    }
    fn set_value(&mut self, name: &'a str, value: Value) -> Result<(), String> {
        self.prepare_value(name)?;
        self.values.insert(name, value);
        Ok(())
    }

    fn call_task(&mut self, task_name: &'a str, arguments: Vec<Value>) -> Result<Value, Fault> {
        let task = self
            .tasks
            .iter()
            .find(|task| task.name == task_name)
            .expect("checked task calls have a definition");
        if self.task_depth >= MAX_TASK_CALL_DEPTH {
            return Err(Fault::from("This run reached its task call-depth limit."));
        }
        if arguments.len() != task.parameters.len() {
            return Err(Fault::from(
                "This task call has the wrong number of inputs.",
            ));
        }
        for (parameter, value) in task.parameters.iter().zip(&arguments) {
            if value.kind() != parameter.kind {
                return Err(Fault::from(format!(
                    "Input '{}' for task '{}' has the wrong kind.",
                    parameter.name, task.name
                )));
            }
        }
        let mut frame = HashMap::new();
        frame
            .try_reserve(task.parameters.len())
            .map_err(|_| Fault::from("Not enough memory to start this task."))?;
        for (parameter, value) in task.parameters.iter().zip(arguments) {
            frame.insert(parameter.name, private_value(&value, &self.list_budget)?);
        }
        let caller_values = std::mem::replace(&mut self.values, frame);
        let caller_constants = std::mem::take(&mut self.constants);
        let caller_task_frame = self.task_frame;
        self.task_depth += 1;
        self.task_frame = true;
        let result = self.block(&task.body).and_then(|flow| {
            if matches!(flow, BlockFlow::Break | BlockFlow::Continue) {
                return Err(Fault::from(
                    "A task cannot leave through break or continue.",
                ));
            }
            if let BlockFlow::Return(value) = flow {
                return Ok(value);
            }
            Err(Fault::from(
                "A checked returning task finished without giving back a value.",
            ))
        });
        self.task_depth -= 1;
        self.task_frame = caller_task_frame;
        self.values = caller_values;
        self.constants = caller_constants;
        let value = result.map_err(|fault| fault.in_call("Task", task.name))?;
        if value.kind() != task.return_kind {
            return Err(Fault::from(format!(
                "Task '{}' returned a value of the wrong kind.",
                task.name
            )));
        }
        Ok(value)
    }

    fn write_error(&self) -> String {
        if self.output.reached() {
            format!(
                "This run showed more than {} of output. Try fewer repeats or shorter output.",
                budget::format_bytes(self.output.limit())
            )
        } else {
            WRITE_ERROR.to_string()
        }
    }

    fn answer_error(error: AnswerError) -> String {
        match error {
            AnswerError::EndOfInput => {
                "Input ended. Run again and answer the question.".to_string()
            }
            AnswerError::TooLong { limit } => format!(
                "This answer is longer than {}. Run again with a shorter answer.",
                budget::format_bytes(limit)
            ),
            AnswerError::TotalExceeded { limit } => format!(
                "Answers used more than {} in this run. Use fewer or shorter answers.",
                budget::format_bytes(limit)
            ),
            AnswerError::InvalidUtf8 => {
                "This answer is not valid UTF-8 text. Run again with a plain text answer."
                    .to_string()
            }
            AnswerError::Io => "Could not read the answer. Try typing it again.".to_string(),
            AnswerError::OutOfMemory => {
                "Not enough memory to read the answer. Run again with a shorter answer.".to_string()
            }
        }
    }

    fn ask(&mut self, name: &str, kind: Kind) -> Result<Value, String> {
        loop {
            if write!(self.output, "{name}: ")
                .and_then(|_| self.output.flush())
                .is_err()
            {
                return Err(self.write_error());
            }
            let text = self.reader.read_answer().map_err(Self::answer_error)?;
            if kind == Kind::Text && !text.chars().any(char::is_control) {
                return Ok(Value::Text(text.as_str().into()));
            }
            if kind == Kind::Number {
                match Decimal::parse(text.trim()) {
                    Ok(number) => return Ok(Value::Number(number)),
                    Err(error) => {
                        let message = match error {
                            DecimalError::Empty
                            | DecimalError::InvalidFormat
                            | DecimalError::ExponentNotSupported
                            | DecimalError::TooManyFractionDigits
                            | DecimalError::LiteralTooLarge
                            | DecimalError::LiteralTooSmall => {
                                "Enter a number, like 5, -3 or 2.50."
                            }
                            _ => decimal_error(error),
                        };
                        if writeln!(self.output, "{message}").is_err() {
                            return Err(self.write_error());
                        }
                    }
                }
            } else if writeln!(self.output, "Enter plain text without control characters.").is_err()
            {
                return Err(self.write_error());
            }
        }
    }

    fn count(&mut self, line: usize) -> Result<(), String> {
        if self.started >= 1_000_000 {
            return Err(format!(
                "Line {line}: This run reached one million steps. Try fewer repeats."
            ));
        }
        self.started += 1;
        Ok(())
    }

    #[inline(never)]
    fn execute_choice(
        &mut self,
        line: &usize,
        action: &Action<'a>,
        completed: usize,
    ) -> Result<BlockFlow, Fault> {
        let fail = |fault: Fault| Fault {
            why: format!("Line {line}: {} Steps completed: {completed}.", fault.why),
            skippable: fault.skippable,
        };
        match action {
            Action::If(condition, yes, no, _) => {
                let matched = condition
                    .evaluate(&self.values, self.value_limit, &self.list_budget)
                    .map_err(fail)?;
                let flow = self.block(if matched { yes } else { no })?;
                if flow != BlockFlow::Normal {
                    return Ok(flow);
                }
            }
            _ => unreachable!("action dispatcher"),
        }
        Ok(BlockFlow::Normal)
    }

    #[inline(never)]
    fn execute_repeat(
        &mut self,
        line: &usize,
        action: &Action<'a>,
        completed: usize,
    ) -> Result<BlockFlow, Fault> {
        let fail = |fault: Fault| Fault {
            why: format!("Line {line}: {} Steps completed: {completed}.", fault.why),
            skippable: fault.skippable,
        };
        match action {
            Action::Repeat(times, body) => {
                let total = times
                    .evaluate(&self.values, self.value_limit, &self.list_budget)
                    .map_err(fail)?;
                let Value::Number(total) = total else {
                    unreachable!("check requires a number here")
                };
                let Some(total) = total.to_i64() else {
                    return Err(fail(Fault::skippable(
                        "Use a whole number as the repeat count.",
                    )));
                };
                if total < 0 {
                    return Err(fail(Fault::skippable(
                        "The repeat count cannot be negative. Use 0 or a positive number.",
                    )));
                }
                for round in 0..total {
                    if round > 0 {
                        self.count(*line)?;
                    }
                    match self.block(body)? {
                        BlockFlow::Normal => {}
                        BlockFlow::Continue => continue,
                        BlockFlow::Break => break,
                        flow @ BlockFlow::Return(_) => return Ok(flow),
                    }
                }
            }
            Action::RepeatWhile(condition, body) => loop {
                self.count(*line).map_err(|why| fail(why.into()))?;
                let matched = condition
                    .evaluate(&self.values, self.value_limit, &self.list_budget)
                    .map_err(fail)?;
                if !matched {
                    break;
                }
                match self.block(body)? {
                    BlockFlow::Normal => {}
                    BlockFlow::Continue => continue,
                    BlockFlow::Break => break,
                    flow @ BlockFlow::Return(_) => return Ok(flow),
                }
            },
            Action::RepeatUntil(condition, body) => loop {
                match self.block(body)? {
                    BlockFlow::Normal => {}
                    BlockFlow::Continue => {}
                    BlockFlow::Break => break,
                    flow @ BlockFlow::Return(_) => return Ok(flow),
                }
                self.count(*line).map_err(|why| fail(why.into()))?;
                let matched = condition
                    .evaluate(&self.values, self.value_limit, &self.list_budget)
                    .map_err(fail)?;
                if matched {
                    break;
                }
            },
            _ => unreachable!("action dispatcher"),
        }
        Ok(BlockFlow::Normal)
    }

    #[inline(never)]
    fn execute_for(
        &mut self,
        line: &usize,
        action: &Action<'a>,
        completed: usize,
    ) -> Result<BlockFlow, Fault> {
        let fail = |fault: Fault| Fault {
            why: format!("Line {line}: {} Steps completed: {completed}.", fault.why),
            skippable: fault.skippable,
        };
        match action {
            Action::ForEach(name, list_name, body) => {
                let source = self
                    .values
                    .get(list_name)
                    .expect("checked loop source")
                    .clone();
                enum VisitFlow {
                    Break,
                    Return(Value),
                    Fault(Fault),
                }
                let visit = |item: &ListElement| {
                    self.set_value(name, value_from_list_element(item.clone()))
                        .map_err(|why| VisitFlow::Fault(why.into()))?;
                    match self.block(body).map_err(VisitFlow::Fault)? {
                        BlockFlow::Normal | BlockFlow::Continue => Ok(()),
                        BlockFlow::Break => Err(VisitFlow::Break),
                        BlockFlow::Return(value) => Err(VisitFlow::Return(value)),
                    }
                };
                let result = match source {
                    Value::List(list) => list.borrow().try_for_each(visit),
                    Value::Fixed(array) => array.borrow().try_for_each(visit),
                    _ => unreachable!("check requires a list or fixed array here"),
                };
                self.values.remove(name);
                match result {
                    Ok(()) => {}
                    Err(IterationError::Budget(error)) => {
                        return Err(fail(error.to_string().into()));
                    }
                    Err(IterationError::Visit(VisitFlow::Break)) => {}
                    Err(IterationError::Visit(VisitFlow::Return(value))) => {
                        return Ok(BlockFlow::Return(value));
                    }
                    Err(IterationError::Visit(VisitFlow::Fault(error))) => return Err(error),
                }
            }
            _ => unreachable!("action dispatcher"),
        }
        Ok(BlockFlow::Normal)
    }

    #[inline(never)]
    fn execute_range(
        &mut self,
        line: &usize,
        action: &Action<'a>,
        completed: usize,
    ) -> Result<BlockFlow, Fault> {
        let fail = |fault: Fault| Fault {
            why: format!("Line {line}: {} Steps completed: {completed}.", fault.why),
            skippable: fault.skippable,
        };
        match action {
            Action::Range(name, start, end, step, direction, body) => {
                let start = start
                    .evaluate(&self.values, self.value_limit, &self.list_budget)
                    .map_err(fail)?;
                let end = end
                    .evaluate(&self.values, self.value_limit, &self.list_budget)
                    .map_err(fail)?;
                let step = step
                    .evaluate(&self.values, self.value_limit, &self.list_budget)
                    .map_err(fail)?;
                let (Value::Number(start), Value::Number(end), Value::Number(step)) =
                    (start, end, step)
                else {
                    unreachable!("check requires whole numbers here");
                };
                let Some(mut current) = start.to_i64() else {
                    return Err(fail(Fault::skippable(
                        "The range start must be a whole number.",
                    )));
                };
                let Some(end) = end.to_i64() else {
                    return Err(fail(Fault::skippable(
                        "The range end must be a whole number.",
                    )));
                };
                let Some(step) = step.to_i64() else {
                    return Err(fail(Fault::skippable(
                        "The range step must be a whole number.",
                    )));
                };
                if step <= 0 {
                    return Err(fail(Fault::skippable(
                        "The range step must be more than zero. Use a positive step.",
                    )));
                }
                loop {
                    let in_range = match direction {
                        RangeDirection::Ascending => current <= end,
                        RangeDirection::Descending => current >= end,
                    };
                    if !in_range {
                        break;
                    }
                    self.set_value(
                        name,
                        Value::Number(
                            Decimal::parse(&current.to_string())
                                .expect("i64 range is valid decimal syntax"),
                        ),
                    )
                    .map_err(|why| fail(why.into()))?;
                    match self.block(body)? {
                        BlockFlow::Normal => {}
                        BlockFlow::Continue => {}
                        BlockFlow::Break => break,
                        flow @ BlockFlow::Return(_) => return Ok(flow),
                    }
                    if current == end {
                        break;
                    }
                    let next = match direction {
                        RangeDirection::Ascending => current.checked_add(step),
                        RangeDirection::Descending => current.checked_sub(step),
                    };
                    let Some(next) = next else {
                        return Err(fail(Fault::skippable(
                            "The range step overflowed the supported number range.",
                        )));
                    };
                    current = next;
                }
                self.values.remove(name);
            }
            _ => unreachable!("action dispatcher"),
        }
        Ok(BlockFlow::Normal)
    }

    #[inline(never)]
    fn execute_try(
        &mut self,
        _line: &usize,
        action: &Action<'a>,
        _completed: usize,
    ) -> Result<BlockFlow, Fault> {
        match action {
            Action::Try(body, handler, _) => match self.block(body) {
                Ok(BlockFlow::Normal) => {}
                Ok(flow @ BlockFlow::Return(_)) => return Ok(flow),
                Ok(flow) => return Ok(flow),
                // Steps that finished before the failure stay done. Only a
                // skippable failure runs the handler, and only once.
                Err(fault) if fault.skippable => {
                    let previous = self.values.insert(
                        "__vilok_error_message",
                        Value::Text(fault.why.clone().into()),
                    );
                    let result = self.block(handler);
                    match previous {
                        Some(value) => {
                            self.values.insert("__vilok_error_message", value);
                        }
                        None => {
                            self.values.remove("__vilok_error_message");
                        }
                    }
                    let flow = result?;
                    if flow != BlockFlow::Normal {
                        return Ok(flow);
                    }
                }
                Err(fault) => return Err(fault),
            },
            _ => unreachable!("action dispatcher"),
        }
        Ok(BlockFlow::Normal)
    }

    #[inline(never)]
    fn execute_procedure(
        &mut self,
        line: &usize,
        action: &Action<'a>,
        completed: usize,
    ) -> Result<BlockFlow, Fault> {
        let fail = |fault: Fault| Fault {
            why: format!("Line {line}: {} Steps completed: {completed}.", fault.why),
            skippable: fault.skippable,
        };
        match action {
            Action::ProcedureCall(procedure_name, arguments) => {
                let procedure = self
                    .procedures
                    .iter()
                    .find(|procedure| procedure.name == *procedure_name)
                    .expect("checked procedure calls have a definition");
                if self.task_depth >= MAX_TASK_CALL_DEPTH {
                    return Err(fail("This run reached its task call-depth limit.".into()));
                }
                let mut argument_values = Vec::new();
                for argument in arguments {
                    argument_values.push(
                        argument
                            .evaluate(&self.values, self.value_limit, &self.list_budget)
                            .map_err(fail)?,
                    );
                }
                if argument_values.len() != procedure.parameters.len() {
                    return Err(fail(
                        "This task procedure has the wrong number of inputs.".into(),
                    ));
                }
                let mut frame = HashMap::new();
                for (parameter, value) in procedure.parameters.iter().zip(argument_values) {
                    if value.kind() != parameter.kind {
                        return Err(fail(Fault::from(format!(
                            "Input '{}' for task '{}' has the wrong kind.",
                            parameter.name, procedure.name
                        ))));
                    }
                    frame.insert(
                        parameter.name,
                        private_value(&value, &self.list_budget).map_err(fail)?,
                    );
                }
                let caller_values = std::mem::replace(&mut self.values, frame);
                let caller_constants = std::mem::take(&mut self.constants);
                let caller_task_frame = self.task_frame;
                self.task_depth += 1;
                self.task_frame = true;
                let result = self.block(&procedure.body);
                self.task_depth -= 1;
                self.task_frame = caller_task_frame;
                self.values = caller_values;
                self.constants = caller_constants;
                result.map_err(|fault| fault.in_call("Procedure", procedure.name))?;
            }
            _ => unreachable!("action dispatcher"),
        }
        Ok(BlockFlow::Normal)
    }

    #[inline(never)]
    fn execute_task_assign(
        &mut self,
        line: &usize,
        action: &Action<'a>,
        completed: usize,
    ) -> Result<BlockFlow, Fault> {
        let fail = |fault: Fault| Fault {
            why: format!("Line {line}: {} Steps completed: {completed}.", fault.why),
            skippable: fault.skippable,
        };
        match action {
            Action::TaskAssign(name, task_name, arguments) => {
                let task = self
                    .tasks
                    .iter()
                    .find(|task| task.name == *task_name)
                    .expect("checked task calls have a definition");
                if self.task_depth >= MAX_TASK_CALL_DEPTH {
                    return Err(fail("This run reached its task call-depth limit.".into()));
                }
                let mut argument_values = Vec::new();
                argument_values
                    .try_reserve_exact(arguments.len())
                    .map_err(|_| fail("Not enough memory to prepare these task inputs.".into()))?;
                for argument in arguments {
                    argument_values.push(
                        argument
                            .evaluate(&self.values, self.value_limit, &self.list_budget)
                            .map_err(fail)?,
                    );
                }
                if argument_values.len() != task.parameters.len() {
                    return Err(fail(
                        "This task call has the wrong number of inputs.".into(),
                    ));
                }
                for (parameter, value) in task.parameters.iter().zip(&argument_values) {
                    if value.kind() != parameter.kind {
                        return Err(fail(Fault::from(format!(
                            "Input '{}' for task '{}' has the wrong kind.",
                            parameter.name, task.name
                        ))));
                    }
                }
                let mut frame = HashMap::new();
                frame
                    .try_reserve(task.parameters.len())
                    .map_err(|_| fail("Not enough memory to start this task.".into()))?;
                for (parameter, value) in task.parameters.iter().zip(argument_values) {
                    frame.insert(
                        parameter.name,
                        private_value(&value, &self.list_budget).map_err(fail)?,
                    );
                }

                let caller_values = std::mem::replace(&mut self.values, frame);
                let caller_constants = std::mem::take(&mut self.constants);
                let caller_task_frame = self.task_frame;
                self.task_depth += 1;
                self.task_frame = true;
                let result = self.block(&task.body).and_then(|flow| {
                    if matches!(flow, BlockFlow::Break | BlockFlow::Continue) {
                        return Err(Fault::from(
                            "A task cannot leave through break or continue.",
                        ));
                    }
                    if let BlockFlow::Return(value) = flow {
                        return Ok(value);
                    }
                    Err(Fault::from(
                        "A checked returning task finished without giving back a value.",
                    ))
                });
                self.task_depth -= 1;
                self.task_frame = caller_task_frame;
                self.values = caller_values;
                self.constants = caller_constants;
                let value = result.map_err(|fault| fault.in_call("Task", task.name))?;
                if value.kind() != task.return_kind {
                    return Err(fail(
                        format!("Task '{}' returned a value of the wrong kind.", task.name).into(),
                    ));
                }
                self.set_value(name, value)
                    .map_err(|why| fail(why.into()))?;
            }
            _ => unreachable!("action dispatcher"),
        }
        Ok(BlockFlow::Normal)
    }

    #[inline(never)]
    fn execute_list_task(
        &mut self,
        line: &usize,
        action: &Action<'a>,
        completed: usize,
    ) -> Result<BlockFlow, Fault> {
        let fail = |fault: Fault| Fault {
            why: format!("Line {line}: {} Steps completed: {completed}.", fault.why),
            skippable: fault.skippable,
        };
        match action {
            Action::ListMap(name, list_name, task_name) => {
                let elements = snapshot_list(&self.values, list_name).map_err(fail)?;
                let task = self
                    .tasks
                    .iter()
                    .find(|task| task.name == *task_name)
                    .expect("checked task calls have a definition");
                if task.parameters.len() != 1 {
                    return Err(fail("A list mapping task needs exactly one input.".into()));
                }
                let mut mapped = Vec::new();
                mapped
                    .try_reserve_exact(elements.len())
                    .map_err(|_| fail("Not enough memory to map this list.".into()))?;
                for element in elements {
                    let value = value_from_list_element(element);
                    let mapped_value = self.call_task(task_name, vec![value]).map_err(fail)?;
                    let element = list_element(mapped_value).map_err(|why| fail(why.into()))?;
                    mapped.push(element);
                }
                let value = derived_list(
                    mapped,
                    list_element_kind(&self.values, list_name),
                    &self.list_budget,
                )
                .map_err(fail)?;
                self.set_value(name, value)
                    .map_err(|why| fail(why.into()))?;
            }
            Action::ListFilter(name, list_name, task_name) => {
                let elements = snapshot_list(&self.values, list_name).map_err(fail)?;
                let task = self
                    .tasks
                    .iter()
                    .find(|task| task.name == *task_name)
                    .expect("checked task calls have a definition");
                if task.parameters.len() != 1 {
                    return Err(fail(
                        "A list filtering task needs exactly one input.".into(),
                    ));
                }
                if task.return_kind != Kind::Boolean {
                    return Err(fail("A list filtering task must return yes or no.".into()));
                }
                let mut selected = Vec::new();
                selected
                    .try_reserve_exact(elements.len())
                    .map_err(|_| fail("Not enough memory to filter this list.".into()))?;
                for element in elements {
                    let value = value_from_list_element(element.clone());
                    let result = self.call_task(task_name, vec![value]).map_err(fail)?;
                    if matches!(result, Value::Boolean(true)) {
                        selected.push(element);
                    }
                }
                let value = derived_list(
                    selected,
                    list_element_kind(&self.values, list_name),
                    &self.list_budget,
                )
                .map_err(fail)?;
                self.set_value(name, value)
                    .map_err(|why| fail(why.into()))?;
            }
            _ => unreachable!("action dispatcher"),
        }
        Ok(BlockFlow::Normal)
    }

    #[inline(never)]
    fn execute_plain(
        &mut self,
        line: &usize,
        action: &Action<'a>,
        completed: usize,
    ) -> Result<BlockFlow, Fault> {
        let fail = |fault: Fault| Fault {
            why: format!("Line {line}: {} Steps completed: {completed}.", fault.why),
            skippable: fault.skippable,
        };
        match action {
            Action::TableCreate(name, columns) => {
                self.prepare_value(name).map_err(|why| fail(why.into()))?;
                let table = table::Table::new(columns, &self.list_budget.lists).map_err(fail)?;
                self.values
                    .insert(name, Value::Table(Rc::new(RefCell::new(table))));
            }
            Action::TableAdd(name, expressions) => {
                let mut values = Vec::new();
                values
                    .try_reserve_exact(expressions.len())
                    .map_err(|_| fail("Could not reserve row values.".into()))?;
                for expression in expressions {
                    values.push(
                        expression
                            .evaluate(&self.values, self.value_limit, &self.list_budget)
                            .map_err(fail)?,
                    );
                }
                table::lookup(&self.values, name)
                    .map_err(fail)?
                    .borrow_mut()
                    .add(values, &self.list_budget.lists)
                    .map_err(fail)?;
            }
            Action::TableUpdate(name, column, parts) => {
                let (row, expression) = parts.as_ref();
                let row = row.number(&self.values);
                let value = expression
                    .evaluate(&self.values, self.value_limit, &self.list_budget)
                    .map_err(fail)?;
                table::lookup(&self.values, name)
                    .map_err(fail)?
                    .borrow_mut()
                    .update(row, column, value, &self.list_budget.lists)
                    .map_err(fail)?;
            }
            Action::TableRemove(name, row) => {
                table::lookup(&self.values, name)
                    .map_err(fail)?
                    .borrow_mut()
                    .remove(row.number(&self.values), &self.list_budget.lists)
                    .map_err(fail)?;
            }
            Action::TupleUnpack(name, targets) => {
                let tuple = Rc::clone(tuple::lookup(&self.values, name).map_err(fail)?);
                if targets.len() != tuple.fields.len() {
                    return Err(fail(
                        "Tuple unpacking needs one target for each position.".into(),
                    ));
                }
                for (index, (target, field)) in targets.iter().zip(&tuple.fields).enumerate() {
                    self.reject_constant(target)
                        .map_err(|why| fail(why.into()))?;
                    if targets[..index].contains(target)
                        || self.values.get(target).map(Value::kind) != Some(field.kind())
                    {
                        return Err(fail(
                            "Tuple targets must be distinct existing values of matching kinds."
                                .into(),
                        ));
                    }
                }
                self.list_budget
                    .lists
                    .charge_steps(tuple.work())
                    .map_err(|e| fail(e.to_string().into()))?;
                // All slots exist and are checked; replacement requires no allocation.
                for (target, field) in targets.iter().zip(&tuple.fields) {
                    *self.values.get_mut(target).expect("preflighted target") = field.clone();
                }
            }
            Action::SetCreate(name, kind) => {
                self.set_value(
                    name,
                    Value::Set(Rc::new(RefCell::new(set::OrderedSet::new(*kind)))),
                )
                .map_err(|why| fail(why.into()))?;
            }
            Action::SetAdd(name, expression) | Action::SetRemove(name, expression) => {
                let value = expression
                    .evaluate(&self.values, self.value_limit, &self.list_budget)
                    .map_err(fail)?;
                let mut set = set::lookup(&self.values, name).map_err(fail)?.borrow_mut();
                if matches!(action, Action::SetAdd(..)) {
                    set.add(value, &self.list_budget.lists).map_err(fail)?;
                } else {
                    set.remove(value, &self.list_budget.lists).map_err(fail)?;
                }
            }
            Action::DictionaryCreate(name, kind) => {
                self.set_value(
                    name,
                    Value::Dictionary(Rc::new(RefCell::new(dictionary::Dictionary::new(*kind)))),
                )
                .map_err(|why| fail(why.into()))?;
            }
            Action::DictionarySet(name, key, expression) => {
                let key = key.get(&self.values);
                let value = expression
                    .evaluate(&self.values, self.value_limit, &self.list_budget)
                    .map_err(fail)?;
                dictionary::lookup(&self.values, name)
                    .map_err(fail)?
                    .borrow_mut()
                    .set(key, value, &self.list_budget.lists)
                    .map_err(fail)?;
            }
            Action::DictionaryGet(target, name, key) => {
                self.prepare_value(target).map_err(|why| fail(why.into()))?;
                let key = key.get(&self.values);
                let value = dictionary::lookup(&self.values, name)
                    .map_err(fail)?
                    .borrow()
                    .get(key, &self.list_budget.lists)
                    .map_err(fail)?;
                self.values.insert(target, value);
            }
            Action::DictionaryRemove(name, key) => {
                let key = key.get(&self.values);
                dictionary::lookup(&self.values, name)
                    .map_err(fail)?
                    .borrow_mut()
                    .remove(key, &self.list_budget.lists)
                    .map_err(fail)?;
            }
            Action::DictionaryKeys(target, name) => {
                self.prepare_value(target).map_err(|why| fail(why.into()))?;
                let keys = dictionary::lookup(&self.values, name)
                    .map_err(fail)?
                    .borrow()
                    .keys(&self.list_budget.lists)
                    .map_err(fail)?;
                self.values
                    .insert(target, Value::List(Rc::new(RefCell::new(keys))));
            }
            Action::DictionaryCount(target, name) => {
                let count = dictionary::lookup(&self.values, name)
                    .map_err(fail)?
                    .borrow()
                    .len();
                self.set_value(target, Value::Number(Decimal::from(count as i64)))
                    .map_err(|why| fail(why.into()))?;
            }
            Action::QueueCreate(name, shape) => {
                self.set_value(
                    name,
                    Value::Queue(Rc::new(RefCell::new(queue::Queue::new(*shape)))),
                )
                .map_err(|why| fail(why.into()))?;
            }
            Action::QueueEnqueue(name, value, priority) => {
                let value = value.get(&self.values);
                let priority = priority.as_ref().map(|t| t.number(&self.values));
                queue::lookup(&self.values, name)
                    .map_err(fail)?
                    .borrow_mut()
                    .enqueue(value, priority, &self.list_budget.lists)
                    .map_err(fail)?;
            }
            Action::QueueDequeue(target, name) => {
                // Reserve target capacity before mutating queue order or contents.
                self.prepare_value(target).map_err(|why| fail(why.into()))?;
                let result = queue::lookup(&self.values, name)
                    .map_err(fail)?
                    .borrow_mut()
                    .dequeue(&self.list_budget.lists)
                    .map_err(fail)?;
                self.values.insert(target, result);
            }

            Action::Keep(name, expression) => {
                let value = expression
                    .evaluate(&self.values, self.value_limit, &self.list_budget)
                    .map_err(fail)?;
                self.set_value(name, value.clone())
                    .map_err(|why| fail(why.into()))?;
                self.constants.insert(name);
            }
            Action::Set(name, expression) => {
                let value = expression
                    .evaluate(&self.values, self.value_limit, &self.list_budget)
                    .map_err(fail)?;
                self.set_value(name, value)
                    .map_err(|why| fail(why.into()))?;
            }
            Action::RecordCreate(name, entries) => {
                let mut specs = Vec::new();
                let mut fields = Vec::new();
                specs
                    .try_reserve_exact(entries.len())
                    .map_err(|_| fail("Not enough memory to create this record.".into()))?;
                fields
                    .try_reserve_exact(entries.len())
                    .map_err(|_| fail("Not enough memory to create this record.".into()))?;
                for entry in entries {
                    let value = entry
                        .expression
                        .evaluate(&self.values, self.value_limit, &self.list_budget)
                        .map_err(fail)?;
                    let value = record_value(value).map_err(|why| fail(why.into()))?;
                    specs.push(FieldSpec::new(entry.name, value.kind()));
                    fields.push(
                        Record::field(entry.name, value)
                            .map_err(|error| fail(error.to_string().into()))?,
                    );
                }
                let schema =
                    RecordSchema::new(&specs).map_err(|error| fail(error.to_string().into()))?;
                let record = Record::build_fixed(
                    schema,
                    &fields,
                    RecordLimits::default(),
                    &self.record_budget,
                )
                .map_err(|error| fail(error.to_string().into()))?;
                self.set_value(name, Value::Record(Rc::new(RefCell::new(record))))
                    .map_err(|why| fail(why.into()))?;
            }
            Action::RecordSet(name, field, expression) => {
                self.reject_constant(name).map_err(|why| fail(why.into()))?;
                let value = expression
                    .evaluate(&self.values, self.value_limit, &self.list_budget)
                    .map_err(fail)?;
                let value = record_value(value).map_err(|why| fail(why.into()))?;
                record_value_mut(&mut self.values, name)
                    .borrow_mut()
                    .set_field(field, value)
                    .map_err(|error| fail(error.to_string().into()))?;
            }
            Action::RecordClear(name) => {
                self.reject_constant(name).map_err(|why| fail(why.into()))?;
                record_value_mut(&mut self.values, name)
                    .borrow_mut()
                    .clear();
            }
            Action::RecordCopy(name, source_name) => {
                self.reject_constant(name).map_err(|why| fail(why.into()))?;
                let source = self
                    .values
                    .get(source_name)
                    .cloned()
                    .ok_or_else(|| fail("The source record could not be found.".into()))?;
                let Value::Record(record) = source else {
                    return Err(fail("The source must be a record.".into()));
                };
                let record = record.borrow();
                let fields = record
                    .snapshot()
                    .map_err(|error| fail(error.to_string().into()))?;
                let copied = match record.schema() {
                    Some(schema) => Record::build_fixed(
                        schema.clone(),
                        &fields,
                        RecordLimits::default(),
                        &self.record_budget,
                    ),
                    None => Record::build_flexible(
                        &fields,
                        RecordLimits::default(),
                        &self.record_budget,
                    ),
                }
                .map_err(|error| fail(error.to_string().into()))?;
                self.set_value(name, Value::Record(Rc::new(RefCell::new(copied))))
                    .map_err(|why| fail(why.into()))?;
            }
            Action::Show(expression) => {
                let value = expression
                    .evaluate(&self.values, self.value_limit, &self.list_budget)
                    .map_err(fail)?;
                let text = value
                    .as_text(self.value_limit, &self.list_budget)
                    .map_err(|why| fail(why.into()))?;
                let wrote = writeln!(self.output, "{text}");
                if wrote.is_err() {
                    let why = self.write_error();
                    return Err(fail(why.into()));
                }
            }
            Action::Fail(expression) => {
                let value = expression
                    .evaluate(&self.values, self.value_limit, &self.list_budget)
                    .map_err(fail)?;
                let message = value
                    .as_text(self.value_limit, &self.list_budget)
                    .map_err(|why| fail(why.into()))?;
                if message.trim().is_empty() {
                    return Err(fail(Fault::skippable(
                        "Add an error message after 'fail with'.",
                    )));
                }
                return Err(fail(Fault::skippable(message)));
            }
            Action::Ask(name, kind) => {
                self.reject_constant(name).map_err(|why| fail(why.into()))?;
                let answer = self.ask(name, *kind).map_err(|why| fail(why.into()))?;
                self.set_value(name, answer)
                    .map_err(|why| fail(why.into()))?;
            }
            Action::ListAdd(name, expression) => {
                self.reject_constant(name).map_err(|why| fail(why.into()))?;
                let value = expression
                    .evaluate(&self.values, self.value_limit, &self.list_budget)
                    .map_err(fail)?;
                let element = list_element(value).map_err(|why| fail(why.into()))?;
                list_value_mut(&mut self.values, name)
                    .borrow_mut()
                    .add(element)
                    .map_err(|error| fail(error.to_string().into()))?;
            }
            Action::ListInsert(name, index, expression) => {
                self.reject_constant(name).map_err(|why| fail(why.into()))?;
                let index = match index.get(&self.values) {
                    Value::Number(number) => number.to_i64(),
                    _ => None,
                }
                .ok_or_else(|| {
                    fail(Fault::skippable(
                        "Use a positive whole number for an item position.",
                    ))
                })?;
                if index <= 0 {
                    return Err(fail(Fault::skippable(
                        "Use a positive whole number for an item position.",
                    )));
                }
                let value = expression
                    .evaluate(&self.values, self.value_limit, &self.list_budget)
                    .map_err(fail)?;
                let element = list_element(value).map_err(|why| fail(why.into()))?;
                let zero_index = usize::try_from(index - 1).map_err(|_| {
                    fail(Fault::skippable(
                        "Use a positive whole number for an item position.",
                    ))
                })?;
                list_value_mut(&mut self.values, name)
                    .borrow_mut()
                    .insert(zero_index, element)
                    .map_err(|error| fail(error.to_string().into()))?;
            }
            Action::FixedReplace(name, position, expr) => {
                self.reject_constant(name).map_err(|why| fail(why.into()))?;
                let fixed = fixed::lookup(&self.values, name).map_err(fail)?;
                let offset = fixed
                    .borrow()
                    .offset(position, &self.values)
                    .map_err(fail)?;
                let value = expr
                    .evaluate(&self.values, self.value_limit, &self.list_budget)
                    .map_err(fail)?;
                fixed
                    .borrow_mut()
                    .replace(offset, value, &self.list_budget.lists)
                    .map_err(fail)?;
            }
            Action::ListClear(name) => {
                self.reject_constant(name).map_err(|why| fail(why.into()))?;
                list_value_mut(&mut self.values, name).borrow_mut().clear();
            }
            Action::ListRemove(name, index) => {
                self.reject_constant(name).map_err(|why| fail(why.into()))?;
                let index = list_index(index.number(&self.values))
                    .map_err(|why| fail(Fault::skippable(why)))?;
                let mut list = list_value_mut(&mut self.values, name).borrow_mut();
                let index = checked_list_index(index, list.len())
                    .map_err(|why| fail(Fault::skippable(why)))?;
                list.remove_at(index)
                    .map_err(|error| fail(error.to_string().into()))?;
            }
            Action::ListReplace(name, index, expression) => {
                self.reject_constant(name).map_err(|why| fail(why.into()))?;
                let index = list_index(index.number(&self.values))
                    .map_err(|why| fail(Fault::skippable(why)))?;
                let list = list_value_mut(&mut self.values, name).borrow();
                let index = checked_list_index(index, list.len())
                    .map_err(|why| fail(Fault::skippable(why)))?;
                drop(list);
                let value = expression
                    .evaluate(&self.values, self.value_limit, &self.list_budget)
                    .map_err(fail)?;
                let element = list_element(value).map_err(|why| fail(why.into()))?;
                list_value_mut(&mut self.values, name)
                    .borrow_mut()
                    .replace_at(index, element)
                    .map_err(|error| fail(error.to_string().into()))?;
            }
            Action::Break => return Ok(BlockFlow::Break),
            Action::Continue => return Ok(BlockFlow::Continue),
            Action::GiveBack(expression) => {
                let value = expression
                    .evaluate(&self.values, self.value_limit, &self.list_budget)
                    .map_err(fail)?;
                return Ok(BlockFlow::Return(value));
            }
            Action::TextReplace(name, old, new) => {
                self.reject_constant(name).map_err(|why| fail(why.into()))?;
                let old = old
                    .text(&self.values, self.value_limit, &self.list_budget)
                    .map_err(fail)?;
                let new = new
                    .text(&self.values, self.value_limit, &self.list_budget)
                    .map_err(fail)?;
                let Some(Value::Text(current)) = self.values.get(name) else {
                    unreachable!("check requires text here")
                };
                let changed = replace_every(current, &old, &new, self.value_limit).map_err(fail)?;
                self.set_value(name, Value::Text(changed.into()))
                    .map_err(|why| fail(why.into()))?;
            }
            _ => unreachable!("action dispatcher"),
        }
        Ok(BlockFlow::Normal)
    }

    fn block(&mut self, program: &Program<'a>) -> Result<BlockFlow, Fault> {
        for Step { line, action } in &program.steps {
            let completed = self.completed;
            self.count(*line)?;
            let execute: ActionExecutor<'a, '_> = match action {
                Action::If(..) => Self::execute_choice,
                Action::Repeat(..) | Action::RepeatWhile(..) | Action::RepeatUntil(..) => {
                    Self::execute_repeat
                }
                Action::ForEach(..) => Self::execute_for,
                Action::Range(..) => Self::execute_range,
                Action::Try(..) => Self::execute_try,
                Action::ProcedureCall(..) => Self::execute_procedure,
                Action::TaskAssign(..) => Self::execute_task_assign,
                Action::ListMap(..) | Action::ListFilter(..) => Self::execute_list_task,
                _ => Self::execute_plain,
            };
            let flow = execute(self, line, action, completed)?;
            if flow != BlockFlow::Normal {
                return Ok(flow);
            }
            self.completed += 1;
        }
        Ok(BlockFlow::Normal)
    }
}

/// Checks a program with the default host budgets.
pub fn check(source: &str) -> Result<Program<'_>, String> {
    check_with_budgets(source, &Budgets::default())
}

/// Checks a program with explicit host budgets.
///
/// The length check runs before parsing, so an oversized source never runs.
pub fn check_with_budgets<'a>(source: &'a str, budgets: &Budgets) -> Result<Program<'a>, String> {
    budget::validate_source_len(source.len(), budgets)?;
    parser::check_project(source, &[], None)
}

/// Maximum additional task files accepted by the explicit host composition API.
pub const MAX_PROJECT_TASK_FILES: usize = 64;

/// Check one entry program together with task-only sources chosen by the host.
///
/// This is an in-memory composition API, not a file or import capability. No
/// paths are read, no source selects other sources, and the existing task,
/// kind and execution rules still apply once to the combined program. Error
/// line numbers count the entry source followed by each task source in order.
/// The same total source budget applies to all files, including BOMs.
pub fn check_project_with_budgets<'a>(
    source: &'a str,
    task_sources: &[&'a str],
    budgets: &Budgets,
) -> Result<Program<'a>, String> {
    if task_sources.len() > MAX_PROJECT_TASK_FILES {
        return Err(format!(
            "Choose at most {MAX_PROJECT_TASK_FILES} task files. No steps ran."
        ));
    }
    check_total_source(
        std::iter::once(source).chain(task_sources.iter().copied()),
        budgets,
    )?;
    parser::check_project(source, task_sources, None)
}

/// Every file in a project draws on one host source budget.
fn check_total_source<'a>(
    parts: impl Iterator<Item = &'a str>,
    budgets: &Budgets,
) -> Result<(), String> {
    let mut remaining = budgets.source_bytes;
    for part in parts {
        remaining = remaining.checked_sub(part.len()).ok_or_else(|| {
            budget::SourceError::TooLarge {
                limit: budgets.source_bytes,
            }
            .to_string()
        })?;
    }
    Ok(())
}

impl<'a> Program<'a> {
    /// Runs a checked program with the default host budgets.
    pub fn run(&self, input: &mut dyn BufRead, output: &mut dyn Write) -> Result<(), String> {
        self.run_with_budgets(input, output, &Budgets::default())
    }

    /// Runs a checked program with explicit host budgets.
    ///
    /// Counters start fresh on every call. The script cannot change them.
    pub fn run_with_budgets<'io>(
        &self,
        input: &'io mut dyn BufRead,
        output: &'io mut dyn Write,
        budgets: &Budgets,
    ) -> Result<(), String> {
        self.run_with_big_decimal_work(input, output, budgets, BigLimits::default().work)
    }

    /// Runs with a trusted cumulative arithmetic-work quota. Source cannot raise it.
    /// The per-operation digit, scale and work caps remain in effect.
    pub fn run_with_big_decimal_work<'io>(
        &self,
        input: &'io mut dyn BufRead,
        output: &'io mut dyn Write,
        budgets: &Budgets,
        work: usize,
    ) -> Result<(), String> {
        let mut run = Run {
            values: Values::new(),
            constants: std::collections::HashSet::new(),
            tasks: &self.tasks,
            procedures: &self.procedures,
            reader: AnswerReader::new(input, budgets),
            output: LimitedWriter::new(output, budgets.output_bytes),
            value_limit: budgets.value_bytes,
            list_budget: EvalBudget::new(work),
            record_budget: RecordRunBudget::new(),
            started: 0,
            completed: 0,
            task_depth: 0,
            task_frame: false,
        };
        run.block(self).map(|_| ()).map_err(|fault| fault.why)
    }
}

#[cfg(test)]
mod tests;

#[cfg(all(test, feature = "candidate-modules"))]
mod module_tests;

#[cfg(test)]
mod try_tests;

#[cfg(test)]
mod text_tests;
