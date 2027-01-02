//! Read-only completion candidates for an unfinished ViLok statement (#460).
//!
//! Proposal only: not part of `lib.rs`, no new syntax, no I/O, no dependencies.
//! [`complete`] never edits the source; it returns ranked words with the byte
//! range each one would replace. The model, limits and limitations are in
//! `docs/design/contextual-completion.md`.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;

/// A half-open UTF-8 byte range `start..end` in the original source, the unit of #274.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SymbolKind {
    Number,
    Text,
    Boolean,
    NumberList,
    TextList,
}

/// A name that is visible at the cursor, supplied by the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Symbol<'a> {
    pub name: &'a str,
    pub kind: SymbolKind,
    /// A `keep` name or a loop item: readable, never a target.
    pub constant: bool,
}

/// Every ceiling is inclusive: exactly the limit passes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub max_source_bytes: usize,
    pub max_symbols: usize,
    pub max_name_bytes: usize,
    pub max_depth: usize,
    pub max_work: usize,
    /// Extra candidates are dropped and reported, not an error.
    pub max_candidates: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_source_bytes: 64 * 1024,
            max_symbols: 512,
            max_name_bytes: 128,
            max_depth: 32,
            max_work: 100_000,
            max_candidates: 50,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// Past the end, inside a character, or between the CR and LF of a line ending.
    InvalidOffset,
    SourceLimit,
    SymbolLimit,
    NameLimit,
    DepthLimit,
    WorkLimit,
    /// Index of a symbol that is not a ViLok name.
    InvalidSymbol(usize),
    /// Index of the second symbol with the same name.
    DuplicateSymbol(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Context {
    /// The text so far can begin a covered statement.
    Statement,
    /// The text so far cannot be continued.
    Invalid,
    /// A `note` line.
    Comment,
    /// Inside, or touching, quoted text.
    Text,
    /// A form this prototype does not model, so it says nothing about validity.
    Unsupported,
}

/// Something the user types that no candidate can stand for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    NewName,
    Number,
    QuotedText,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CandidateKind {
    Symbol,
    Keyword,
    Operator,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub text: String,
    pub kind: CandidateKind,
    /// The range to replace with `text`.
    pub replace: Span,
    pub explanation: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completion {
    pub context: Context,
    /// Best first: symbols by name, then words in grammar order.
    pub candidates: Vec<Candidate>,
    /// What may be typed here besides the candidates.
    pub accepts: Vec<Input>,
    /// The statement may already end before the word at the cursor.
    pub can_end: bool,
    /// `max_candidates` dropped at least one match.
    pub truncated: bool,
    pub work: usize,
}

/// Words the checker will not accept as names; mirrors `engine/parser.rs`.
const RESERVED: &[&str] = &[
    "set",
    "keep",
    "while",
    "to",
    "is",
    "show",
    "ask",
    "for",
    "text",
    "number",
    "as",
    "if",
    "otherwise",
    "end",
    "repeat",
    "times",
    "not",
    "more",
    "less",
    "than",
    "at",
    "least",
    "most",
    "yes",
    "no",
    "and",
    "or",
    "with",
    "note",
    "round",
    "places",
    "add",
    "remove",
    "replace",
    "try",
    "fail",
    "break",
    "continue",
    "in",
    "from",
    "down",
    "by",
    "each",
    "contains",
    "starts",
    "ends",
    "uppercase",
    "lowercase",
    "trimmed",
    "every",
    "split",
    "spaces",
    "joined",
    "letter",
    "letters",
    "through",
];

fn is_name(name: &str) -> bool {
    !RESERVED.contains(&name)
        && name
            .split('_')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_lowercase()))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Block {
    If { otherwise: bool },
    Try { otherwise: bool },
    Repeat,
    For,
    Count,
    Task,
    Record,
    Table,
}

impl Block {
    fn closer(self) -> &'static str {
        match self {
            Self::If { .. } => "if",
            Self::Try { .. } => "try",
            Self::Repeat => "repeat",
            Self::For => "for",
            Self::Count => "count",
            Self::Task => "task",
            Self::Record => "record",
            Self::Table => "table",
        }
    }
}

struct Word<'a> {
    text: &'a str,
    start: usize,
}

