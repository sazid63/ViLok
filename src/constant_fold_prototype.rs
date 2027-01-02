//! Isolated, safe-Rust deterministic checked-program constant-folding prototype (#425).
//! Zero external dependencies, zero unsafe, no I/O, no changes to the live interpreter.
//!
//! Conservatively folds pure arithmetic and boolean expressions using ViLok's exact
//! `Decimal` (`vilok::decimal::Decimal`) and `bool` semantics while preserving evaluation
//! order, catchable errors in `Try` blocks, short-circuit behavior, checked step budgets,
//! and bounded fold depth/node limits.

#![forbid(unsafe_code)]

use std::borrow::Cow;
use std::collections::BTreeMap;

use vilok::decimal::{Decimal, DecimalError};

pub const DEFAULT_MAX_FOLD_DEPTH: usize = 64;
pub const DEFAULT_MAX_FOLD_NODES: usize = 4_096;
/// Hard ceilings enforced independently of caller-supplied `FoldLimits`.
pub const HARD_MAX_FOLD_DEPTH: usize = 64;
pub const HARD_MAX_FOLD_NODES: usize = 4_096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoldLimitError {
    DepthExceeded,
    NodeLimitExceeded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FoldLimits {
    pub max_depth: usize,
    pub max_nodes: usize,
}

impl Default for FoldLimits {
    fn default() -> Self {
        Self {
            max_depth: DEFAULT_MAX_FOLD_DEPTH,
            max_nodes: DEFAULT_MAX_FOLD_NODES,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConstVal {
    Number(Decimal),
    Bool(bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoldError {
    DivisionByZero,
    Overflow,
    TypeMismatch,
    UnknownLocal,
    StepLimitExceeded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Lt,
    Eq,
    And,
    Or,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Expr {
    Const {
        value: ConstVal,
        /// Preserved logical step cost so folding never alters observable budget.
        steps: u64,
    },
    Local(String),
    Binary {
        op: BinOp,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    /// Catchable error boundary: any division-by-zero or overflow inside is handled by `fallback`.
    Try {
        body: Box<Expr>,
        fallback: Box<Expr>,
    },
}

impl Expr {
    pub fn int(n: i64) -> Self {
        Self::Const {
            value: ConstVal::Number(Decimal::from(n)),
            steps: 1,
        }
    }

    pub fn decimal(d: Decimal) -> Self {
        Self::Const {
            value: ConstVal::Number(d),
            steps: 1,
        }
    }

    pub fn boolean(b: bool) -> Self {
        Self::Const {
            value: ConstVal::Bool(b),
            steps: 1,
        }
    }

    pub fn local(name: &str) -> Self {
        Self::Local(name.to_string())
    }

    pub fn binary(op: BinOp, left: Expr, right: Expr) -> Self {
        Self::Binary {
            op,
            left: Box::new(left),
            right: Box::new(right),
        }
    }

    pub fn try_expr(body: Expr, fallback: Expr) -> Self {
        Self::Try {
            body: Box::new(body),
            fallback: Box::new(fallback),
        }
    }
}

/// Conservatively fold constant subexpressions using default depth/node limits.
///
/// Convenience wrapper that borrows the original expression without cloning if
/// folding hits a limit. Call [`fold_expr_with_limits`] directly to inspect
/// the typed [`FoldLimitError`].
pub fn fold_expr(expr: &Expr) -> Cow<'_, Expr> {
    match fold_expr_with_limits(expr, FoldLimits::default()) {
        Ok(folded) => Cow::Owned(folded),
        Err(_) => Cow::Borrowed(expr),
    }
}

/// Conservatively fold constant subexpressions without exceeding `limits` (clamped
/// to [`HARD_MAX_FOLD_DEPTH`] and [`HARD_MAX_FOLD_NODES`]).
///
/// Returns `Err(FoldLimitError)` immediately on exhaustion without cloning the
/// remaining expression so total work stays strictly bounded.
pub fn fold_expr_with_limits(expr: &Expr, limits: FoldLimits) -> Result<Expr, FoldLimitError> {
    let effective = FoldLimits {
        max_depth: limits.max_depth.min(HARD_MAX_FOLD_DEPTH),
        max_nodes: limits.max_nodes.min(HARD_MAX_FOLD_NODES),
    };
    let mut visited = 0usize;
    fold_inner(expr, 0, effective, &mut visited)
}

fn fold_inner(
    expr: &Expr,
    depth: usize,
    limits: FoldLimits,
    visited: &mut usize,
) -> Result<Expr, FoldLimitError> {
    if depth >= limits.max_depth {
        return Err(FoldLimitError::DepthExceeded);
    }
    if *visited >= limits.max_nodes {
        return Err(FoldLimitError::NodeLimitExceeded);
    }
    *visited += 1;

    match expr {
        Expr::Const { .. } | Expr::Local(_) => Ok(expr.clone()),
        Expr::Try { body, fallback } => Ok(Expr::Try {
            body: Box::new(fold_inner(body, depth + 1, limits, visited)?),
            fallback: Box::new(fold_inner(fallback, depth + 1, limits, visited)?),
        }),
        Expr::Binary { op, left, right } => {
            let l = fold_inner(left, depth + 1, limits, visited)?;
            let r = fold_inner(right, depth + 1, limits, visited)?;
            match (&l, &r) {
                (
                    Expr::Const {
                        value: lv,
                        steps: ls,
                    },
                    Expr::Const {
                        value: rv,
                        steps: rs,
                    },
                ) => {
                    // For short-circuit operators, only fold when both sides are already pure
                    // constants, keeping the exact runtime step cost.
                    let step_cost = match (*op, *lv) {
                        (BinOp::And, ConstVal::Bool(false)) | (BinOp::Or, ConstVal::Bool(true)) => {
                            ls.checked_add(1)
                        }
                        _ => ls.checked_add(*rs).and_then(|sum| sum.checked_add(1)),
                    };
                    match (step_cost, eval_bin_op(*op, *lv, *rv)) {
                        (Some(steps), Ok(folded)) => Ok(Expr::Const {
                            value: folded,
                            steps,
                        }),
                        // Step-cost overflow, arithmetic overflow, division by zero, or type
                        // mismatch: leave unfolded so runtime error/budget semantics stay exact.
                        _ => Ok(Expr::Binary {
                            op: *op,
                            left: Box::new(l),
                            right: Box::new(r),
                        }),
                    }
                }
                _ => Ok(Expr::Binary {
                    op: *op,
                    left: Box::new(l),
                    right: Box::new(r),
                }),
            }
        }
    }
}

/// Evaluate an expression with a strict logical step budget.
pub fn eval_expr(
    expr: &Expr,
    locals: &BTreeMap<String, ConstVal>,
    step_limit: u64,
) -> (Result<ConstVal, FoldError>, u64) {
    let mut used = 0u64;
    let res = eval_inner(expr, locals, step_limit, &mut used);
    (res, used)
}

fn spend(used: &mut u64, limit: u64, amount: u64) -> Result<(), FoldError> {
    match used.checked_add(amount) {
        Some(next) if next <= limit => {
            *used = next;
            Ok(())
        }
        _ => {
            *used = limit;
            Err(FoldError::StepLimitExceeded)
        }
    }
}

fn eval_inner(
    expr: &Expr,
    locals: &BTreeMap<String, ConstVal>,
    limit: u64,
    used: &mut u64,
) -> Result<ConstVal, FoldError> {
    match expr {
        Expr::Const { value, steps } => {
            spend(used, limit, *steps)?;
            Ok(*value)
        }
        Expr::Local(name) => {
            spend(used, limit, 1)?;
            locals.get(name).copied().ok_or(FoldError::UnknownLocal)
        }
        Expr::Binary { op, left, right } => {
            let lv = eval_inner(left, locals, limit, used)?;
            // Short-circuit evaluation order preserved before evaluating RHS.
            match (*op, lv) {
                (BinOp::And, ConstVal::Bool(false)) => {
                    spend(used, limit, 1)?;
                    return Ok(ConstVal::Bool(false));
                }
                (BinOp::Or, ConstVal::Bool(true)) => {
                    spend(used, limit, 1)?;
                    return Ok(ConstVal::Bool(true));
                }
                _ => {}
            }
            let rv = eval_inner(right, locals, limit, used)?;
            spend(used, limit, 1)?;
            eval_bin_op(*op, lv, rv)
        }
        Expr::Try { body, fallback } => match eval_inner(body, locals, limit, used) {
            Ok(v) => Ok(v),
            // Step limit exhaustion is uncatchable.
            Err(FoldError::StepLimitExceeded) => Err(FoldError::StepLimitExceeded),
            Err(_) => eval_inner(fallback, locals, limit, used),
        },
    }
}

fn map_decimal_error(err: DecimalError) -> FoldError {
    match err {
        DecimalError::DivisionByZero | DecimalError::RemainderByZero => FoldError::DivisionByZero,
        _ => FoldError::Overflow,
    }
}

fn eval_bin_op(op: BinOp, left: ConstVal, right: ConstVal) -> Result<ConstVal, FoldError> {
    match (op, left, right) {
        (BinOp::Add, ConstVal::Number(a), ConstVal::Number(b)) => a
            .checked_add(b)
            .map(ConstVal::Number)
            .map_err(map_decimal_error),
        (BinOp::Sub, ConstVal::Number(a), ConstVal::Number(b)) => a
            .checked_sub(b)
            .map(ConstVal::Number)
            .map_err(map_decimal_error),
        (BinOp::Mul, ConstVal::Number(a), ConstVal::Number(b)) => a
            .checked_mul(b)
            .map(ConstVal::Number)
            .map_err(map_decimal_error),
        (BinOp::Div, ConstVal::Number(a), ConstVal::Number(b)) => a
            .checked_div(b)
            .map(ConstVal::Number)
            .map_err(map_decimal_error),
        (BinOp::Lt, ConstVal::Number(a), ConstVal::Number(b)) => Ok(ConstVal::Bool(a < b)),
        (BinOp::Eq, a, b) => Ok(ConstVal::Bool(a == b)),
        (BinOp::And, ConstVal::Bool(a), ConstVal::Bool(b)) => Ok(ConstVal::Bool(a && b)),
        (BinOp::Or, ConstVal::Bool(a), ConstVal::Bool(b)) => Ok(ConstVal::Bool(a || b)),
        _ => Err(FoldError::TypeMismatch),
    }
}
