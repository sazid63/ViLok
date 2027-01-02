//! Isolated, dependency-free, safe-Rust prototype for conservative static
//! logical-step work-estimate intervals over a small checked program
//! representation (#456).
//!
//! **Proposal-only.** This module is not wired into `src/lib.rs`, the parser, the
//! checker, or the interpreter. It adds no source syntax, dependencies, external
//! I/O, or host permissions, and it never executes programs.
//!
//! # Distinct scope
//!
//! - Distinct from #425 (constant folding / optimization) and #426 (observed
//!   trace aggregation in `src/task_perf_report_prototype.rs`).
//! - Static estimates are **advisory** over a caller-supplied logical-step model.
//!   They do **not** exactly predict real ViLok interpreter step counts unless a
//!   future lowering defines and verifies a 1:1 step mapping, and they must
//!   **never** replace, weaken, or bypass the existing runtime execution budget.
//!
//! # Why this module is self-contained
//!
//! Existing checker limits (`src/checker.rs`) and `task_perf_report_prototype` /
//! `task_effect_summary_prototype` / `reachability_diag_prototype` are either
//! private to their modules or unexported `#[path]` prototypes in different
//! domains. Keeping this module `std`-only avoids coupling to internal engine
//! types or unrelated proposals while keeping `Cargo.lock` dependency-free.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::fmt;

/// Default maximum number of AST nodes inspected (aligned with `reachability_diag_prototype`).
pub const DEFAULT_MAX_NODES: usize = 4_096;
/// Default maximum structural AST nesting depth (aligned with `CheckerLimits::max_scope_depth`).
pub const DEFAULT_MAX_NESTING_DEPTH: usize = 64;
/// Default maximum number of declared tasks (aligned with `CheckerLimits::max_tasks`).
pub const DEFAULT_MAX_TASKS: usize = 512;
/// Default maximum number of `CallTask` sites expanded/resolved
/// (aligned with `CheckerLimits::max_call_edges`).
pub const DEFAULT_MAX_TASK_EXPANSIONS: usize = 16_384;
/// Default maximum active task-call stack depth (aligned with `CheckerLimits::max_call_depth`).
pub const DEFAULT_MAX_CALL_DEPTH: usize = 256;
/// Default maximum UTF-8 bytes in one task name or call target
/// (aligned with `CheckerLimits::max_name_bytes`).
pub const DEFAULT_MAX_NAME_BYTES: usize = 128;
/// Default maximum UTF-8 bytes across all declared task names
/// (aligned with `CheckerLimits::max_total_name_bytes`).
pub const DEFAULT_MAX_TOTAL_NAME_BYTES: usize = 1024 * 1024;

/// Explicit conservative upper bound — never a numeric sentinel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpperBound {
    /// Proven inclusive upper bound on logical steps.
    Exact(u64),
    /// Upper bound cannot be statically determined (for example, an unbounded repeat).
    Unknown,
}

impl fmt::Display for UpperBound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Exact(value) => write!(f, "{value}"),
            Self::Unknown => f.write_str("unknown"),
        }
    }
}

/// Conservative logical-step interval `[min, max]`.
///
/// Whenever `max` is [`UpperBound::Exact(hi)`], the estimator upholds `min <= hi`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkInterval {
    /// Guaranteed lower bound on logical steps.
    pub min: u64,
    /// Conservative upper bound on logical steps (or [`UpperBound::Unknown`]).
    pub max: UpperBound,
}

impl WorkInterval {
    /// Exact interval `[steps, Exact(steps)]`.
    #[must_use]
    pub const fn exact(steps: u64) -> Self {
        Self {
            min: steps,
            max: UpperBound::Exact(steps),
        }
    }

    /// Returns `true` when `observed` lies within this interval.
    #[must_use]
    pub const fn contains(self, observed: u64) -> bool {
        if observed < self.min {
            return false;
        }
        match self.max {
            UpperBound::Exact(hi) => observed <= hi,
            UpperBound::Unknown => true,
        }
    }
}

impl fmt::Display for WorkInterval {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}, {}]", self.min, self.max)
    }
}

