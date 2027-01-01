#![forbid(unsafe_code)]

#[path = "../src/piecewise_resample_prototype.rs"]
mod piecewise_resample_prototype;

use piecewise_resample_prototype::{
    BoundaryPolicy, DuplicatePolicy, ResampleError, ResampleLimits, ResampleSpec, SamplePoint,
    resample,
};
use vilok::decimal::Decimal;

fn d(s: &str) -> Decimal {
    Decimal::parse(s).unwrap()
}

fn pt(x: &str, y: &str) -> SamplePoint {
    SamplePoint { x: d(x), y: d(y) }
}

#[test]
fn temperature_series_decreasing_slopes_knots_fractional_and_repeated_queries() {
    let series = vec![
        pt("0", "20.0"),
        pt("2", "24.0"),
        pt("6", "16.0"), // decreasing slope: -2.0 per unit
        pt("10", "16.0"),
    ];
    let queries = vec![
        d("0"),   // exact left endpoint
        d("1"),   // midpoint on rising slope -> 22
        d("3.5"), // fractional on decreasing slope -> 24 + (-8)*(1.5/4) = 21
        d("6"),   // exact interior knot -> 16.0
        d("3.5"), // repeated query -> 21
        d("10"),  // exact right endpoint -> 16.0
    ];

    let spec = ResampleSpec {
        boundary_policy: BoundaryPolicy::Error,
        duplicate_policy: DuplicatePolicy::Reject,
        output_places: 4,
        limits: ResampleLimits::default(),
    };

    let res = resample(&series, &queries, &spec).unwrap();
    assert_eq!(
        res.values,
        vec![d("20.0"), d("22"), d("21"), d("16.0"), d("21"), d("16.0")]
    );
}

#[test]
fn boundary_clamp_vs_error_and_duplicate_policies() {
    let series = vec![pt("1", "10"), pt("1", "12"), pt("3", "20")];

    let dup_err = resample(
        &series,
        &[d("2")],
        &ResampleSpec {
            boundary_policy: BoundaryPolicy::Error,
            duplicate_policy: DuplicatePolicy::Reject,
            output_places: 2,
            limits: ResampleLimits::default(),
        },
    )
    .unwrap_err();
    assert!(matches!(
        dup_err,
        ResampleError::DuplicateCoordinate { index: 1, .. }
    ));

    let clamped = resample(
        &series,
        &[d("0"), d("2"), d("5")],
        &ResampleSpec {
            boundary_policy: BoundaryPolicy::Clamp,
            duplicate_policy: DuplicatePolicy::KeepLast,
            output_places: 2,
            limits: ResampleLimits::default(),
        },
    )
    .unwrap();
    assert_eq!(clamped.values, vec![d("12"), d("16"), d("20")]);

    let oob = resample(
        &series,
        &[d("5")],
        &ResampleSpec {
            boundary_policy: BoundaryPolicy::Error,
            duplicate_policy: DuplicatePolicy::KeepFirst,
            output_places: 2,
            limits: ResampleLimits::default(),
        },
    )
    .unwrap_err();
    assert!(matches!(
        oob,
        ResampleError::OutOfDomain { query_index: 0, .. }
    ));
}

#[test]
fn malformed_input_and_budget_exhaustion() {
    let spec = ResampleSpec {
        boundary_policy: BoundaryPolicy::Error,
        duplicate_policy: DuplicatePolicy::Reject,
        output_places: 2,
        limits: ResampleLimits::default(),
    };

    assert_eq!(
        resample(&[], &[d("1")], &spec).unwrap_err(),
        ResampleError::EmptySeries
    );
    assert_eq!(
        resample(&[pt("5", "1"), pt("2", "2")], &[d("3")], &spec).unwrap_err(),
        ResampleError::UnsortedPoints { index: 1 }
    );

    let exhausted = resample(
        &[pt("0", "0"), pt("10", "100")],
        &[d("1"), d("2"), d("3")],
        &ResampleSpec {
            limits: ResampleLimits {
                max_points: 10,
                max_queries: 10,
                max_work: 3,
            },
            ..spec
        },
    )
    .unwrap_err();
    assert!(matches!(exhausted, ResampleError::LimitExceeded(_)));
}
