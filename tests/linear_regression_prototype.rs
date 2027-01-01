#![forbid(unsafe_code)]

#[path = "../src/linear_regression_prototype.rs"]
mod linear_regression_prototype;

use linear_regression_prototype::{
    DataPoint, Decimal, RegressionError, RegressionLimits, RoundingMode, fit_linear_regression,
};

fn pt(x: i128, y: i128) -> DataPoint {
    DataPoint {
        x: Decimal::from_int(x),
        y: Decimal::from_int(y),
    }
}

#[test]
fn perfect_positive_and_negative_lines_have_zero_residuals() {
    let pos = vec![pt(0, 1), pt(1, 3), pt(2, 5), pt(3, 7)];
    let res = fit_linear_regression(
        &pos,
        RoundingMode::HalfAwayFromZero,
        &RegressionLimits {
            output_scale: 2,
            ..RegressionLimits::default()
        },
    )
    .unwrap();
    assert_eq!(res.n, 4);
    assert_eq!(res.slope, Decimal::new(200, 2).unwrap());
    assert_eq!(res.intercept, Decimal::new(100, 2).unwrap());
    assert_eq!(res.sse, Decimal::new(0, 2).unwrap());
    assert_eq!(res.mse, Decimal::new(0, 2).unwrap());
    assert!(res.residuals.iter().all(|r| r.mantissa == 0));
    assert!(res.work_units > 0);

    let neg = vec![pt(-2, 10), pt(0, 4), pt(2, -2)];
    let res_neg = fit_linear_regression(
        &neg,
        RoundingMode::HalfToEven,
        &RegressionLimits {
            output_scale: 2,
            ..RegressionLimits::default()
        },
    )
    .unwrap();
    assert_eq!(res_neg.slope, Decimal::new(-300, 2).unwrap());
    assert_eq!(res_neg.intercept, Decimal::new(400, 2).unwrap());
    assert_eq!(res_neg.sse.mantissa, 0);
}

#[test]
fn offset_and_scaled_decimal_inputs_with_mixed_signs() {
    // y = 2*x + 1 shifted by x+1000, y+5000 using decimal scale 1.
    let pts = vec![
        DataPoint {
            x: Decimal::new(9995, 1).unwrap(),
            y: Decimal::new(70000, 1).unwrap(),
        },
        DataPoint {
            x: Decimal::new(10005, 1).unwrap(),
            y: Decimal::new(70020, 1).unwrap(),
        },
        DataPoint {
            x: Decimal::new(10015, 1).unwrap(),
            y: Decimal::new(70040, 1).unwrap(),
        },
    ];
    let res = fit_linear_regression(
        &pts,
        RoundingMode::HalfToEven,
        &RegressionLimits {
            output_scale: 2,
            ..RegressionLimits::default()
        },
    )
    .unwrap();
    assert_eq!(res.slope, Decimal::new(200, 2).unwrap());
    assert_eq!(res.intercept, Decimal::new(500100, 2).unwrap());
}

#[test]
fn residual_rounding_and_error_cases() {
    // Insufficient samples
    assert_eq!(
        fit_linear_regression(
            &[],
            RoundingMode::HalfAwayFromZero,
            &RegressionLimits::default()
        ),
        Err(RegressionError::InsufficientSamples { found: 0 })
    );
    assert_eq!(
        fit_linear_regression(
            &[pt(1, 2)],
            RoundingMode::HalfAwayFromZero,
            &RegressionLimits::default()
        ),
        Err(RegressionError::InsufficientSamples { found: 1 })
    );

    // Constant predictor
    assert_eq!(
        fit_linear_regression(
            &[pt(5, 1), pt(5, 2), pt(5, 3)],
            RoundingMode::HalfAwayFromZero,
            &RegressionLimits::default()
        ),
        Err(RegressionError::ConstantPredictor)
    );

    // Non-collinear points producing exact half-tie rounding on slope/residuals
    let pts = vec![pt(0, 0), pt(1, 0), pt(2, 1)];
    let res = fit_linear_regression(
        &pts,
        RoundingMode::HalfAwayFromZero,
        &RegressionLimits {
            output_scale: 1,
            ..RegressionLimits::default()
        },
    )
    .unwrap();
    assert_eq!(res.slope, Decimal::new(5, 1).unwrap());
    assert_eq!(res.intercept, Decimal::new(-2, 1).unwrap());
    assert_eq!(res.residuals.len(), 3);
}

#[test]
fn enforces_sample_work_scale_and_overflow_limits() {
    let pts = vec![pt(0, 0), pt(1, 1), pt(2, 2)];
    assert_eq!(
        fit_linear_regression(
            &pts,
            RoundingMode::HalfAwayFromZero,
            &RegressionLimits {
                max_samples: 2,
                ..RegressionLimits::default()
            }
        ),
        Err(RegressionError::SampleLimitExceeded {
            found: 3,
            max_samples: 2,
        })
    );
    assert_eq!(
        fit_linear_regression(
            &pts,
            RoundingMode::HalfAwayFromZero,
            &RegressionLimits {
                max_work: 2,
                ..RegressionLimits::default()
            }
        ),
        Err(RegressionError::WorkLimitExceeded { max_work: 2 })
    );
    assert_eq!(
        fit_linear_regression(
            &pts,
            RoundingMode::HalfAwayFromZero,
            &RegressionLimits {
                output_scale: 99,
                ..RegressionLimits::default()
            }
        ),
        Err(RegressionError::InvalidScale {
            scale: 99,
            max_scale: 12,
        })
    );

    let overflow_pts = vec![pt(0, 0), pt(i128::MAX, 1)];
    assert_eq!(
        fit_linear_regression(
            &overflow_pts,
            RoundingMode::HalfAwayFromZero,
            &RegressionLimits::default()
        ),
        Err(RegressionError::ArithmeticOverflow)
    );
}