/// Explicit repetition count bounds for a [`WorkNode::Repeat`] construct.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RepeatBound {
    /// Guaranteed minimum number of iterations.
    pub min_iters: u64,
    /// Known inclusive maximum iterations, or `None` when statically unknown.
    pub max_iters: Option<u64>,
}

impl RepeatBound {
    /// Exact fixed repetition count (`count..=count`).
    #[must_use]
    pub const fn exact(count: u64) -> Self {
        Self {
            min_iters: count,
            max_iters: Some(count),
        }
    }

    /// Bounded inclusive range (`min_iters..=max_iters`).
    #[must_use]
    pub const fn range(min_iters: u64, max_iters: u64) -> Self {
        Self {
            min_iters,
            max_iters: Some(max_iters),
        }
    }

    /// At least `min_iters` iterations with an explicitly unknown upper bound.
    #[must_use]
    pub const fn at_least(min_iters: u64) -> Self {
        Self {
            min_iters,
            max_iters: None,
        }
    }

    /// Zero or more iterations with an explicitly unknown upper bound.
    #[must_use]
    pub const fn unknown() -> Self {
        Self {
            min_iters: 0,
            max_iters: None,
        }
    }
}

/// Checked structured program node with explicit logical-step annotations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkNode {
    /// Fixed logical step cost (e.g. literal, arithmetic, assignment, or comparison).
    Fixed { steps: u64 },
    /// Sequential composition executed in order; an empty sequence costs `[0, 0]`.
    Sequence { items: Vec<WorkNode> },
    /// Conditional branch evaluating `condition_steps` once before choosing one arm.
    Branch {
        condition_steps: u64,
        then_branch: Box<WorkNode>,
        else_branch: Box<WorkNode>,
    },
    /// Repeated body with explicit setup cost (charged once) and per-iteration
    /// overhead (charged on each executed iteration).
    Repeat {
        setup_steps: u64,
        per_iter_steps: u64,
        bound: RepeatBound,
        body: Box<WorkNode>,
    },
    /// Call to a named task in [`CheckedProgram::tasks`].
    CallTask { call_steps: u64, task: String },
}

impl WorkNode {
    /// Fixed-cost node.
    #[must_use]
    pub const fn fixed(steps: u64) -> Self {
        Self::Fixed { steps }
    }

    /// Sequential node.
    #[must_use]
    pub fn sequence(items: Vec<WorkNode>) -> Self {
        Self::Sequence { items }
    }

    /// Conditional branch node.
    #[must_use]
    pub fn branch(condition_steps: u64, then_branch: WorkNode, else_branch: WorkNode) -> Self {
        Self::Branch {
            condition_steps,
            then_branch: Box::new(then_branch),
            else_branch: Box::new(else_branch),
        }
    }

    /// Repetition node.
    #[must_use]
    pub fn repeat(
        setup_steps: u64,
        per_iter_steps: u64,
        bound: RepeatBound,
        body: WorkNode,
    ) -> Self {
        Self::Repeat {
            setup_steps,
            per_iter_steps,
            bound,
            body: Box::new(body),
        }
    }

    /// Named task call node.
    #[must_use]
    pub fn call_task(call_steps: u64, task: impl Into<String>) -> Self {
        Self::CallTask {
            call_steps,
            task: task.into(),
        }
    }
}

/// Named checked task definition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskDef {
    pub name: String,
    pub body: WorkNode,
}

impl TaskDef {
    #[must_use]
    pub fn new(name: impl Into<String>, body: WorkNode) -> Self {
        Self {
            name: name.into(),
            body,
        }
    }
}

/// Complete supplied checked program for static work estimation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckedProgram {
    pub tasks: Vec<TaskDef>,
    pub entry: WorkNode,
}

impl CheckedProgram {
    #[must_use]
    pub fn new(tasks: Vec<TaskDef>, entry: WorkNode) -> Self {
        Self { tasks, entry }
    }
}