impl Word<'_> {
    fn end(&self) -> usize {
        self.start + self.text.len()
    }
}

/// Splits one line into words, quoted texts and the marks `(`, `)` and `,`.
fn words(line: &str, base: usize) -> impl Iterator<Item = Word<'_>> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let rest = line[at..].trim_start();
        let first = rest.chars().next()?;
        let start = line.len() - rest.len();
        let size = match first {
            '"' => rest[1..].find('"').map_or(rest.len(), |end| end + 2),
            '(' | ')' | ',' => 1,
            _ => rest
                .find(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | ',' | '"'))
                .unwrap_or(rest.len()),
        };
        at = start + size;
        Some(Word {
            text: &rest[..size],
            start: base + start,
        })
    })
}

struct Meter {
    work: usize,
    limit: usize,
}

impl Meter {
    fn spend(&mut self) -> Result<(), Error> {
        if self.work >= self.limit {
            return Err(Error::WorkLimit);
        }
        self.work += 1;
        Ok(())
    }
}

type Choice = (&'static str, &'static str);

/// What the grammar allows at the position where the words ran out.
#[derive(Default)]
struct Expect<'a> {
    words: Vec<Choice>,
    symbols: Vec<&'a str>,
    accepts: Vec<Input>,
    can_end: bool,
}

enum Stop<'a> {
    Expect(Expect<'a>),
    Invalid,
    Unsupported,
    Limit(Error),
}

type Step<'a, T> = Result<T, Stop<'a>>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scalar {
    Number,
    Text,
    Boolean,
}

impl Scalar {
    fn symbol(self) -> SymbolKind {
        match self {
            Self::Number => SymbolKind::Number,
            Self::Text => SymbolKind::Text,
            Self::Boolean => SymbolKind::Boolean,
        }
    }

    fn list(self) -> Option<SymbolKind> {
        match self {
            Self::Number => Some(SymbolKind::NumberList),
            Self::Text => Some(SymbolKind::TextList),
            Self::Boolean => None,
        }
    }
}

const NUMBER: &[Scalar] = &[Scalar::Number];
const ANY: &[Scalar] = &[Scalar::Number, Scalar::Text, Scalar::Boolean];
const LISTABLE: &[Scalar] = &[Scalar::Number, Scalar::Text];

fn element(kind: SymbolKind) -> Option<Scalar> {
    match kind {
        SymbolKind::NumberList => Some(Scalar::Number),
        SymbolKind::TextList => Some(Scalar::Text),
        _ => None,
    }
}

/// How a value was written, which decides what may follow it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Value {
    /// A literal or a name.
    Plain(Scalar),
    /// `length`, `item` or `round`.
    Form(Scalar),
}

impl Value {
    fn scalar(self) -> Scalar {
        match self {
            Self::Plain(s) | Self::Form(s) => s,
        }
    }
}

const LENGTH: Choice = (
    "length",
    "count the items in a list or the characters in text",
);
const ITEM: Choice = ("item", "read one item of a list by its position");
const OF: Choice = ("of", "name what to read from");
const TO: Choice = ("to", "give the value or destination next");
const AS: Choice = ("as", "name where the answer or value goes");

struct Reader<'a, 'w> {
    words: &'w [Word<'a>],
    at: usize,
    symbols: &'w BTreeMap<&'a str, Symbol<'a>>,
    blocks: &'w [Block],
    meter: &'w mut Meter,
}

