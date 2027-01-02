#![forbid(unsafe_code)]

#[path = "../src/constant_fold_prototype.rs"]
mod constant_fold_prototype;

use std::borrow::Cow;
use std::collections::BTreeMap;

use constant_fold_prototype::{
    BinOp, ConstVal, Expr, FoldError, FoldLimitError, FoldLimits, HARD_MAX_FOLD_DEPTH, eval_expr,
    fold_expr, fold_expr_with_limits,
};
use vilok::decimal::Decimal;

fn dec(s: &str) -> Decimal {
    Decimal::parse(s).unwrap()
}

fn assert_equivalent(expr: &Expr, locals: &BTreeMap<String, ConstVal>, limit: u64) {
    let folded = fold_expr(expr);
    let orig = eval_expr(expr, locals, limit);
    let opt = eval_expr(&folded, locals, limit);
    assert_eq!(orig, opt, "mismatch for expr={expr:?}, folded={folded:?}");
}

#[test]
fn folds_pure_arithmetic_and_preserves_step_budget() {
    let expr = Expr::binary(
        BinOp::Add,
        Expr::binary(BinOp::Mul, Expr::int(6), Expr::int(7)),
        Expr::int(3),
    );
    let folded = fold_expr(&expr);
    assert_eq!(
        folded.as_ref(),
        &Expr::Const {
            value: ConstVal::Number(Decimal::from(45)),
            steps: 5,
        }
    );
    let locals = BTreeMap::new();
    assert_equivalent(&expr, &locals, 100);
    // Exact boundary: 5 steps succeed, 4 steps fail identically.
    assert_equivalent(&expr, &locals, 5);
    assert_equivalent(&expr, &locals, 4);
}

#[test]
fn fractional_division_and_rounding_match_vilok_decimal() {
    let locals = BTreeMap::new();

    // Exact fraction: 1 / 2 == 0.5 (never truncated to 0).
    let half = Expr::binary(BinOp::Div, Expr::int(1), Expr::int(2));
    assert_eq!(
        fold_expr(&half).as_ref(),
        &Expr::Const {
            value: ConstVal::Number(dec("0.5")),
            steps: 3,
        }
    );
    assert_equivalent(&half, &locals, 100);

    // Repeating decimal rounded to DIVISION_SCALE (10 places), ties away from zero.
    let one_third = Expr::binary(BinOp::Div, Expr::int(1), Expr::int(3));
    assert_eq!(
        fold_expr(&one_third).as_ref(),
        &Expr::Const {
            value: ConstVal::Number(dec("0.3333333333")),
            steps: 3,
        }
    );
    assert_equivalent(&one_third, &locals, 100);

    let two_thirds = Expr::binary(BinOp::Div, Expr::int(2), Expr::int(3));
    assert_eq!(
        fold_expr(&two_thirds).as_ref(),
        &Expr::Const {
            value: ConstVal::Number(dec("0.6666666667")),
            steps: 3,
        }
    );
    assert_equivalent(&two_thirds, &locals, 100);

    // Exact decimal arithmetic with non-integer operands.
    let price = Expr::binary(
        BinOp::Add,
        Expr::decimal(dec("0.1")),
        Expr::decimal(dec("0.2")),
    );
    assert_eq!(
        fold_expr(&price).as_ref(),
        &Expr::Const {
            value: ConstVal::Number(dec("0.3")),
            steps: 3,
        }
    );
    assert_equivalent(&price, &locals, 100);
}

#[test]
fn mixed_constant_and_dynamic_expression_is_equivalent() {
    let expr = Expr::binary(
        BinOp::Add,
        Expr::binary(BinOp::Mul, Expr::int(2), Expr::int(5)),
        Expr::local("x"),
    );
    let mut locals = BTreeMap::new();
    locals.insert("x".to_string(), ConstVal::Number(Decimal::from(11)));

    let folded = fold_expr(&expr);
    assert!(matches!(folded.as_ref(), Expr::Binary { .. }));
    assert_equivalent(&expr, &locals, 100);
    assert_eq!(
        eval_expr(&folded, &locals, 100).0,
        Ok(ConstVal::Number(Decimal::from(21)))
    );
}