/// Host-controlled inclusive resource limits for one estimation run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EstimateLimits {
    /// Maximum AST nodes inspected across entry and uniquely evaluated task bodies.
    pub max_nodes: usize,
    /// Maximum structural AST nesting depth (root entry/task body starts at depth 1).
    pub max_nesting_depth: usize,
    /// Maximum declared task definitions.
    pub max_tasks: usize,
    /// Maximum `CallTask` sites expanded/resolved.
    pub max_task_expansions: usize,
    /// Maximum active task-call stack depth.
    pub max_call_depth: usize,
    /// Maximum UTF-8 bytes in any single task name or call target.
    pub max_name_bytes: usize,
    /// Maximum UTF-8 bytes across all declared task names.
    pub max_total_name_bytes: usize,
}

impl Default for EstimateLimits {
    fn default() -> Self {
        Self {
            max_nodes: DEFAULT_MAX_NODES,
            max_nesting_depth: DEFAULT_MAX_NESTING_DEPTH,
            max_tasks: DEFAULT_MAX_TASKS,
            max_task_expansions: DEFAULT_MAX_TASK_EXPANSIONS,
            max_call_depth: DEFAULT_MAX_CALL_DEPTH,
            max_name_bytes: DEFAULT_MAX_NAME_BYTES,
            max_total_name_bytes: DEFAULT_MAX_TOTAL_NAME_BYTES,
        }
    }
}

/// Deterministic output produced by [`estimate_program`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EstimateReport {
    /// Conservative logical-step interval for the entry program.
    pub interval: WorkInterval,
    /// Total AST nodes inspected (each task body is inspected at most once).
    pub nodes_inspected: usize,
    /// Total `CallTask` references resolved (including cached task hits).
    pub task_expansions: usize,
    /// Maximum structural AST nesting depth observed.
    pub max_nesting_seen: usize,
    /// Maximum active task-call stack depth observed.
    pub max_call_depth_seen: usize,
    /// Number of distinct tasks whose bodies were evaluated.
    pub tasks_evaluated: usize,
}

/// Typed failure returned when static estimation cannot complete soundly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EstimateError {
    /// A task name or call target was empty.
    EmptyTaskName,
    /// Two task definitions shared the same name.
    DuplicateTask { task: String },
    /// A `CallTask` named a task not declared in [`CheckedProgram::tasks`].
    UnknownTask { task: String },
    /// A `RepeatBound` had `min_iters > max_iters`.
    InvalidRepeatBound { min_iters: u64, max_iters: u64 },
    /// A direct or indirect recursive task call cycle was encountered.
    ///
    /// Every consecutive pair in `path` is a real call edge, and `path.first() == path.last()`.
    CycleDetected { path: Vec<String> },
    /// Checked `u64` arithmetic overflowed while composing bounds.
    /// Distinct from [`UpperBound::Unknown`].
    ArithmeticOverflow { context: &'static str },
    /// Inspected node count exceeded `limits.max_nodes`.
    NodeLimitExceeded { count: usize, max: usize },
    /// Structural nesting depth exceeded `limits.max_nesting_depth`.
    NestingDepthExceeded { depth: usize, max: usize },
    /// Declared task count exceeded `limits.max_tasks`.
    TaskLimitExceeded { count: usize, max: usize },
    /// `CallTask` expansions exceeded `limits.max_task_expansions`.
    TaskExpansionLimitExceeded { count: usize, max: usize },
    /// Active task-call stack depth exceeded `limits.max_call_depth`.
    CallDepthExceeded { depth: usize, max: usize },
    /// One task name or call target exceeded `limits.max_name_bytes`.
    NameByteLimitExceeded { len: usize, max: usize },
    /// Sum of declared task name bytes exceeded `limits.max_total_name_bytes`.
    TotalNameByteLimitExceeded { total: usize, max: usize },
}

impl EstimateError {
    /// Returns `true` for host resource-limit failures that a program's `try`
    /// block must not suppress under ViLok's failure policy.
    #[must_use]
    pub const fn is_uncatchable(&self) -> bool {
        matches!(
            self,
            Self::NodeLimitExceeded { .. }
                | Self::NestingDepthExceeded { .. }
                | Self::TaskLimitExceeded { .. }
                | Self::TaskExpansionLimitExceeded { .. }
                | Self::CallDepthExceeded { .. }
                | Self::NameByteLimitExceeded { .. }
                | Self::TotalNameByteLimitExceeded { .. }
        )
    }
}

