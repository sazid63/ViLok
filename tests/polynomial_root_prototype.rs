#![forbid(unsafe_code)]

#[path = "../src/polynomial_root_prototype.rs"]
mod polynomial_root_prototype;

use polynomial_root_prototype::{BisectionLimits, RootError, bisect_root};
use vilok::{
    big_decimal_prototype::{Error as BigError, Limits},
    decimal::Decimal,
};

fn d(s: &str) -> Decimal {
    Decimal::parse(s).unwrap()
}

#[test]
fn rational_and_irrational_roots_within_tolerance() {
    let limits = BisectionLimits::default();

    // 2x - 3 = 0 on [0, 2] -> exact 1.5
    let lin = bisect_root(
        &[d("2"), d("-3")],
        d("0"),
        d("2"),
        d("0.0001"),
        4,
        limits,
    )
    .unwrap();
    assert_eq!(lin.root.to_string(), "1.5");
    assert!(lin.exact_zero);

    // x^2 - 2 = 0 on [1, 2] -> sqrt(2) ~= 1.414214
    let sqrt2 = bisect_root(
        &[d("1"), d("0"), d("-2")],
        d("1"),
        d("2"),
        d("0.000001"),
        6,
        limits,
    )
    .unwrap();
    assert_eq!(sqrt2.root.to_string(), "1.414214");
    assert!(!sqrt2.exact_zero);
    assert!(sqrt2.work_used > 0);
}

#[test]
fn endpoint_and_repeated_roots_handled_cleanly() {
    let limits = BisectionLimits::default();

    // Endpoint root at left and right (even when multiplicity is even: (x - 1)^2 = x^2 - 2x + 1).
    let sq = [d("1"), d("-2"), d("1")];
    let left = bisect_root(&sq, d("1"), d("3"), d("0.001"), 3, limits).unwrap();
    assert_eq!(left.root.to_string(), "1");
    assert_eq!(left.iterations, 0);
    assert!(left.exact_zero);

    let right = bisect_root(&sq, d("0"), d("1"), d("0.001"), 3, limits).unwrap();
    assert_eq!(right.root.to_string(), "1");
    assert_eq!(right.iterations, 0);

    // Odd-multiplicity repeated root (x - 1)^3 = x^3 - 3x^2 + 3x - 1 on [0, 3].
    let cube = [d("1"), d("-3"), d("3"), d("-1")];
    let res = bisect_root(&cube, d("0"), d("3"), d("0.0001"), 4, limits).unwrap();
    assert_eq!(res.root.to_string(), "1");
}

#[test]
fn rejects_unbracketed_invalid_inputs_and_resource_limits() {
    let limits = BisectionLimits::default();

    // Unbracketed even root (x - 1)^2 on [0, 2] has no sign change.
    assert_eq!(
        bisect_root(
            &[d("1"), d("-2"), d("1")],
            d("0"),
            d("2"),
            d("0.01"),
            2,
            limits,
        ),
        Err(RootError::NoSignChange)
    );

    // Root exists outside [2, 3] for x - 1, not inside.
    assert_eq!(
        bisect_root(&[d("1"), d("-1")], d("2"), d("3"), d("0.01"), 2, limits),
        Err(RootError::NoSignChange)
    );

    assert_eq!(
        bisect_root(&[], d("0"), d("1"), d("0.01"), 2, limits),
        Err(RootError::EmptyCoefficients)
    );
    assert_eq!(
        bisect_root(&[d("1"), d("0")], d("2"), d("1"), d("0.01"), 2, limits),
        Err(RootError::InvalidInterval)
    );
    assert_eq!(
        bisect_root(&[d("1"), d("0")], d("-1"), d("1"), d("0"), 2, limits),
        Err(RootError::InvalidTolerance)
    );

    // Iteration cap and cumulative work limit.
    let iter_cap = BisectionLimits {
        max_iterations: 2,
        ..limits
    };
    assert_eq!(
        bisect_root(
            &[d("1"), d("0"), d("-2")],
            d("1"),
            d("2"),
            d("0.0001"),
            4,
            iter_cap,
        ),
        Err(RootError::IterationLimit)
    );

    let work_cap = BisectionLimits {
        big: Limits {
            digits: 64,
            places: 32,
            work: 50,
        },
        ..limits
    };
    assert_eq!(
        bisect_root(
            &[d("1"), d("0"), d("-2")],
            d("1"),
            d("2"),
            d("0.0001"),
            4,
            work_cap,
        ),
        Err(RootError::Big(BigError::WorkLimit))
    );
}
