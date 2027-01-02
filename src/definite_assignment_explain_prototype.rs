//! Explains whether each read is definitely initialized (#457).
//!
//! Proposal only: not part of `lib.rs`, no new syntax, no I/O, no dependencies.
//! [`analyze`] reads a caller-supplied tree of checked statements and never
//! changes it. It adds explanations; it does not accept anything the checker
//! refuses and does not mark code as dead. The model, limits and limitations
//! are in `docs/design/definite-assignment.md`.

#![forbid(unsafe_code)]

/// A half-open UTF-8 byte range `start..end` in the original source, the unit of #274.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Type {
    Number,
    Text,
    Boolean,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Read {
    pub name: String,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stmt {
    /// Introduces a variable without a value, in the current block.
    Declare {
        name: String,
        ty: Type,
        span: Span,
    },
    /// Evaluates `reads`, then gives the variable a value of type `ty`.
    Assign {
        name: String,
        ty: Type,
        reads: Vec<Read>,
        span: Span,
    },
    /// Any other step that reads values.
    Use {
        reads: Vec<Read>,
        span: Span,
    },
    /// An `otherwise if` chain is a branch nested in `otherwise`.
    Branch {
        reads: Vec<Read>,
        then: Vec<Stmt>,
        otherwise: Vec<Stmt>,
        span: Span,
    },
    /// `repeat N times`, `repeat while`, `for each` and counted ranges.
    /// `reads` are evaluated before the body, which may not run at all.
    While {
        reads: Vec<Read>,
        body: Vec<Stmt>,
        span: Span,
    },
    /// `repeat until`: the body runs, then `reads` are evaluated.
    Until {
        body: Vec<Stmt>,
        reads: Vec<Read>,
        span: Span,
    },
    /// `try` ... `otherwise`. The body may fail before any of its steps.
    Try {
        body: Vec<Stmt>,
        handler: Vec<Stmt>,
        span: Span,
    },
    Break {
        span: Span,
    },
    Continue {
        span: Span,
    },
    /// Leaves the task or stops the run: `give back`, or an uncaught failure.
    Exit {
        reads: Vec<Read>,
        span: Span,
    },
}

/// Every ceiling is inclusive: exactly the limit passes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Statements plus reads.
    pub max_nodes: usize,
    /// Nesting of blocks, never more than [`MAX_DEPTH`].
    pub max_depth: usize,
    /// Nodes plus every variable state copied or joined.
    pub max_work: usize,
}

/// Hard ceiling that keeps recursion bounded whatever the caller asks for.
pub const MAX_DEPTH: usize = 64;

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_nodes: 4_096,
            max_depth: 32,
            max_work: 200_000,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    NodeLimit,
    DepthLimit,
    WorkLimit,
    /// A span with `start > end`.
    InvalidSpan(Span),
    /// An empty name in the statement at this span.
    EmptyName(Span),
    /// A read or assignment of a name that is not in scope.
    Undeclared(Span),
    /// The name is already declared in the same block.
    Redeclared(Span),
    /// An assignment of another type than the declaration's.
    TypeMismatch(Span),
    /// `Break` or `Continue` with no loop around it.
    OutsideLoop(Span),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Every path to the read assigns the variable first.
    Definite,
    /// Some path assigns it and some path does not.
    Possibly,
    /// No path assigns it before the read.
    Uninitialized,
    /// No path reaches the read. Reachability itself is #423's subject.
    NotReached,
}

/// Why a read is not definitely initialized.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    NeverAssigned,
    /// One side of an `if` continues without assigning.
    MissingOnBranch,
    /// The loop body may not run.
    ZeroIterations,
    /// The read can happen on the first round, before the assignment below it.
    FirstIteration,
    /// A `break` or `continue` leaves the loop before the assignment.
    LoopExit,
    /// The `try` body can fail before it assigns.
    HandlerEntry,
    /// The `try` body assigns, but the handler can continue without doing so.
    HandlerPath,
    /// The `try` body can finish without assigning.
    BodyPath,
}