impl fmt::Display for EstimateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyTaskName => f.write_str("Task name or call target must not be empty."),
            Self::DuplicateTask { task } => write!(f, "Task '{task}' is declared more than once."),
            Self::UnknownTask { task } => write!(f, "Called task '{task}' is not declared."),
            Self::InvalidRepeatBound {
                min_iters,
                max_iters,
            } => write!(
                f,
                "Invalid repeat bound: min_iters ({min_iters}) exceeds max_iters ({max_iters})."
            ),
            Self::CycleDetected { path } => {
                write!(
                    f,
                    "Recursive task call cycle detected: {}.",
                    path.join(" -> ")
                )
            }
            Self::ArithmeticOverflow { context } => {
                write!(f, "Work estimate overflowed u64 while {context}.")
            }
            Self::NodeLimitExceeded { count, max } => {
                write!(f, "Inspected node count {count} exceeds max_nodes ({max}).")
            }
            Self::NestingDepthExceeded { depth, max } => {
                write!(
                    f,
                    "Structural nesting depth {depth} exceeds max_nesting_depth ({max})."
                )
            }
            Self::TaskLimitExceeded { count, max } => {
                write!(f, "Declared task count {count} exceeds max_tasks ({max}).")
            }
            Self::TaskExpansionLimitExceeded { count, max } => {
                write!(
                    f,
                    "Task expansion count {count} exceeds max_task_expansions ({max})."
                )
            }
            Self::CallDepthExceeded { depth, max } => {
                write!(
                    f,
                    "Active task-call depth {depth} exceeds max_call_depth ({max})."
                )
            }
            Self::NameByteLimitExceeded { len, max } => {
                write!(f, "Task name length {len} exceeds max_name_bytes ({max}).")
            }
            Self::TotalNameByteLimitExceeded { total, max } => {
                write!(
                    f,
                    "Total task name bytes {total} exceeds max_total_name_bytes ({max})."
                )
            }
        }
    }
}

impl std::error::Error for EstimateError {}

/// Checked interval addition. Distinguishes `u64` overflow from [`UpperBound::Unknown`].
fn add_interval(
    left: WorkInterval,
    right: WorkInterval,
    context: &'static str,
) -> Result<WorkInterval, EstimateError> {
    let min = left
        .min
        .checked_add(right.min)
        .ok_or(EstimateError::ArithmeticOverflow { context })?;
    let max = match (left.max, right.max) {
        (UpperBound::Exact(a), UpperBound::Exact(b)) => UpperBound::Exact(
            a.checked_add(b)
                .ok_or(EstimateError::ArithmeticOverflow { context })?,
        ),
        (UpperBound::Unknown, _) | (_, UpperBound::Unknown) => UpperBound::Unknown,
    };
    Ok(WorkInterval { min, max })
}

/// Conservative branch union: `[min(a.min, b.min), max(a.max, b.max)]`.
const fn join_branch(a: WorkInterval, b: WorkInterval) -> WorkInterval {
    let min = if a.min < b.min { a.min } else { b.min };
    let max = match (a.max, b.max) {
        (UpperBound::Exact(x), UpperBound::Exact(y)) => {
            UpperBound::Exact(if x > y { x } else { y })
        }
        (UpperBound::Unknown, _) | (_, UpperBound::Unknown) => UpperBound::Unknown,
    };
    WorkInterval { min, max }
}