impl<'a> Reader<'a, '_> {
    fn next(&mut self) -> Step<'a, Option<&'a str>> {
        let Some(word) = self.words.get(self.at) else {
            return Ok(None);
        };
        self.meter.spend().map_err(Stop::Limit)?;
        self.at += 1;
        if matches!(word.text, "(" | ")") {
            return Err(Stop::Unsupported);
        }
        Ok(Some(word.text))
    }

    /// The next word must be one of these.
    fn keyword(&mut self, choices: &[Choice]) -> Step<'a, &'static str> {
        match self.next()? {
            None => Err(Stop::Expect(Expect {
                words: choices.to_vec(),
                ..Expect::default()
            })),
            Some(word) => choices
                .iter()
                .find(|(text, _)| *text == word)
                .map(|(text, _)| *text)
                .ok_or(Stop::Invalid),
        }
    }

    /// The statement may end here, or go on with one of these.
    fn optional(&mut self, choices: &[Choice]) -> Step<'a, &'static str> {
        match self.keyword(choices) {
            Err(Stop::Expect(mut expect)) => {
                expect.can_end = true;
                Err(Stop::Expect(expect))
            }
            other => other,
        }
    }

    fn end<T>(&mut self) -> Step<'a, T> {
        match self.optional(&[]) {
            Ok(_) => Err(Stop::Invalid),
            Err(stop) => Err(stop),
        }
    }

    fn named(&self, wanted: impl Fn(&Symbol<'a>) -> bool) -> Vec<&'a str> {
        self.symbols
            .values()
            .filter(|s| wanted(s))
            .map(|s| s.name)
            .collect()
    }

    /// A name of the kind: an existing target, or a new one when `new` is set.
    fn target(
        &mut self,
        wanted: impl Fn(&Symbol<'a>) -> bool,
        new: bool,
    ) -> Step<'a, Option<Symbol<'a>>> {
        match self.next()? {
            None => Err(Stop::Expect(Expect {
                symbols: self.named(|s| !s.constant && wanted(s)),
                accepts: if new { vec![Input::NewName] } else { vec![] },
                ..Expect::default()
            })),
            Some(word) => match self.symbols.get(word) {
                Some(&symbol) if !symbol.constant && wanted(&symbol) => Ok(Some(symbol)),
                Some(_) => Err(Stop::Invalid),
                None if new && is_name(word) => Ok(None),
                None => Err(Stop::Invalid),
            },
        }
    }

    /// One value of any of the kinds. `forms` adds `length` and `item`.
    fn value(&mut self, kinds: &[Scalar], forms: bool) -> Step<'a, Value> {
        let number = kinds.contains(&Scalar::Number);
        let has_list = |r: &Self| {
            r.symbols
                .values()
                .any(|s| element(s.kind).is_some_and(|e| kinds.contains(&e)))
        };
        let Some(word) = self.next()? else {
            let mut expect = Expect {
                symbols: self.named(|s| kinds.iter().any(|k| k.symbol() == s.kind)),
                ..Expect::default()
            };
            if number {
                expect.accepts.push(Input::Number);
            }
            if kinds.contains(&Scalar::Text) {
                expect.accepts.push(Input::QuotedText);
            }
            if kinds.contains(&Scalar::Boolean) {
                expect.words.push(("yes", "the true value"));
                expect.words.push(("no", "the false value"));
            }
            if forms && number {
                expect.words.push(LENGTH);
            }
            if forms && has_list(self) {
                expect.words.push(ITEM);
            }
            return Err(Stop::Expect(expect));
        };
        let scalar = if is_number(word) {
            Value::Plain(Scalar::Number)
        } else if word.len() > 1 && word.starts_with('"') && word.ends_with('"') {
            Value::Plain(Scalar::Text)
        } else if matches!(word, "yes" | "no") {
            Value::Plain(Scalar::Boolean)
        } else if let Some(symbol) = self.symbols.get(word) {
            let kind = ANY.iter().find(|k| k.symbol() == symbol.kind);
            Value::Plain(*kind.ok_or(Stop::Invalid)?)
        } else if forms && number && word == "length" {
            self.keyword(&[OF])?;
            match self.next()? {
                None => {
                    return Err(Stop::Expect(Expect {
                        symbols: self
                            .named(|s| s.kind == SymbolKind::Text || element(s.kind).is_some()),
                        ..Expect::default()
                    }));
                }
                Some(name) => match self.symbols.get(name) {
                    Some(s) if s.kind == SymbolKind::Text || element(s.kind).is_some() => {}
                    _ => return Err(Stop::Invalid),
                },
            }
            Value::Form(Scalar::Number)
        } else if forms && word == "item" && has_list(self) {
            self.whole()?;
            self.keyword(&[OF])?;
            let list = self.list(|e| kinds.contains(&e))?;
            Value::Form(list)
        } else {
            return Err(Stop::Invalid);
        };
        if kinds.contains(&scalar.scalar()) {
            Ok(scalar)
        } else {
            Err(Stop::Invalid)
        }
    }

    /// A number used as a count or position, so a written decimal is refused.
    fn whole(&mut self) -> Step<'a, Value> {
        match self.words.get(self.at) {
            Some(word) if is_number(word.text) && word.text.contains('.') => Err(Stop::Invalid),
            _ => self.value(NUMBER, false),
        }
    }

    /// An existing list whose element kind is wanted; returns that kind.
    fn list(&mut self, wanted: impl Fn(Scalar) -> bool) -> Step<'a, Scalar> {
        let fits = |s: &Symbol<'a>| element(s.kind).is_some_and(&wanted);
        match self.next()? {
            None => Err(Stop::Expect(Expect {
                symbols: self.named(fits),
                ..Expect::default()
            })),
            Some(word) => self
                .symbols
                .get(word)
                .filter(|s| fits(s))
                .and_then(|s| element(s.kind))
                .ok_or(Stop::Invalid),
        }
    }

    fn mutable_list(&mut self, kind: Option<SymbolKind>) -> Step<'a, ()> {
        self.target(
            |s| element(s.kind).is_some() && kind.is_none_or(|k| k == s.kind),
            false,
        )
        .map(|_| ())
    }

    /// The value after `set x to`. `wanted` is `None` for a new name.
    fn assigned(&mut self, wanted: Option<SymbolKind>) -> Step<'a, ()> {
        if let Some(kind) = wanted
            && let Some(item) = element(kind)
        {
            self.keyword(&[("list", "start a new list")])?;
            self.keyword(&[OF])?;
            return self.items(Some(item));
        }
        if self.at == self.words.len() {
            let mut expect = self.expected_value(wanted);
            if wanted.is_none() {
                expect.words.push(("list", "start a new list"));
            }
            if matches!(wanted, None | Some(SymbolKind::Number)) {
                expect
                    .words
                    .push(("round", "round a number to some places"));
            }
            return Err(Stop::Expect(expect));
        }
        match self.words[self.at].text {
            "list" if wanted.is_none() && !self.symbols.contains_key("list") => {
                self.next()?;
                self.keyword(&[OF])?;
                self.items(None)
            }
            "round" if matches!(wanted, None | Some(SymbolKind::Number)) => {
                self.next()?;
                self.value(NUMBER, false)?;
                self.keyword(&[TO])?;
                match self.next()? {
                    None => {
                        return Err(Stop::Expect(Expect {
                            accepts: vec![Input::Number],
                            ..Expect::default()
                        }));
                    }
                    // Decimal places are a written whole number, never a name.
                    Some(places) if places.parse::<u8>().is_ok_and(|n| n <= 18) => {}
                    Some(_) => return Err(Stop::Invalid),
                }
                self.keyword(&[("places", "finish the rounding")])?;
                self.end()
            }
            _ => self.expression(wanted),
        }
    }

    fn expected_value(&mut self, wanted: Option<SymbolKind>) -> Expect<'a> {
        // Only called when no words remain, so `value` just reports the choices.
        match self.value(first_kinds(wanted), true) {
            Err(Stop::Expect(expect)) => expect,
            _ => Expect::default(),
        }
    }

    /// A value, then `with` joins or one kind of arithmetic sign.
    fn expression(&mut self, wanted: Option<SymbolKind>) -> Step<'a, ()> {
        let first = self.value(first_kinds(wanted), true)?;
        let scalar = first.scalar();
        let may_end = wanted.is_none_or(|k| k == scalar.symbol());
        let mut choices = Vec::new();
        if matches!(wanted, None | Some(SymbolKind::Text))
            && scalar != Scalar::Boolean
            && matches!(first, Value::Plain(_))
        {
            choices.push(("with", "join another value into one piece of text"));
        }
        if first == Value::Plain(Scalar::Number)
            && matches!(wanted, None | Some(SymbolKind::Number))
        {
            choices.extend([
                ("+", "add"),
                ("-", "subtract"),
                ("*", "multiply"),
                ("/", "divide"),
            ]);
        }
        let sign = if may_end {
            self.optional(&choices)?
        } else {
            self.keyword(&choices)?
        };
        // Mixed signs need brackets, so only the first sign may repeat.
        let again: Vec<Choice> = choices.into_iter().filter(|c| c.0 == sign).collect();
        let operands: &[Scalar] = if sign == "with" { LISTABLE } else { NUMBER };
        loop {
            self.value(operands, false)?;
            self.optional(&again)?;
        }
    }

    /// Comma separated items of a list literal, all one kind.
    fn items(&mut self, kind: Option<Scalar>) -> Step<'a, ()> {
        let only = |k| match k {
            Scalar::Number => NUMBER,
            _ => &[Scalar::Text],
        };
        let first = self.value(kind.map_or(LISTABLE, only), false)?.scalar();
        loop {
            self.optional(&[(",", "add another item of the same kind")])?;
            self.value(only(first), false)?;
        }
    }

    fn condition(&mut self) -> Step<'a, ()> {
        let mut joiner = None;
        loop {
            let left = self.value(ANY, true)?.scalar();
            let mut tests = vec![("is", "compare two values")];
            if left == Scalar::Text {
                tests.extend([
                    ("contains", "check for text inside text"),
                    ("starts", "check how text begins"),
                    ("ends", "check how text ends"),
                ]);
            }
            let same: &[Scalar] = match left {
                Scalar::Number => NUMBER,
                Scalar::Text => &[Scalar::Text],
                Scalar::Boolean => &[Scalar::Boolean],
            };
            match self.keyword(&tests)? {
                "is" => self.after_is(left, same)?,
                "contains" => {
                    self.value(same, false)?;
                }
                _ => {
                    self.keyword(&[("with", "give the text to look for")])?;
                    self.value(same, false)?;
                }
            }
            let joins = [
                ("and", "require another check too"),
                ("or", "accept another check instead"),
            ];
            let allowed: Vec<Choice> = joins
                .into_iter()
                .filter(|c| joiner.is_none_or(|j| j == c.0))
                .collect();
            joiner = Some(self.optional(&allowed)?);
        }
    }

    fn after_is(&mut self, left: Scalar, same: &[Scalar]) -> Step<'a, ()> {
        let mut words = vec![("not", "check that the values differ")];
        if left == Scalar::Number {
            words.extend([
                ("more", "check for a bigger number"),
                ("less", "check for a smaller number"),
                ("at", "include the limit itself"),
            ]);
        }
        let Some(next) = self.words.get(self.at).map(|w| w.text) else {
            let Err(Stop::Expect(mut expect)) = self.value(same, false) else {
                return Err(Stop::Invalid);
            };
            expect.words.extend(words);
            return Err(Stop::Expect(expect));
        };
        if words.iter().any(|w| w.0 == next) {
            match self.keyword(&words)? {
                "more" | "less" => {
                    self.keyword(&[("than", "give the number to compare with")])?;
                }
                "at" => {
                    self.keyword(&[
                        ("least", "this big or bigger"),
                        ("most", "this big or less"),
                    ])?;
                }
                _ => {}
            }
        }
        self.value(same, false).map(|_| ())
    }

    fn statement(&mut self) -> Step<'a, ()> {
        let in_loop = self
            .blocks
            .iter()
            .rev()
            .take_while(|b| **b != Block::Task)
            .any(|b| matches!(b, Block::Repeat | Block::For | Block::Count));
        let mut start = vec![
            ("set", "store a value under a name"),
            ("show", "display a value"),
            ("ask", "read an answer"),
            ("keep", "store a value that cannot change"),
            ("add", "put an item at the end of a list"),
            ("remove", "take an item out of a list"),
            ("replace", "change an item of a list"),
            ("if", "run steps only when a check passes"),
            ("repeat", "run steps more than once"),
            ("for", "visit each item of a list"),
            ("try", "handle a step that can fail"),
            ("note", "write a comment"),
        ];
        if in_loop {
            start.push(("break", "leave the nearest loop"));
            start.push(("continue", "skip to the next round"));
        }
        let top = self.blocks.last().copied();
        if matches!(
            top,
            Some(Block::If { otherwise: false } | Block::Try { otherwise: false })
        ) {
            start.push(("otherwise", "give the steps for the other path"));
        }
        if top.is_some() {
            start.push(("end", "close the innermost block"));
        }
        match self.keyword(&start)? {
            "set" => match self.target(|_| true, true)? {
                Some(symbol) => {
                    self.keyword(&[TO])?;
                    self.assigned(Some(symbol.kind))
                }
                None => self.new_value(),
            },
            "keep" => match self.target(|_| false, true)? {
                Some(_) => Err(Stop::Invalid),
                None => self.new_value(),
            },
            "show" => self.shown(),
            "ask" => {
                self.keyword(&[("for", "say what to ask for")])?;
                let kind = match self.keyword(&[
                    ("text", "read any text"),
                    ("a", "read a number, written `a number`"),
                ])? {
                    "text" => SymbolKind::Text,
                    _ => {
                        self.keyword(&[("number", "read a number")])?;
                        SymbolKind::Number
                    }
                };
                self.keyword(&[AS])?;
                self.target(|s| s.kind == kind, true)?;
                self.end()
            }
            "add" => {
                let item = self.value(LISTABLE, false)?.scalar();
                self.keyword(&[TO])?;
                self.mutable_list(item.list())?;
                self.end()
            }
            "remove" => {
                self.keyword(&[("item", "say which position")])?;
                self.whole()?;
                self.keyword(&[("from", "name the list")])?;
                self.mutable_list(None)?;
                self.end()
            }
            "replace" => {
                self.keyword(&[("item", "say which position")])?;
                self.whole()?;
                self.keyword(&[OF])?;
                let list = self.target(|s| element(s.kind).is_some(), false)?;
                let item = list.and_then(|s| element(s.kind)).ok_or(Stop::Invalid)?;
                self.keyword(&[("with", "give the new item")])?;
                self.value(
                    if item == Scalar::Number {
                        NUMBER
                    } else {
                        &[Scalar::Text]
                    },
                    false,
                )?;
                self.end()
            }
            "if" => self.condition(),
            "repeat" => self.repeat(),
            "for" => {
                self.keyword(&[("each", "visit the items one at a time")])?;
                self.fresh_name()?;
                self.keyword(&[("in", "name the list")])?;
                self.list(|_| true)?;
                self.end()
            }
            "otherwise" | "try" | "break" | "continue" => self.end(),
            "end" => {
                let closer = top.ok_or(Stop::Invalid)?.closer();
                self.keyword(&[(closer, "name the block being closed")])?;
                self.end()
            }
            _ => Err(Stop::Invalid),
        }
    }

    fn fresh_name(&mut self) -> Step<'a, ()> {
        match self.target(|_| false, true)? {
            Some(_) => Err(Stop::Invalid),
            None => Ok(()),
        }
    }

    /// After a new name: `to value`, or `as kind to value`.
    fn new_value(&mut self) -> Step<'a, ()> {
        let next = self.keyword(&[TO, ("as", "state the kind of the value")])?;
        if next == "to" {
            return self.assigned(None);
        }
        let kind = match self.keyword(&[("number", "a number"), ("text", "a piece of text")])? {
            "number" => SymbolKind::Number,
            _ => SymbolKind::Text,
        };
        self.keyword(&[TO])?;
        self.expression(Some(kind))
    }

    fn shown(&mut self) -> Step<'a, ()> {
        // A whole list can be shown by name.
        match self.words.get(self.at).map(|w| w.text) {
            None => {
                let mut expect = self.expected_value(None);
                expect
                    .symbols
                    .extend(self.named(|s| element(s.kind).is_some()));
                expect.symbols.sort_unstable();
                Err(Stop::Expect(expect))
            }
            Some(word)
                if self
                    .symbols
                    .get(word)
                    .is_some_and(|s| element(s.kind).is_some()) =>
            {
                self.next()?;
                self.end()
            }
            Some(_) => self.expression(None),
        }
    }

    fn repeat(&mut self) -> Step<'a, ()> {
        let ways = [
            ("each", "count through a range of numbers"),
            ("while", "keep going while a check passes"),
            ("until", "keep going until a check passes"),
        ];
        match self.words.get(self.at).map(|w| w.text) {
            None => {
                let mut expect = self.expected_value(Some(SymbolKind::Number));
                expect.words = ways.to_vec();
                Err(Stop::Expect(expect))
            }
            Some("while" | "until") => {
                self.next()?;
                self.condition()
            }
            Some("each") => {
                self.next()?;
                self.fresh_name()?;
                self.keyword(&[("from", "give the first number")])?;
                self.whole()?;
                if self.keyword(&[TO, ("down", "count downwards")])? == "down" {
                    self.keyword(&[TO])?;
                }
                self.whole()?;
                self.optional(&[("by", "set the step size")])?;
                self.whole()?;
                self.end()
            }
            Some(_) => {
                self.whole()?;
                self.keyword(&[("times", "finish the repeat count")])?;
                self.end()
            }
        }
    }
}

