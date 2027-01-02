#![forbid(unsafe_code)]

#[path = "../src/pair_stats_prototype.rs"]
mod pair_stats_prototype;

use pair_stats_prototype::{CovarianceKind, PairStatsError, covariance, pearson_correlation};
use vilok::{
    big_decimal_prototype::{Error as BigError, Limits},
    decimal::Decimal,
};

fn nums(xs: &[&str]) -> Vec<Decimal> {
    xs.iter().map(|s| Decimal::parse(s).unwrap()).collect()
}

#[test]
fn population_vs_sample_covariance_and_translation_scaling() {
    let limits = Limits::default();
    let x = nums(&["1", "2", "3", "4"]);
    let y = nums(&["2", "4", "6", "8"]);

    let (pop, work_p) = covariance(&x, &y, CovarianceKind::Population, 4, limits).unwrap();
    let (samp, work_s) = covariance(&x, &y, CovarianceKind::Sample, 4, limits).unwrap();
    assert!(work_p > 0 && work_s > 0);
    assert_eq!(pop.to_string(), "2.5");
    assert_eq!(samp.to_string(), "3.3333");

    // Single-point population covariance is 0; sample covariance is undefined.
    let one_x = nums(&["5.5"]);
    let one_y = nums(&["-2.25"]);
    assert_eq!(
        covariance(&one_x, &one_y, CovarianceKind::Population, 2, limits)
            .unwrap()
            .0
            .to_string(),
        "0"
    );
    assert_eq!(
        covariance(&one_x, &one_y, CovarianceKind::Sample, 2, limits),
        Err(PairStatsError::InsufficientPoints)
    );
}

#[test]
fn correlation_signs_zero_and_affine_invariance() {
    let limits = Limits::default();
    let x = nums(&["1.5", "2.5", "3.5", "4.5"]);
    let y_pos = nums(&["3", "5", "7", "9"]);
    let y_neg = nums(&["-3", "-5", "-7", "-9"]);
    let y_zero = nums(&["1", "-1", "-1", "1"]);

    assert_eq!(
        pearson_correlation(&x, &y_pos, 6, limits)
            .unwrap()
            .0
            .to_string(),
        "1"
    );
    assert_eq!(
        pearson_correlation(&x, &y_neg, 6, limits)
            .unwrap()
            .0
            .to_string(),
        "-1"
    );
    assert_eq!(
        pearson_correlation(&x, &y_zero, 6, limits)
            .unwrap()
            .0
            .to_string(),
        "0"
    );

    // Non-trivial correlation invariant under translation (+1000) and positive scaling (*10).
    let a = nums(&["1", "2", "3", "4"]);
    let b = nums(&["1", "3", "2", "5"]);
    let a_t = nums(&["1010", "1020", "1030", "1040"]);
    let b_t = nums(&["2010", "2030", "2020", "2050"]);
    let (r1, _) = pearson_correlation(&a, &b, 6, limits).unwrap();
    let (r2, _) = pearson_correlation(&a_t, &b_t, 6, limits).unwrap();
    assert_eq!(r1, r2);
    assert_eq!(r1.to_string(), "0.831522");
}

#[test]
fn rejects_invalid_lengths_constant_data_overflow_and_work_limits() {
    let limits = Limits::default();
    let x = nums(&["1", "2", "3"]);
    let y_short = nums(&["1", "2"]);
    let constant = nums(&["4.2", "4.2", "4.2"]);

    assert_eq!(
        covariance(&x, &y_short, CovarianceKind::Population, 2, limits),
        Err(PairStatsError::LengthMismatch)
    );
    assert_eq!(
        pearson_correlation(&x, &y_short, 4, limits),
        Err(PairStatsError::LengthMismatch)
    );
    assert_eq!(
        covariance(&[], &[], CovarianceKind::Population, 2, limits),
        Err(PairStatsError::InsufficientPoints)
    );
    assert_eq!(
        pearson_correlation(&x, &constant, 4, limits),
        Err(PairStatsError::UndefinedCorrelation)
    );
    assert_eq!(
        pearson_correlation(&constant, &x, 4, limits),
        Err(PairStatsError::UndefinedCorrelation)
    );

    // Checked digit limit (overflow) and cumulative work limit.
    let tight_digits = Limits {
        digits: 4,
        places: 8,
        work: 100_000,
    };
    let big = nums(&["100", "200"]);
    assert_eq!(
        covariance(&big, &big, CovarianceKind::Sample, 2, tight_digits),
        Err(PairStatsError::Big(BigError::DigitLimit))
    );

    let tight_work = Limits {
        digits: 64,
        places: 32,
        work: 20,
    };
    assert_eq!(
        pearson_correlation(&x, &nums(&["2", "5", "4"]), 4, tight_work),
        Err(PairStatsError::Big(BigError::WorkLimit))
    );
}