#[test]
fn overflow_and_division_by_zero_inside_try_remain_unfolded() {
    let locals = BTreeMap::new();
    let div_zero = Expr::try_expr(
        Expr::binary(BinOp::Div, Expr::int(10), Expr::int(0)),
        Expr::int(99),
    );
    let folded_div = fold_expr(&div_zero);
    assert_eq!(folded_div.as_ref(), &div_zero);
    assert_eq!(
        eval_expr(&folded_div, &locals, 100).0,
        Ok(ConstVal::Number(Decimal::from(99)))
    );
    assert_equivalent(&div_zero, &locals, 100);

    let overflow = Expr::binary(BinOp::Add, Expr::int(i64::MAX), Expr::int(1));
    let folded_ov = fold_expr(&overflow);
    assert_eq!(folded_ov.as_ref(), &overflow);
    assert_eq!(
        eval_expr(&folded_ov, &locals, 100).0,
        Err(FoldError::Overflow)
    );
    assert_equivalent(&overflow, &locals, 100);
}

#[test]
fn step_cost_overflow_leaves_expression_unfolded() {
    let huge = Expr::Const {
        value: ConstVal::Number(Decimal::from(1)),
        steps: u64::MAX,
    };
    let expr = Expr::binary(BinOp::Add, huge, Expr::int(2));
    assert_eq!(fold_expr(&expr).as_ref(), &expr);
}

#[test]
fn fold_respects_depth_and_node_limits() {
    let deep = Expr::binary(
        BinOp::Add,
        Expr::binary(BinOp::Add, Expr::int(1), Expr::int(2)),
        Expr::int(3),
    );
    assert_eq!(
        fold_expr_with_limits(
            &deep,
            FoldLimits {
                max_depth: 2,
                max_nodes: 100,
            },
        ),
        Err(FoldLimitError::DepthExceeded)
    );

    assert_eq!(
        fold_expr_with_limits(
            &deep,
            FoldLimits {
                max_depth: 64,
                max_nodes: 2,
            },
        ),
        Err(FoldLimitError::NodeLimitExceeded)
    );

    // Exact boundary: 5 nodes fits in max_nodes: 5 and folds cleanly.
    assert_eq!(
        fold_expr_with_limits(
            &deep,
            FoldLimits {
                max_depth: 3,
                max_nodes: 5,
            },
        ),
        Ok(Expr::Const {
            value: ConstVal::Number(Decimal::from(6)),
            steps: 5,
        })
    );
}

#[test]
fn hard_depth_ceiling_refuses_even_with_unbounded_caller_limits() {
    let mut expr = Expr::int(1);
    for _ in 0..HARD_MAX_FOLD_DEPTH {
        expr = Expr::binary(BinOp::Add, expr, Expr::int(1));
    }
    let res = fold_expr_with_limits(
        &expr,
        FoldLimits {
            max_depth: usize::MAX,
            max_nodes: usize::MAX,
        },
    );
    assert_eq!(res, Err(FoldLimitError::DepthExceeded));
    assert!(matches!(fold_expr(&expr), Cow::Borrowed(_)));
}

#[test]
fn short_circuit_order_and_step_cost_are_preserved() {
    let locals = BTreeMap::new();
    // false AND (1 / 0) must not evaluate RHS and must return false in 2 steps.
    let short_and = Expr::binary(
        BinOp::And,
        Expr::boolean(false),
        Expr::binary(BinOp::Div, Expr::int(1), Expr::int(0)),
    );
    assert_equivalent(&short_and, &locals, 100);
    assert_eq!(
        eval_expr(&fold_expr(&short_and), &locals, 100),
        (Ok(ConstVal::Bool(false)), 2)
    );

    // true OR (1 / 0) must not evaluate RHS.
    let short_or = Expr::binary(
        BinOp::Or,
        Expr::boolean(true),
        Expr::binary(BinOp::Div, Expr::int(1), Expr::int(0)),
    );
    assert_equivalent(&short_or, &locals, 100);
    assert_eq!(
        eval_expr(&fold_expr(&short_or), &locals, 100),
        (Ok(ConstVal::Bool(true)), 2)
    );
}

#[test]
fn sub_lt_eq_and_underflow_are_handled_exactly() {
    let locals = BTreeMap::new();
    let cmp = Expr::binary(
        BinOp::Eq,
        Expr::binary(
            BinOp::Lt,
            Expr::binary(BinOp::Sub, Expr::int(10), Expr::int(4)),
            Expr::int(7),
        ),
        Expr::boolean(true),
    );
    assert_equivalent(&cmp, &locals, 100);
    assert_eq!(
        eval_expr(&fold_expr(&cmp), &locals, 100).0,
        Ok(ConstVal::Bool(true))
    );

    let underflow = Expr::binary(BinOp::Sub, Expr::int(i64::MIN), Expr::int(1));
    assert_eq!(fold_expr(&underflow).as_ref(), &underflow);
    assert_eq!(
        eval_expr(&underflow, &locals, 100).0,
        Err(FoldError::Overflow)
    );
}