/// Kinds that may come first in a value. Text can start with a number joined by `with`.
fn first_kinds(wanted: Option<SymbolKind>) -> &'static [Scalar] {
    match wanted {
        None => ANY,
        Some(SymbolKind::Number) => NUMBER,
        Some(SymbolKind::Boolean) => &[Scalar::Boolean],
        Some(_) => LISTABLE,
    }
}

fn is_number(word: &str) -> bool {
    let digits = word.strip_prefix('-').unwrap_or(word);
    let (whole, part) = match digits.split_once('.') {
        Some((whole, part)) => (whole, Some(part)),
        None => (digits, None),
    };
    let all_digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    all_digits(whole) && part.is_none_or(all_digits)
}

/// Updates the open blocks for one earlier line. `false` means a mismatched closer.
fn track(line: &str, blocks: &mut Vec<Block>, symbols: &BTreeMap<&str, Symbol<'_>>) -> bool {
    let mut parts = words(line, 0).map(|w| w.text);
    let (first, second) = (parts.next(), parts.next());
    let opened = match first {
        Some("if") => Block::If { otherwise: false },
        Some("try") => Block::Try { otherwise: false },
        Some("repeat") => Block::Repeat,
        Some("for") => Block::For,
        Some("count") => Block::Count,
        Some("task") => Block::Task,
        Some("set") => {
            let rest: Vec<_> = parts.collect();
            match rest.as_slice() {
                ["to", "record"] if !symbols.contains_key("record") => Block::Record,
                ["to", "table"] if !symbols.contains_key("table") => Block::Table,
                _ => return true,
            }
        }
        Some("otherwise") => {
            // `otherwise if` continues the chain and leaves it open.
            return match blocks.last_mut() {
                Some(Block::If { otherwise } | Block::Try { otherwise }) if !*otherwise => {
                    *otherwise = second != Some("if");
                    true
                }
                _ => false,
            };
        }
        Some("end") => {
            return blocks
                .pop()
                .is_some_and(|open| second == Some(open.closer()));
        }
        _ => return true,
    };
    blocks.push(opened);
    true
}