/// Computes the interval of a `Repeat` node without expanding iterations.
fn repeat_interval(
    setup_steps: u64,
    per_iter_steps: u64,
    bound: RepeatBound,
    body: WorkInterval,
) -> Result<WorkInterval, EstimateError> {
    if bound.max_iters == Some(0) {
        // Zero guaranteed and maximum iterations: body and per-iteration overhead
        // never execute, even when `body.max` is `Unknown`.
        return Ok(WorkInterval::exact(setup_steps));
    }
    let iter = add_interval(
        WorkInterval::exact(per_iter_steps),
        body,
        "combining per-iteration overhead with loop body",
    )?;
    let min_body =
        bound
            .min_iters
            .checked_mul(iter.min)
            .ok_or(EstimateError::ArithmeticOverflow {
                context: "multiplying minimum repeat count",
            })?;
    let max_body = match (bound.max_iters, iter.max) {
        (Some(hi), UpperBound::Exact(iter_hi)) => UpperBound::Exact(
            hi.checked_mul(iter_hi)
                .ok_or(EstimateError::ArithmeticOverflow {
                    context: "multiplying maximum repeat count",
                })?,
        ),
        (None, _) | (_, UpperBound::Unknown) => UpperBound::Unknown,
    };
    add_interval(
        WorkInterval::exact(setup_steps),
        WorkInterval {
            min: min_body,
            max: max_body,
        },
        "adding loop setup overhead",
    )
}

fn check_name(name: &str, limits: EstimateLimits) -> Result<(), EstimateError> {
    if name.is_empty() {
        return Err(EstimateError::EmptyTaskName);
    }
    if name.len() > limits.max_name_bytes {
        return Err(EstimateError::NameByteLimitExceeded {
            len: name.len(),
            max: limits.max_name_bytes,
        });
    }
    Ok(())
}

/// Explicit stack frame for iterative AST + task-call estimation (zero Rust recursion).
enum Frame<'a> {
    Enter {
        node: &'a WorkNode,
        nesting_depth: usize,
    },
    SeqNext {
        items: &'a [WorkNode],
        next_index: usize,
        nesting_depth: usize,
        acc: WorkInterval,
    },
    BranchThen {
        condition_steps: u64,
        else_branch: &'a WorkNode,
        nesting_depth: usize,
    },
    BranchElse {
        condition_steps: u64,
        then_interval: WorkInterval,
    },
    RepeatBody {
        setup_steps: u64,
        per_iter_steps: u64,
        bound: RepeatBound,
    },
    FinishTask {
        task_idx: usize,
        call_steps: u64,
    },
}

#[derive(Clone, Copy, Debug)]
struct CachedTask {
    interval: WorkInterval,
    max_subtree_depth: usize,
}

struct Estimator<'a> {
    tasks: &'a [TaskDef],
    task_map: BTreeMap<&'a str, usize>,
    color: Vec<u8>,
    cache: Vec<Option<CachedTask>>,
    call_stack: Vec<usize>,
    /// Tracks the maximum callee chain depth reachable from each active frame
    /// (index 0 corresponds to `entry`; subsequent entries correspond to `call_stack`).
    subtree_depth_stack: Vec<usize>,
    limits: EstimateLimits,
    nodes_inspected: usize,
    task_expansions: usize,
    max_nesting_seen: usize,
    max_call_depth_seen: usize,
    tasks_evaluated: usize,
}

impl<'a> Estimator<'a> {
    fn count_node(&mut self, depth: usize) -> Result<(), EstimateError> {
        if depth > self.limits.max_nesting_depth {
            return Err(EstimateError::NestingDepthExceeded {
                depth,
                max: self.limits.max_nesting_depth,
            });
        }
        if depth > self.max_nesting_seen {
            self.max_nesting_seen = depth;
        }
        let next = self
            .nodes_inspected
            .checked_add(1)
            .ok_or(EstimateError::NodeLimitExceeded {
                count: self.nodes_inspected,
                max: self.limits.max_nodes,
            })?;
        if next > self.limits.max_nodes {
            return Err(EstimateError::NodeLimitExceeded {
                count: next,
                max: self.limits.max_nodes,
            });
        }
        self.nodes_inspected = next;
        Ok(())
    }

