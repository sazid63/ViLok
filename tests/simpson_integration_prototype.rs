#![forbid(unsafe_code)]

#[path = "../src/simpson_integration_prototype.rs"]
mod simpson_integration_prototype;

use simpson_integration_prototype::{
    ReversedIntervalPolicy, SimpsonError, SimpsonLimits, simpson_integrate_bounds,
    simpson_integrate_step,
};
use vilok::decimal::{Decimal, DecimalError};

fn dec(s: &str) -> Decimal {
    Decimal::parse(s).unwrap()
}

#[test]
fn integrates_polynomials_up_to_cubic_exactly() {
    let limits = SimpsonLimits::default();

    // f(x) = 3x^2 on [0, 2]: exact integral is x^3 |_0^2 = 8.
    // Samples at x = 0, 0.5, 1.0, 1.5, 2.0: 0, 0.75, 3, 6.75, 12.
    let quad = [dec("0"), dec("0.75"), dec("3"), dec("6.75"), dec("12")];
    let res_quad = simpson_integrate_bounds(
        dec("0"),
        dec("2"),
        &quad,
        4,
        ReversedIntervalPolicy::Reject,
        limits,
    )
    .unwrap();
    assert_eq!(res_quad, dec("8"));

    // f(x) = x^3 on [0, 3]: exact integral is (3^4)/4 = 20.25.
    // Samples at x = 0, 1.5, 3: 0, 3.375, 27.
    let cubic = [dec("0"), dec("3.375"), dec("27")];
    let res_cubic = simpson_integrate_bounds(
        dec("0"),
        dec("3"),
        &cubic,
        4,
        ReversedIntervalPolicy::Reject,
        limits,
    )
    .unwrap();
    assert_eq!(res_cubic, dec("20.25"));

    // Step-based API matches bounds-based API.
    let res_step = simpson_integrate_step(dec("1.5"), &cubic, 4, limits).unwrap();
    assert_eq!(res_step, dec("20.25"));
}

#[test]
fn explicit_rounding_and_decimal_precision() {
    let limits = SimpsonLimits::default();
    // Constant f(x) = 1 on [0, 1] with 3 samples, rounded to 2 places -> 1.
    // f(x) = 0.333... via step=1/3-like span: [0, 1], samples = [0.1, 0.2, 0.4]
    // weighted_sum = 0.1 + 0.8 + 0.4 = 1.3; (1 * 1.3) / 6 = 0.2166666667
    let samples = [dec("0.1"), dec("0.2"), dec("0.4")];
    let r2 = simpson_integrate_bounds(
        dec("0"),
        dec("1"),
        &samples,
        2,
        ReversedIntervalPolicy::Reject,
        limits,
    )
    .unwrap();
    assert_eq!(r2, dec("0.22"));

    let r4 = simpson_integrate_bounds(
        dec("0"),
        dec("1"),
        &samples,
        4,
        ReversedIntervalPolicy::Reject,
        limits,
    )
    .unwrap();
    assert_eq!(r4, dec("0.2167"));
}

#[test]
fn zero_width_and_reversed_interval_policies() {
    let limits = SimpsonLimits::default();
    let samples = [dec("1"), dec("2"), dec("3")];

    let zero_bounds = simpson_integrate_bounds(
        dec("5"),
        dec("5"),
        &samples,
        2,
        ReversedIntervalPolicy::Reject,
        limits,
    )
    .unwrap();
    assert_eq!(zero_bounds, dec("0"));

    let zero_step = simpson_integrate_step(dec("0"), &samples, 2, limits).unwrap();
    assert_eq!(zero_step, dec("0"));

    // Reversed interval rejected by default policy.
    assert_eq!(
        simpson_integrate_bounds(
            dec("3"),
            dec("0"),
            &[dec("0"), dec("3.375"), dec("27")],
            4,
            ReversedIntervalPolicy::Reject,
            limits,
        )
        .unwrap_err(),
        SimpsonError::ReversedInterval
    );

    // Reversed interval under Signed policy negates integral.
    let signed = simpson_integrate_bounds(
        dec("3"),
        dec("0"),
        &[dec("0"), dec("3.375"), dec("27")],
        4,
        ReversedIntervalPolicy::Signed,
        limits,
    )
    .unwrap();
    assert_eq!(signed, dec("-20.25"));
}

#[test]
fn rejects_invalid_sample_counts_spacing_and_precision() {
    let limits = SimpsonLimits::default();

    // Too few samples (0, 1, 2) or even sample count (4 -> 3 intervals, odd).
    for bad in [
        &[][..],
        &[dec("1")][..],
        &[dec("1"), dec("2")][..],
        &[dec("1"), dec("2"), dec("3"), dec("4")][..],
    ] {
        assert_eq!(
            simpson_integrate_bounds(
                dec("0"),
                dec("1"),
                bad,
                2,
                ReversedIntervalPolicy::Reject,
                limits,
            )
            .unwrap_err(),
            SimpsonError::InvalidSampleCount { len: bad.len() }
        );
    }

    // Negative step rejected.
    assert_eq!(
        simpson_integrate_step(dec("-0.5"), &[dec("1"), dec("2"), dec("3")], 2, limits)
            .unwrap_err(),
        SimpsonError::InvalidSpacing
    );

    // Precision > DIVISION_SCALE (10) rejected.
    assert_eq!(
        simpson_integrate_step(dec("1"), &[dec("1"), dec("2"), dec("3")], 11, limits).unwrap_err(),
        SimpsonError::InvalidPrecision {
            places: 11,
            max: 10
        }
    );
}

#[test]
fn enforces_budget_limits_and_checked_overflow() {
    let samples = [dec("1"), dec("2"), dec("3"), dec("4"), dec("5")];

    assert_eq!(
        simpson_integrate_step(
            dec("1"),
            &samples,
            2,
            SimpsonLimits {
                max_samples: 4,
                ..SimpsonLimits::default()
            }
        )
        .unwrap_err(),
        SimpsonError::TooManySamples { len: 5, max: 4 }
    );

    assert_eq!(
        simpson_integrate_step(
            dec("1"),
            &samples,
            2,
            SimpsonLimits {
                max_samples: 10,
                max_work: 10,
            }
        )
        .unwrap_err(),
        SimpsonError::WorkLimitExceeded {
            needed: 14,
            max: 10
        }
    );

    // Overflow in weighted sum is caught cleanly.
    let huge = dec("9000000000000000000");
    assert_eq!(
        simpson_integrate_step(dec("1"), &[huge, huge, huge], 0, SimpsonLimits::default(),)
            .unwrap_err(),
        SimpsonError::Arithmetic(DecimalError::ResultTooLarge)
    );
}