/// Candidates for the word at byte `offset` of `source`.
///
/// Only the current line up to that word, the open blocks of earlier lines and
/// the supplied symbols are considered. Nothing is changed or applied.
pub fn complete(
    source: &str,
    offset: usize,
    symbols: &[Symbol<'_>],
    limits: &Limits,
) -> Result<Completion, Error> {
    if source.len() > limits.max_source_bytes {
        return Err(Error::SourceLimit);
    }
    if !source.is_char_boundary(offset)
        || (source[..offset].ends_with('\r') && source[offset..].starts_with('\n'))
    {
        return Err(Error::InvalidOffset);
    }
    if symbols.len() > limits.max_symbols {
        return Err(Error::SymbolLimit);
    }
    let mut meter = Meter {
        work: 0,
        limit: limits.max_work,
    };
    let mut table = BTreeMap::new();
    for (index, symbol) in symbols.iter().enumerate() {
        meter.spend()?;
        if symbol.name.len() > limits.max_name_bytes {
            return Err(Error::NameLimit);
        }
        if !is_name(symbol.name) {
            return Err(Error::InvalidSymbol(index));
        }
        if table.insert(symbol.name, *symbol).is_some() {
            return Err(Error::DuplicateSymbol(index));
        }
    }

    // A byte order mark is not part of the first line, so an offset there moves past it.
    let bom = source.len() - source.trim_start_matches('\u{feff}').len();
    let offset = offset.max(bom);
    let line_start = source[..offset].rfind('\n').map_or(bom, |at| at + 1);
    let line_end = source[offset..]
        .find('\n')
        .map_or(source.len(), |at| offset + at);
    let line = source[line_start..line_end].trim_end_matches('\r');

    let mut blocks = Vec::new();
    let mut matched = true;
    for earlier in source[bom..line_start].lines() {
        meter.spend()?;
        matched &= track(earlier, &mut blocks, &table);
        if blocks.len() > limits.max_depth {
            return Err(Error::DepthLimit);
        }
    }

    let empty = |context, work| {
        Ok(Completion {
            context,
            candidates: Vec::new(),
            accepts: Vec::new(),
            can_end: false,
            truncated: false,
            work,
        })
    };
    if words(line, 0).next().is_some_and(|w| w.text == "note") {
        return empty(Context::Comment, meter.work);
    }
    let mut before = Vec::new();
    let mut replace = Span {
        start: offset,
        end: offset,
    };
    for word in words(line, line_start) {
        meter.spend()?;
        if word.end() < offset {
            before.push(word);
            continue;
        }
        if word.start > offset {
            break;
        }
        if word.text.starts_with('"') {
            // Just past a closed quote there is no room for another word yet.
            return empty(Context::Text, meter.work);
        }
        if matches!(word.text, "(" | ")" | ",") {
            if word.end() == offset {
                before.push(word);
                continue;
            }
            break;
        }
        replace = Span {
            start: word.start,
            end: word.end(),
        };
        break;
    }
    if !matched {
        return empty(Context::Invalid, meter.work);
    }
    if matches!(blocks.last(), Some(Block::Record | Block::Table)) {
        return empty(Context::Unsupported, meter.work);
    }

    let prefix = &source[replace.start..offset];
    let mut reader = Reader {
        words: &before,
        at: 0,
        symbols: &table,
        blocks: &blocks,
        meter: &mut meter,
    };
    let stop = match reader.statement() {
        Err(stop) => stop,
        Ok(()) => Stop::Invalid,
    };
    let expect = match stop {
        Stop::Expect(expect) => expect,
        Stop::Invalid => return empty(Context::Invalid, meter.work),
        Stop::Unsupported => return empty(Context::Unsupported, meter.work),
        Stop::Limit(error) => return Err(error),
    };

    let symbols = expect.symbols.iter().map(|&name| {
        let explanation = match table[name].kind {
            SymbolKind::Number => "your number",
            SymbolKind::Text => "your text",
            SymbolKind::Boolean => "your yes or no value",
            SymbolKind::NumberList => "your list of numbers",
            SymbolKind::TextList => "your list of text",
        };
        (name, CandidateKind::Symbol, explanation)
    });
    let keywords = expect
        .words
        .iter()
        // A supplied name such as `length` already stands for that word.
        .filter(|(text, _)| !expect.symbols.contains(text))
        .map(|&(text, explanation)| {
            let kind = if matches!(text, "+" | "-" | "*" | "/" | ",") {
                CandidateKind::Operator
            } else {
                CandidateKind::Keyword
            };
            (text, kind, explanation)
        });
    let mut candidates = Vec::new();
    let mut truncated = false;
    for (text, kind, explanation) in symbols.chain(keywords) {
        meter.spend()?;
        // A comma is written against the item before it, not as a word of its own.
        if !text.starts_with(prefix) || text == "," {
            continue;
        }
        if candidates.len() >= limits.max_candidates {
            truncated = true;
            break;
        }
        candidates.push(Candidate {
            text: text.to_string(),
            kind,
            replace,
            explanation,
        });
    }

    let typed = |input: &Input| match input {
        _ if prefix.is_empty() => true,
        Input::NewName => prefix.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'),
        Input::Number => is_number(prefix) || prefix == "-",
        Input::QuotedText => false,
    };
    let fits = expect.accepts.iter().any(typed);
    // A finished word that is itself allowed, such as `7`, also keeps the context open.
    let context = if prefix.is_empty() || fits || !candidates.is_empty() || truncated {
        Context::Statement
    } else {
        Context::Invalid
    };
    Ok(Completion {
        context,
        candidates,
        accepts: expect.accepts,
        can_end: expect.can_end,
        truncated,
        work: meter.work,
    })
}