impl Reason {
    pub fn explain(self) -> &'static str {
        match self {
            Self::NeverAssigned => "no earlier step gives it a value",
            Self::MissingOnBranch => "one side of this choice does not give it a value",
            Self::ZeroIterations => "this loop may run zero times",
            Self::FirstIteration => "on the first round the value is not set yet",
            Self::LoopExit => "the loop can be left before the value is set",
            Self::HandlerEntry => "a step in try can fail before the value is set",
            Self::HandlerPath => "the otherwise steps can continue without setting the value",
            Self::BodyPath => "the try steps can finish without setting the value",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadReport {
    pub name: String,
    pub read: Span,
    pub declared: Span,
    pub status: Status,
    /// Set for `Possibly` and `Uninitialized`.
    pub reason: Option<Reason>,
    /// The choice, loop, `try` or second `break` that lets the value be missing.
    pub cause: Option<Span>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// One entry for each read, ordered by read span, then name.
    pub reads: Vec<ReadReport>,
    pub nodes: usize,
    pub work: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Gap {
    reason: Reason,
    cause: Option<Span>,
}

impl Gap {
    /// Only says "not yet here", so a later join knows better where paths differ.
    fn weak(self) -> bool {
        matches!(
            self.reason,
            Reason::NeverAssigned | Reason::FirstIteration | Reason::HandlerEntry
        )
    }
}

const NEVER: Gap = Gap {
    reason: Reason::NeverAssigned,
    cause: None,
};

/// One variable on one set of paths.
#[derive(Clone, Copy)]
struct Var {
    /// `None` when every path has assigned it.
    gap: Option<Gap>,
    possible: bool,
}

const UNSET: Var = Var {
    gap: Some(NEVER),
    possible: false,
};

/// `None` when no path gets here.
type State = Option<Vec<Var>>;

/// A read resolved to its variable.
struct Site {
    id: usize,
    name: String,
    span: Span,
}

enum Node {
    Declare(usize),
    Assign {
        id: usize,
        reads: Vec<Site>,
    },
    Use(Vec<Site>),
    Branch {
        reads: Vec<Site>,
        then: Vec<Node>,
        otherwise: Vec<Node>,
        span: Span,
    },
    Loop {
        before: Vec<Site>,
        body: Vec<Node>,
        after: Vec<Site>,
        /// Variables the body assigns anywhere, sorted.
        assigns: Vec<usize>,
        may_skip: bool,
        span: Span,
    },
    Try {
        body: Vec<Node>,
        handler: Vec<Node>,
        assigns: Vec<usize>,
        span: Span,
    },
    Break(Span),
    Continue(Span),
    Exit(Vec<Site>),
}

struct Meter {
    limits: Limits,
    nodes: usize,
    work: usize,
}

impl Meter {
    fn spend(&mut self, amount: usize) -> Result<(), Error> {
        if amount > self.limits.max_work - self.work {
            return Err(Error::WorkLimit);
        }
        self.work += amount;
        Ok(())
    }

    fn node(&mut self) -> Result<(), Error> {
        if self.nodes >= self.limits.max_nodes {
            return Err(Error::NodeLimit);
        }
        self.nodes += 1;
        self.spend(1)
    }
}

/// First pass: checks the input and gives every declaration its own number, so
/// that a shadowing name is a different variable.
struct Resolver<'a> {
    meter: Meter,
    /// Names in scope, innermost last.
    scope: Vec<(&'a str, usize)>,
    declared: Vec<(Type, Span)>,
    loops: usize,
}

impl<'a> Resolver<'a> {
    fn check(span: Span) -> Result<(), Error> {
        if span.start > span.end {
            return Err(Error::InvalidSpan(span));
        }
        Ok(())
    }

    fn find(&mut self, name: &str, span: Span) -> Result<usize, Error> {
        if name.is_empty() {
            return Err(Error::EmptyName(span));
        }
        // The search is work too: one unit for each name passed over.
        let found = self.scope.iter().rev().position(|(n, _)| *n == name);
        self.meter
            .spend(found.map_or(self.scope.len(), |at| at + 1))?;
        found
            .map(|at| self.scope[self.scope.len() - 1 - at].1)
            .ok_or(Error::Undeclared(span))
    }

    fn reads(&mut self, reads: &'a [Read]) -> Result<Vec<Site>, Error> {
        let mut sites = Vec::new();
        for read in reads {
            self.meter.node()?;
            Self::check(read.span)?;
            sites.push(Site {
                id: self.find(&read.name, read.span)?,
                name: read.name.clone(),
                span: read.span,
            });
        }
        Ok(sites)
    }

    /// Resolves one block; `assigns` collects what it assigns.
    fn block(
        &mut self,
        statements: &'a [Stmt],
        depth: usize,
        assigns: &mut Vec<usize>,
    ) -> Result<Vec<Node>, Error> {
        if depth > self.meter.limits.max_depth.min(MAX_DEPTH) {
            return Err(Error::DepthLimit);
        }
        let outer = self.scope.len();
        let mut nodes = Vec::new();
        for statement in statements {
            self.meter.node()?;
            let node = match statement {
                Stmt::Declare { name, ty, span } => {
                    Self::check(*span)?;
                    if name.is_empty() {
                        return Err(Error::EmptyName(*span));
                    }
                    let block = &self.scope[outer..];
                    self.meter.spend(block.len())?;
                    if block.iter().any(|(n, _)| n == name) {
                        return Err(Error::Redeclared(*span));
                    }
                    let id = self.declared.len();
                    self.declared.push((*ty, *span));
                    self.scope.push((name, id));
                    Node::Declare(id)
                }
                Stmt::Assign {
                    name,
                    ty,
                    reads,
                    span,
                } => {
                    Self::check(*span)?;
                    let reads = self.reads(reads)?;
                    let id = self.find(name, *span)?;
                    if self.declared[id].0 != *ty {
                        return Err(Error::TypeMismatch(*span));
                    }
                    assigns.push(id);
                    Node::Assign { id, reads }
                }
                Stmt::Use { reads, span } => {
                    Self::check(*span)?;
                    Node::Use(self.reads(reads)?)
                }
                Stmt::Exit { reads, span } => {
                    Self::check(*span)?;
                    Node::Exit(self.reads(reads)?)
                }
                Stmt::Branch {
                    reads,
                    then,
                    otherwise,
                    span,
                } => {
                    Self::check(*span)?;
                    Node::Branch {
                        reads: self.reads(reads)?,
                        then: self.block(then, depth + 1, assigns)?,
                        otherwise: self.block(otherwise, depth + 1, assigns)?,
                        span: *span,
                    }
                }
                Stmt::While { reads, body, span } => {
                    Self::check(*span)?;
                    let before = self.reads(reads)?;
                    let (body, inner) = self.loop_body(body, depth)?;
                    self.merge(assigns, &inner)?;
                    Node::Loop {
                        before,
                        body,
                        after: Vec::new(),
                        assigns: inner,
                        may_skip: true,
                        span: *span,
                    }
                }
                Stmt::Until { body, reads, span } => {
                    Self::check(*span)?;
                    let (body, inner) = self.loop_body(body, depth)?;
                    // The condition cannot see names declared inside the body.
                    let after = self.reads(reads)?;
                    self.merge(assigns, &inner)?;
                    Node::Loop {
                        before: Vec::new(),
                        body,
                        after,
                        assigns: inner,
                        may_skip: false,
                        span: *span,
                    }
                }
                Stmt::Try {
                    body,
                    handler,
                    span,
                } => {
                    Self::check(*span)?;
                    let mut inner = Vec::new();
                    let body = self.block(body, depth + 1, &mut inner)?;
                    inner.sort_unstable();
                    inner.dedup();
                    self.merge(assigns, &inner)?;
                    Node::Try {
                        body,
                        handler: self.block(handler, depth + 1, assigns)?,
                        assigns: inner,
                        span: *span,
                    }
                }
                Stmt::Break { span } | Stmt::Continue { span } => {
                    Self::check(*span)?;
                    if self.loops == 0 {
                        return Err(Error::OutsideLoop(*span));
                    }
                    if matches!(statement, Stmt::Break { .. }) {
                        Node::Break(*span)
                    } else {
                        Node::Continue(*span)
                    }
                }
            };
            nodes.push(node);
        }
        self.scope.truncate(outer);
        Ok(nodes)
    }

    fn loop_body(
        &mut self,
        body: &'a [Stmt],
        depth: usize,
    ) -> Result<(Vec<Node>, Vec<usize>), Error> {
        let mut assigns = Vec::new();
        self.loops += 1;
        let body = self.block(body, depth + 1, &mut assigns)?;
        self.loops -= 1;
        assigns.sort_unstable();
        assigns.dedup();
        Ok((body, assigns))
    }

    fn merge(&mut self, into: &mut Vec<usize>, from: &[usize]) -> Result<(), Error> {
        self.meter.spend(from.len())?;
        into.extend_from_slice(from);
        Ok(())
    }
}

#[derive(Default)]
struct Exits {
    breaks: State,
    continues: State,
}

/// Second pass: one walk over the resolved tree, with no fixed point iteration.
struct Walker {
    meter: Meter,
    declared: Vec<(Type, Span)>,
    reads: Vec<ReadReport>,
}

impl Walker {
    fn copy(&mut self, state: &State) -> Result<State, Error> {
        self.meter.spend(state.as_ref().map_or(0, Vec::len))?;
        Ok(state.clone())
    }

    /// Both sets of paths continue here. A variable stays definite only if it is
    /// definite on both; `reason` and `cause` explain where they first differ.
    fn join(&mut self, a: State, b: State, reason: Reason, cause: Span) -> Result<State, Error> {
        let (mut a, b) = match (a, b) {
            (Some(a), Some(b)) => (a, b),
            (a, b) => return Ok(a.or(b)),
        };
        self.meter.spend(a.len())?;
        let here = Gap {
            reason,
            cause: Some(cause),
        };
        for (left, right) in a.iter_mut().zip(b) {
            left.gap = match (left.gap, right.gap) {
                (None, None) => None,
                // Keep an earlier, more exact cause over this one.
                (Some(gap), _) if !gap.weak() => Some(gap),
                (_, Some(gap)) if !gap.weak() => Some(gap),
                (None, _) | (_, None) => Some(here),
                (Some(a), Some(b)) if a.reason == Reason::NeverAssigned => Some(b),
                (gap, _) => gap,
            };
            left.possible |= right.possible;
        }
        Ok(Some(a))
    }

    fn check(&mut self, sites: &[Site], state: &State) -> Result<(), Error> {
        for site in sites {
            self.meter.spend(1)?;
            let (status, gap) = match state.as_ref().map(|vars| vars[site.id]) {
                None => (Status::NotReached, None),
                Some(Var { gap: None, .. }) => (Status::Definite, None),
                Some(Var {
                    gap,
                    possible: true,
                }) => (Status::Possibly, gap),
                Some(Var { gap, .. }) => (Status::Uninitialized, gap),
            };
            self.reads.push(ReadReport {
                name: site.name.clone(),
                read: site.span,
                declared: self.declared[site.id].1,
                status,
                reason: gap.map(|g| g.reason),
                cause: gap.and_then(|g| g.cause),
            });
        }
        Ok(())
    }

    /// The state for paths that may already have run part of a loop or `try`
    /// body: what is definite stays so, and what it assigns becomes possible.
    fn after_part_of(
        &mut self,
        state: &State,
        assigns: &[usize],
        reason: Reason,
        cause: Span,
    ) -> Result<State, Error> {
        let mut state = self.copy(state)?;
        if let Some(vars) = &mut state {
            self.meter.spend(assigns.len())?;
            for &id in assigns {
                if vars[id].gap.is_some() {
                    if !vars[id].possible {
                        vars[id].gap = Some(Gap {
                            reason,
                            cause: Some(cause),
                        });
                    }
                    vars[id].possible = true;
                }
            }
        }
        Ok(state)
    }

    fn block(
        &mut self,
        nodes: &[Node],
        mut state: State,
        exits: &mut Exits,
    ) -> Result<State, Error> {
        for node in nodes {
            self.meter.spend(1)?;
            state = self.node(node, state, exits)?;
        }
        Ok(state)
    }

    fn node(&mut self, node: &Node, mut state: State, exits: &mut Exits) -> Result<State, Error> {
        match node {
            Node::Declare(id) => {
                if let Some(vars) = &mut state {
                    vars[*id] = UNSET;
                }
            }
            Node::Assign { id, reads } => {
                self.check(reads, &state)?;
                if let Some(vars) = &mut state {
                    vars[*id] = Var {
                        gap: None,
                        possible: true,
                    };
                }
            }
            Node::Use(reads) => self.check(reads, &state)?,
            Node::Exit(reads) => {
                self.check(reads, &state)?;
                return Ok(None);
            }
            Node::Break(span) => {
                let seen = exits.breaks.take();
                exits.breaks = self.join(seen, state, Reason::LoopExit, *span)?;
                return Ok(None);
            }
            Node::Continue(span) => {
                let seen = exits.continues.take();
                exits.continues = self.join(seen, state, Reason::LoopExit, *span)?;
                return Ok(None);
            }
            Node::Branch {
                reads,
                then,
                otherwise,
                span,
            } => {
                self.check(reads, &state)?;
                let other = self.copy(&state)?;
                let then = self.block(then, state, exits)?;
                let other = self.block(otherwise, other, exits)?;
                return self.join(then, other, Reason::MissingOnBranch, *span);
            }
            Node::Loop {
                before,
                body,
                after,
                assigns,
                may_skip,
                span,
            } => {
                // The first round has the least set, so reads are judged there.
                let head = self.after_part_of(&state, assigns, Reason::FirstIteration, *span)?;
                self.check(before, &head)?;
                let mut inner = Exits::default();
                let first = self.copy(&head)?;
                let end = self.block(body, first, &mut inner)?;
                let end = self.join(end, inner.continues, Reason::LoopExit, *span)?;
                self.check(after, &end)?;
                if !*may_skip {
                    return self.join(end, inner.breaks, Reason::LoopExit, *span);
                }
                let mut skipped = head;
                if let Some(vars) = &mut skipped {
                    self.meter.spend(assigns.len())?;
                    for &id in assigns {
                        if vars[id].gap.is_some() {
                            vars[id].gap = Some(Gap {
                                reason: Reason::ZeroIterations,
                                cause: Some(*span),
                            });
                        }
                    }
                }
                return self.join(skipped, inner.breaks, Reason::LoopExit, *span);
            }
            Node::Try {
                body,
                handler,
                assigns,
                span,
            } => {
                let caught = self.after_part_of(&state, assigns, Reason::HandlerEntry, *span)?;
                let body = self.block(body, state, exits)?;
                let handled = self.block(handler, caught, exits)?;
                return self.join_try(body, handled, *span);
            }
        }
        Ok(state)
    }

    /// Like `join`, but names the side that lacks the value.
    fn join_try(&mut self, body: State, handled: State, span: Span) -> Result<State, Error> {
        let missing: Vec<bool> = match (&body, &handled) {
            (Some(body), Some(_)) => body.iter().map(|v| v.gap.is_some()).collect(),
            _ => return Ok(body.or(handled)),
        };
        let mut joined = self.join(body, handled, Reason::HandlerPath, span)?;
        if let Some(vars) = &mut joined {
            for (var, body_missing) in vars.iter_mut().zip(missing) {
                if let Some(gap) = &mut var.gap
                    && body_missing
                    && gap.reason == Reason::HandlerPath
                    && gap.cause == Some(span)
                {
                    gap.reason = Reason::BodyPath;
                }
            }
        }
        Ok(joined)
    }
}

/// Reports every read in `program`. The input is not changed, and an error
/// returns no partial report.
pub fn analyze(program: &[Stmt], limits: &Limits) -> Result<Report, Error> {
    let mut resolver = Resolver {
        meter: Meter {
            limits: *limits,
            nodes: 0,
            work: 0,
        },
        scope: Vec::new(),
        declared: Vec::new(),
        loops: 0,
    };
    let nodes = resolver.block(program, 0, &mut Vec::new())?;
    let mut walker = Walker {
        meter: resolver.meter,
        declared: resolver.declared,
        reads: Vec::new(),
    };
    let count = walker.declared.len();
    walker.meter.spend(count)?;
    walker.block(&nodes, Some(vec![UNSET; count]), &mut Exits::default())?;
    let mut reads = walker.reads;
    reads.sort_by(|a, b| (a.read, &a.name).cmp(&(b.read, &b.name)));
    Ok(Report {
        reads,
        nodes: walker.meter.nodes,
        work: walker.meter.work,
    })
}