    fn count_task_expansion(&mut self) -> Result<(), EstimateError> {
        let next = self.task_expansions.checked_add(1).ok_or(
            EstimateError::TaskExpansionLimitExceeded {
                count: self.task_expansions,
                max: self.limits.max_task_expansions,
            },
        )?;
        if next > self.limits.max_task_expansions {
            return Err(EstimateError::TaskExpansionLimitExceeded {
                count: next,
                max: self.limits.max_task_expansions,
            });
        }
        self.task_expansions = next;
        Ok(())
    }

    fn push_call(&mut self, task_idx: usize) -> Result<(), EstimateError> {
        let next_depth =
            self.call_stack
                .len()
                .checked_add(1)
                .ok_or(EstimateError::CallDepthExceeded {
                    depth: self.call_stack.len(),
                    max: self.limits.max_call_depth,
                })?;
        if next_depth > self.limits.max_call_depth {
            return Err(EstimateError::CallDepthExceeded {
                depth: next_depth,
                max: self.limits.max_call_depth,
            });
        }
        if next_depth > self.max_call_depth_seen {
            self.max_call_depth_seen = next_depth;
        }
        self.color[task_idx] = 1;
        self.call_stack.push(task_idx);
        self.subtree_depth_stack.push(0);
        Ok(())
    }

    fn record_child_depth(&mut self, child_subtree_depth: usize) -> Result<(), EstimateError> {
        let edge_depth =
            child_subtree_depth
                .checked_add(1)
                .ok_or(EstimateError::CallDepthExceeded {
                    depth: child_subtree_depth,
                    max: self.limits.max_call_depth,
                })?;
        if let Some(parent) = self.subtree_depth_stack.last_mut()
            && edge_depth > *parent
        {
            *parent = edge_depth;
        }
        Ok(())
    }

    fn cycle_error(&self, target: usize) -> EstimateError {
        let start = self
            .call_stack
            .iter()
            .position(|&idx| idx == target)
            .expect("visiting task must be on active call stack");
        let mut path = Vec::with_capacity(self.call_stack.len() - start + 1);
        for &idx in &self.call_stack[start..] {
            path.push(self.tasks[idx].name.clone());
        }
        path.push(self.tasks[target].name.clone());
        EstimateError::CycleDetected { path }
    }

