#![forbid(unsafe_code)]

#[path = "../src/interval_set_ops_prototype.rs"]
mod interval_set_ops_prototype;

use interval_set_ops_prototype::{
    Interval, IntervalSetError, IntervalSetLimits, OperandSide, difference_decimals,
    intersect_decimals,
};
use vilok::decimal::Decimal;

fn dec(s: &str) -> Decimal {
    Decimal::parse(s).unwrap()
}

fn iv(start: &str, end: &str) -> Interval<Decimal> {
    Interval {
        start: dec(start),
        end: dec(end),
    }
}

#[test]
fn nested_and_fragmented_intervals_with_input_immutability() {
    let lhs = vec![iv("10", "20"), iv("0", "10"), iv("25", "30")];
    let rhs = vec![iv("2", "5"), iv("8", "12"), iv("15", "18"), iv("28", "35")];
    let lhs_snapshot = lhs.clone();
    let rhs_snapshot = rhs.clone();

    let limits = IntervalSetLimits::default();
    let inter = intersect_decimals(&lhs, &rhs, limits).unwrap();
    assert_eq!(
        inter,
        vec![iv("2", "5"), iv("8", "12"), iv("15", "18"), iv("28", "30")]
    );

    let diff = difference_decimals(&lhs, &rhs, limits).unwrap();
    assert_eq!(
        diff,
        vec![
            iv("0", "2"),
            iv("5", "8"),
            iv("12", "15"),
            iv("18", "20"),
            iv("25", "28"),
        ]
    );

    // Inputs remain immutable.
    assert_eq!(lhs, lhs_snapshot);
    assert_eq!(rhs, rhs_snapshot);
}

#[test]
fn touching_endpoints_distinguished_from_overlapping() {
    let limits = IntervalSetLimits::default();
    let a = [iv("0", "5")];
    let b = [iv("5", "10")];

    // Half-open [0, 5) and [5, 10) touch at 5 without overlapping.
    assert!(intersect_decimals(&a, &b, limits).unwrap().is_empty());
    assert_eq!(difference_decimals(&a, &b, limits).unwrap(), vec![iv("0", "5")]);
    assert_eq!(difference_decimals(&b, &a, limits).unwrap(), vec![iv("5", "10")]);
}

#[test]
fn empty_operands_and_empty_intervals() {
    let limits = IntervalSetLimits::default();
    let non_empty = [iv("1", "4")];
    let degenerate = [iv("2", "2")];

    assert!(intersect_decimals(&[], &non_empty, limits).unwrap().is_empty());
    assert!(intersect_decimals(&non_empty, &[], limits).unwrap().is_empty());
    assert!(intersect_decimals(&non_empty, &degenerate, limits).unwrap().is_empty());

    assert!(difference_decimals(&[], &non_empty, limits).unwrap().is_empty());
    assert_eq!(
        difference_decimals(&non_empty, &[], limits).unwrap(),
        vec![iv("1", "4")]
    );
    assert_eq!(
        difference_decimals(&non_empty, &degenerate, limits).unwrap(),
        vec![iv("1", "4")]
    );
}

#[test]
fn invalid_reversed_endpoints_are_rejected() {
    let limits = IntervalSetLimits::default();
    let valid = [iv("0", "10")];
    let bad = [iv("0", "1"), iv("5", "3")];

    assert_eq!(
        intersect_decimals(&bad, &valid, limits).unwrap_err(),
        IntervalSetError::ReversedInterval {
            side: OperandSide::Left,
            index: 1,
        }
    );
    assert_eq!(
        difference_decimals(&valid, &bad, limits).unwrap_err(),
        IntervalSetError::ReversedInterval {
            side: OperandSide::Right,
            index: 1,
        }
    );
}

#[test]
fn exact_decimal_boundaries_canonicalize_consistently() {
    let limits = IntervalSetLimits::default();
    let lhs = [iv("-0.0", "1.2500")];
    let rhs = [iv("0.1", "0.10"), iv("0.25", "1.25"), iv("1.250", "2.0")];

    assert_eq!(
        intersect_decimals(&lhs, &rhs, limits).unwrap(),
        vec![iv("0.25", "1.25")]
    );
    assert_eq!(
        difference_decimals(&lhs, &rhs, limits).unwrap(),
        vec![iv("0", "0.25")]
    );
}

#[test]
fn adversarial_output_growth_and_work_caps() {
    // 1 large interval minus 10 disjoint cuts produces 11 output fragments.
    let lhs = [iv("0", "100")];
    let mut rhs = Vec::new();
    for k in 0..10 {
        let start = (k * 10 + 1).to_string();
        let end = (k * 10 + 2).to_string();
        rhs.push(iv(&start, &end));
    }

    let capped_out = IntervalSetLimits {
        max_output_intervals: 10,
        ..IntervalSetLimits::default()
    };
    assert_eq!(
        difference_decimals(&lhs, &rhs, capped_out).unwrap_err(),
        IntervalSetError::OutputLimit { max: 10 }
    );

    let enough_out = IntervalSetLimits {
        max_output_intervals: 11,
        ..IntervalSetLimits::default()
    };
    assert_eq!(difference_decimals(&lhs, &rhs, enough_out).unwrap().len(), 11);

    let capped_work = IntervalSetLimits {
        max_work: 5,
        ..IntervalSetLimits::default()
    };
    assert!(matches!(
        intersect_decimals(&lhs, &rhs, capped_work).unwrap_err(),
        IntervalSetError::WorkLimit { .. }
    ));

    let capped_in = IntervalSetLimits {
        max_intervals: 5,
        ..IntervalSetLimits::default()
    };
    assert_eq!(
        intersect_decimals(&lhs, &rhs, capped_in).unwrap_err(),
        IntervalSetError::TooManyIntervals {
            side: OperandSide::Right,
            len: 10,
            max: 5,
        }
    );
}