    fn run(&mut self, entry: &'a WorkNode) -> Result<EstimateReport, EstimateError> {
        let mut stack: Vec<Frame<'a>> = vec![Frame::Enter {
            node: entry,
            nesting_depth: 1,
        }];
        let mut last_value: Option<WorkInterval> = None;

        while let Some(frame) = stack.pop() {
            match frame {
                Frame::Enter {
                    node,
                    nesting_depth,
                } => {
                    self.count_node(nesting_depth)?;
                    match node {
                        WorkNode::Fixed { steps } => {
                            last_value = Some(WorkInterval::exact(*steps));
                        }
                        WorkNode::Sequence { items } => {
                            if items.is_empty() {
                                last_value = Some(WorkInterval::exact(0));
                            } else {
                                let child_depth = nesting_depth.checked_add(1).ok_or(
                                    EstimateError::NestingDepthExceeded {
                                        depth: nesting_depth,
                                        max: self.limits.max_nesting_depth,
                                    },
                                )?;
                                stack.push(Frame::SeqNext {
                                    items,
                                    next_index: 1,
                                    nesting_depth: child_depth,
                                    acc: WorkInterval::exact(0),
                                });
                                stack.push(Frame::Enter {
                                    node: &items[0],
                                    nesting_depth: child_depth,
                                });
                            }
                        }
                        WorkNode::Branch {
                            condition_steps,
                            then_branch,
                            else_branch,
                        } => {
                            let child_depth = nesting_depth.checked_add(1).ok_or(
                                EstimateError::NestingDepthExceeded {
                                    depth: nesting_depth,
                                    max: self.limits.max_nesting_depth,
                                },
                            )?;
                            stack.push(Frame::BranchThen {
                                condition_steps: *condition_steps,
                                else_branch,
                                nesting_depth: child_depth,
                            });
                            stack.push(Frame::Enter {
                                node: then_branch,
                                nesting_depth: child_depth,
                            });
                        }
                        WorkNode::Repeat {
                            setup_steps,
                            per_iter_steps,
                            bound,
                            body,
                        } => {
                            if let Some(max_iters) = bound.max_iters
                                && bound.min_iters > max_iters
                            {
                                return Err(EstimateError::InvalidRepeatBound {
                                    min_iters: bound.min_iters,
                                    max_iters,
                                });
                            }
                            let child_depth = nesting_depth.checked_add(1).ok_or(
                                EstimateError::NestingDepthExceeded {
                                    depth: nesting_depth,
                                    max: self.limits.max_nesting_depth,
                                },
                            )?;
                            stack.push(Frame::RepeatBody {
                                setup_steps: *setup_steps,
                                per_iter_steps: *per_iter_steps,
                                bound: *bound,
                            });
                            stack.push(Frame::Enter {
                                node: body,
                                nesting_depth: child_depth,
                            });
                        }
                        WorkNode::CallTask { call_steps, task } => {
                            check_name(task, self.limits)?;
                            self.count_task_expansion()?;
                            let Some(&task_idx) = self.task_map.get(task.as_str()) else {
                                return Err(EstimateError::UnknownTask { task: task.clone() });
                            };
                            match self.color[task_idx] {
                                0 => {
                                    self.push_call(task_idx)?;
                                    stack.push(Frame::FinishTask {
                                        task_idx,
                                        call_steps: *call_steps,
                                    });
                                    // Task bodies restart structural nesting at depth 1;
                                    // task-call depth is bounded separately by `max_call_depth`.
                                    stack.push(Frame::Enter {
                                        node: &self.tasks[task_idx].body,
                                        nesting_depth: 1,
                                    });
                                }
                                1 => return Err(self.cycle_error(task_idx)),
                                _ => {
                                    let cached = self.cache[task_idx]
                                        .expect("completed task must have cached interval");
                                    let peak_depth = self
                                        .call_stack
                                        .len()
                                        .checked_add(1)
                                        .and_then(|d| d.checked_add(cached.max_subtree_depth))
                                        .ok_or(EstimateError::CallDepthExceeded {
                                            depth: self.call_stack.len(),
                                            max: self.limits.max_call_depth,
                                        })?;
                                    if peak_depth > self.limits.max_call_depth {
                                        return Err(EstimateError::CallDepthExceeded {
                                            depth: peak_depth,
                                            max: self.limits.max_call_depth,
                                        });
                                    }
                                    if peak_depth > self.max_call_depth_seen {
                                        self.max_call_depth_seen = peak_depth;
                                    }
                                    self.record_child_depth(cached.max_subtree_depth)?;
                                    last_value = Some(add_interval(
                                        WorkInterval::exact(*call_steps),
                                        cached.interval,
                                        "adding task call overhead",
                                    )?);
                                }
                            }
                        }
                    }
                }
                Frame::SeqNext {
                    items,
                    next_index,
                    nesting_depth,
                    acc,
                } => {
                    let prev = last_value.expect("child produced interval");
                    let next_acc = add_interval(acc, prev, "summing sequence steps")?;
                    if next_index < items.len() {
                        stack.push(Frame::SeqNext {
                            items,
                            next_index: next_index + 1,
                            nesting_depth,
                            acc: next_acc,
                        });
                        stack.push(Frame::Enter {
                            node: &items[next_index],
                            nesting_depth,
                        });
                    } else {
                        last_value = Some(next_acc);
                    }
                }
                Frame::BranchThen {
                    condition_steps,
                    else_branch,
                    nesting_depth,
                } => {
                    let then_interval = last_value.expect("then arm produced interval");
                    stack.push(Frame::BranchElse {
                        condition_steps,
                        then_interval,
                    });
                    stack.push(Frame::Enter {
                        node: else_branch,
                        nesting_depth,
                    });
                }
                Frame::BranchElse {
                    condition_steps,
                    then_interval,
                } => {
                    let else_interval = last_value.expect("else arm produced interval");
                    let arms = join_branch(then_interval, else_interval);
                    last_value = Some(add_interval(
                        WorkInterval::exact(condition_steps),
                        arms,
                        "adding branch condition overhead",
                    )?);
                }
                Frame::RepeatBody {
                    setup_steps,
                    per_iter_steps,
                    bound,
                } => {
                    let body = last_value.expect("loop body produced interval");
                    last_value = Some(repeat_interval(setup_steps, per_iter_steps, bound, body)?);
                }
                Frame::FinishTask {
                    task_idx,
                    call_steps,
                } => {
                    let body_interval = last_value.expect("task body produced interval");
                    self.call_stack.pop();
                    let max_subtree_depth = self
                        .subtree_depth_stack
                        .pop()
                        .expect("active task must have subtree depth slot");
                    self.color[task_idx] = 2;
                    self.cache[task_idx] = Some(CachedTask {
                        interval: body_interval,
                        max_subtree_depth,
                    });
                    self.record_child_depth(max_subtree_depth)?;
                    self.tasks_evaluated = self.tasks_evaluated.checked_add(1).ok_or(
                        EstimateError::TaskLimitExceeded {
                            count: self.tasks_evaluated,
                            max: self.limits.max_tasks,
                        },
                    )?;
                    last_value = Some(add_interval(
                        WorkInterval::exact(call_steps),
                        body_interval,
                        "adding task call overhead",
                    )?);
                }
            }
        }

        Ok(EstimateReport {
            interval: last_value.expect("entry produced interval"),
            nodes_inspected: self.nodes_inspected,
            task_expansions: self.task_expansions,
            max_nesting_seen: self.max_nesting_seen,
            max_call_depth_seen: self.max_call_depth_seen,
            tasks_evaluated: self.tasks_evaluated,
        })
    }
}

/// Computes a conservative static logical-step interval for `program` without
/// executing it or mutating inputs.
///
/// Any invalid bound, unknown task, cycle, arithmetic overflow, or resource-limit
/// failure returns `Err` atomically with no partial estimate.
pub fn estimate_program(
    program: &CheckedProgram,
    limits: EstimateLimits,
) -> Result<EstimateReport, EstimateError> {
    if program.tasks.len() > limits.max_tasks {
        return Err(EstimateError::TaskLimitExceeded {
            count: program.tasks.len(),
            max: limits.max_tasks,
        });
    }

    let mut total_name_bytes = 0usize;
    let mut task_map: BTreeMap<&str, usize> = BTreeMap::new();
    for (idx, task) in program.tasks.iter().enumerate() {
        check_name(&task.name, limits)?;
        let next_bytes = total_name_bytes.checked_add(task.name.len()).ok_or(
            EstimateError::TotalNameByteLimitExceeded {
                total: total_name_bytes,
                max: limits.max_total_name_bytes,
            },
        )?;
        if next_bytes > limits.max_total_name_bytes {
            return Err(EstimateError::TotalNameByteLimitExceeded {
                total: next_bytes,
                max: limits.max_total_name_bytes,
            });
        }
        total_name_bytes = next_bytes;
        if task_map.contains_key(task.name.as_str()) {
            return Err(EstimateError::DuplicateTask {
                task: task.name.clone(),
            });
        }
        task_map.insert(task.name.as_str(), idx);
    }

    let task_count = program.tasks.len();
    let mut estimator = Estimator {
        tasks: &program.tasks,
        task_map,
        color: vec![0u8; task_count],
        cache: vec![None; task_count],
        call_stack: Vec::new(),
        subtree_depth_stack: vec![0],
        limits,
        nodes_inspected: 0,
        task_expansions: 0,
        max_nesting_seen: 0,
        max_call_depth_seen: 0,
        tasks_evaluated: 0,
    };
    estimator.run(&program.entry)
}

/// Convenience wrapper for estimating a standalone [`WorkNode`] with no tasks.
pub fn estimate_node(
    entry: &WorkNode,
    limits: EstimateLimits,
) -> Result<EstimateReport, EstimateError> {
    let program = CheckedProgram {
        tasks: Vec::new(),
        entry: entry.clone(),
    };
    estimate_program(&program, limits)
}
