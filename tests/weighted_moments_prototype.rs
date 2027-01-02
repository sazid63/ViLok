#![forbid(unsafe_code)]

#[path = "../src/weighted_moments_prototype.rs"]
mod weighted_moments_prototype;

use weighted_moments_prototype::rational_fraction_prototype::{
    Error as FractionError, Fraction, Limits as FractionLimits,
};
use weighted_moments_prototype::{WeightedMoments, WeightedMomentsError, WeightedMomentsLimits};

fn limits() -> WeightedMomentsLimits {
    WeightedMomentsLimits::default()
}

fn frac(numerator: i64, denominator: i64) -> Fraction {
    Fraction::new(numerator, denominator, limits().fraction).expect("valid fixture fraction")
}

fn whole(numerator: i64) -> Fraction {
    frac(numerator, 1)
}

/// `(value, weight)` pairs from `(value, weight)` whole-number tuples.
fn pairs(data: &[(i64, i64)]) -> Vec<(Fraction, Fraction)> {
    data.iter()
        .map(|&(value, weight)| (whole(value), whole(weight)))
        .collect()
}

fn summarize(data: &[(i64, i64)]) -> WeightedMoments {
    WeightedMoments::summarize(&pairs(data), limits()).expect("valid fixture data")
}

// Weighted classroom results, split into three partitions.
// Whole set: W = 11, S = 850, Q = 69100,
// mean = 850/11, population variance = 37600/121, sample = 3760/11.
const PART_A: &[(i64, i64)] = &[(70, 2), (80, 1)];
const PART_B: &[(i64, i64)] = &[(90, 3), (60, 1)];
const PART_C: &[(i64, i64)] = &[(100, 2), (50, 2)];

#[test]
fn classroom_fixture_matches_hand_worked_totals() {
    let all: Vec<(i64, i64)> = [PART_A, PART_B, PART_C].concat();
    let summary = summarize(&all);
    assert_eq!(summary.observations(), 6);
    assert_eq!(summary.total_weight(), whole(11));
    assert_eq!(summary.weighted_sum(), whole(850));
    assert_eq!(summary.weighted_square_sum(), whole(69_100));
    assert_eq!(summary.mean(limits()).unwrap(), frac(850, 11));
    assert_eq!(
        summary.population_variance(limits()).unwrap(),
        frac(37_600, 121)
    );
    assert_eq!(summary.sample_variance(limits()).unwrap(), frac(3_760, 11));
}

#[test]
fn every_merge_order_matches_the_whole_set() {
    let parts = [summarize(PART_A), summarize(PART_B), summarize(PART_C)];
    let all: Vec<(i64, i64)> = [PART_A, PART_B, PART_C].concat();
    let expected = summarize(&all);
    // All six orders, both groupings: exact addition cannot drift.
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let [a, b, c] = order.map(|i| parts[i]);
        let left = a.merge(b, limits()).unwrap().merge(c, limits()).unwrap();
        let right = a.merge(b.merge(c, limits()).unwrap(), limits()).unwrap();
        assert_eq!(left, expected, "order {order:?} left grouping");
        assert_eq!(right, expected, "order {order:?} right grouping");
        assert_eq!(left.mean(limits()).unwrap(), frac(850, 11));
        assert_eq!(
            left.population_variance(limits()).unwrap(),
            frac(37_600, 121)
        );
    }
}

#[test]
fn fractional_weights_stay_exact_across_partitions() {
    // (10, 1/2) and (20, 1/2): W = 1, S = 15, Q = 250, mean 15, var 25.
    let left = WeightedMoments::summarize(&[(whole(10), frac(1, 2))], limits()).unwrap();
    let right = WeightedMoments::summarize(&[(whole(20), frac(1, 2))], limits()).unwrap();
    let merged = left.merge(right, limits()).unwrap();
    assert_eq!(merged.total_weight(), whole(1));
    assert_eq!(merged.weighted_sum(), whole(15));
    assert_eq!(merged.weighted_square_sum(), whole(250));
    assert_eq!(merged.mean(limits()).unwrap(), whole(15));
    assert_eq!(merged.population_variance(limits()).unwrap(), whole(25));
    // Total weight is exactly 1, so the sample figure is undefined.
    assert_eq!(
        merged.sample_variance(limits()),
        Err(WeightedMomentsError::InsufficientWeight)
    );
}

#[test]
fn thirds_do_not_accumulate_rounding_error() {
    // Three partitions of weight 1/3 each at values 1, 2, 3:
    // W = 1, S = 2, Q = 14/3, mean = 2, population variance = 2/3.
    let mut merged = WeightedMoments::empty();
    for value in [1, 2, 3] {
        let part = WeightedMoments::summarize(&[(whole(value), frac(1, 3))], limits()).unwrap();
        merged = merged.merge(part, limits()).unwrap();
    }
    assert_eq!(merged.total_weight(), whole(1));
    assert_eq!(merged.weighted_sum(), whole(2));
    assert_eq!(merged.weighted_square_sum(), frac(14, 3));
    assert_eq!(merged.mean(limits()).unwrap(), whole(2));
    assert_eq!(merged.population_variance(limits()).unwrap(), frac(2, 3));
}

#[test]
fn zero_weights_count_as_observations_but_contribute_nothing() {
    let summary = summarize(&[(70, 2), (999, 0), (80, 1)]);
    assert_eq!(summary.observations(), 3);
    assert_eq!(summary.total_weight(), whole(3));
    assert_eq!(summary.weighted_sum(), whole(220));
    assert_eq!(
        summary,
        summarize(&[(70, 2), (80, 1)])
            .add(whole(999), whole(0), limits())
            .unwrap()
    );
}

#[test]
fn empty_and_zero_total_summaries_have_no_mean_or_variance() {
    for summary in [WeightedMoments::empty(), summarize(&[(5, 0), (7, 0)])] {
        assert_eq!(summary.total_weight(), whole(0));
        assert_eq!(summary.weighted_sum(), whole(0));
        assert_eq!(
            summary.mean(limits()),
            Err(WeightedMomentsError::ZeroTotalWeight)
        );
        assert_eq!(
            summary.population_variance(limits()),
            Err(WeightedMomentsError::ZeroTotalWeight)
        );
        assert_eq!(
            summary.sample_variance(limits()),
            Err(WeightedMomentsError::ZeroTotalWeight)
        );
        assert_eq!(
            summary.display_mean(2, limits()),
            Err(WeightedMomentsError::ZeroTotalWeight)
        );
    }
    // The empty summary is the merge identity.
    let data = summarize(PART_A);
    assert_eq!(
        WeightedMoments::empty().merge(data, limits()).unwrap(),
        data
    );
    assert_eq!(
        data.merge(WeightedMoments::empty(), limits()).unwrap(),
        data
    );
}

#[test]
fn negative_weights_are_rejected_with_their_index() {
    assert_eq!(
        WeightedMoments::summarize(&pairs(&[(70, 2), (80, -1)]), limits()),
        Err(WeightedMomentsError::NegativeWeight { index: Some(1) })
    );
    assert_eq!(
        WeightedMoments::empty().add(whole(80), frac(-1, 2), limits()),
        Err(WeightedMomentsError::NegativeWeight { index: None })
    );
    // Negative values are fine; only weights are constrained.
    let summary = summarize(&[(-10, 1), (10, 1)]);
    assert_eq!(summary.mean(limits()).unwrap(), whole(0));
    assert_eq!(summary.population_variance(limits()).unwrap(), whole(100));
}

#[test]
fn a_single_repeated_value_has_zero_variance() {
    let summary = summarize(&[(42, 3), (42, 2)]);
    assert_eq!(summary.mean(limits()).unwrap(), whole(42));
    assert_eq!(summary.population_variance(limits()).unwrap(), whole(0));
    assert_eq!(summary.sample_variance(limits()).unwrap(), whole(0));
}

#[test]
fn display_rounding_is_explicit_and_half_away_from_zero() {
    let all: Vec<(i64, i64)> = [PART_A, PART_B, PART_C].concat();
    let summary = summarize(&all);
    // Mean 850/11 = 77.2727..., population variance 37600/121 = 310.7438...
    assert_eq!(
        summary.display_mean(2, limits()).unwrap().to_string(),
        "77.27"
    );
    assert_eq!(summary.display_mean(0, limits()).unwrap().to_string(), "77");
    assert_eq!(
        summary
            .display_population_variance(2, limits())
            .unwrap()
            .to_string(),
        "310.74"
    );
    // Exact halves round away from zero, in both directions.
    assert_eq!(
        summarize(&[(1, 1), (2, 1)])
            .display_mean(0, limits())
            .unwrap()
            .to_string(),
        "2"
    );
    assert_eq!(
        summarize(&[(-1, 1), (-2, 1)])
            .display_mean(0, limits())
            .unwrap()
            .to_string(),
        "-2"
    );
    // More places than the limit allows is an explicit error, not a clamp.
    assert_eq!(
        summary.display_mean(11, limits()),
        Err(WeightedMomentsError::Arithmetic(FractionError::Limit))
    );
    // Displaying never disturbs the exact stored summary.
    assert_eq!(summary.mean(limits()).unwrap(), frac(850, 11));
}

#[test]
fn magnitude_limit_is_checked_at_the_exact_boundary() {
    // One observation of 11 with weight 1 gives Q = 121.
    let at_limit = WeightedMomentsLimits {
        fraction: FractionLimits {
            magnitude: 121,
            places: 10,
        },
        ..limits()
    };
    let summary = WeightedMoments::summarize(&pairs(&[(11, 1)]), at_limit).unwrap();
    assert_eq!(summary.weighted_square_sum(), whole(121));

    let below_limit = WeightedMomentsLimits {
        fraction: FractionLimits {
            magnitude: 120,
            places: 10,
        },
        ..limits()
    };
    assert_eq!(
        WeightedMoments::summarize(&pairs(&[(11, 1)]), below_limit),
        Err(WeightedMomentsError::Arithmetic(FractionError::Limit))
    );
}

#[test]
fn observation_limit_is_checked_at_the_exact_boundary() {
    let capped = WeightedMomentsLimits {
        max_observations: 2,
        ..limits()
    };
    assert!(WeightedMoments::summarize(&pairs(&[(1, 1), (2, 1)]), capped).is_ok());
    assert_eq!(
        WeightedMoments::summarize(&pairs(&[(1, 1), (2, 1), (3, 1)]), capped),
        Err(WeightedMomentsError::ObservationLimitExceeded {
            limit: 2,
            actual: 3
        })
    );
    // The combined count of a merge is bounded the same way.
    let one = WeightedMoments::summarize(&pairs(&[(1, 1)]), capped).unwrap();
    let two = WeightedMoments::summarize(&pairs(&[(2, 1), (3, 1)]), capped).unwrap();
    assert_eq!(
        one.merge(two, capped),
        Err(WeightedMomentsError::ObservationLimitExceeded {
            limit: 2,
            actual: 3
        })
    );
}

#[test]
fn work_budget_is_checked_at_the_exact_boundary() {
    // Three observations charge 4 units each: 12 passes, 11 fails.
    let exact = WeightedMomentsLimits {
        max_work: 12,
        ..limits()
    };
    assert!(WeightedMoments::summarize(&pairs(&[(1, 1), (2, 1), (3, 1)]), exact).is_ok());
    let short = WeightedMomentsLimits {
        max_work: 11,
        ..limits()
    };
    assert_eq!(
        WeightedMoments::summarize(&pairs(&[(1, 1), (2, 1), (3, 1)]), short),
        Err(WeightedMomentsError::WorkLimitExceeded { limit: 11 })
    );
    // A merge charges 4 units; a mean charges 1.
    let data = summarize(PART_A);
    let merge_exact = WeightedMomentsLimits {
        max_work: 4,
        ..limits()
    };
    assert!(data.merge(data, merge_exact).is_ok());
    let merge_short = WeightedMomentsLimits {
        max_work: 3,
        ..limits()
    };
    assert_eq!(
        data.merge(data, merge_short),
        Err(WeightedMomentsError::WorkLimitExceeded { limit: 3 })
    );
    let mean_exact = WeightedMomentsLimits {
        max_work: 1,
        ..limits()
    };
    assert!(data.mean(mean_exact).is_ok());
    let mean_short = WeightedMomentsLimits {
        max_work: 0,
        ..limits()
    };
    assert_eq!(
        data.mean(mean_short),
        Err(WeightedMomentsError::WorkLimitExceeded { limit: 0 })
    );
}

#[test]
fn failed_operations_leave_inputs_unchanged() {
    let data = summarize(PART_A);
    let before = data;
    let _ = data.add(whole(1), whole(-1), limits());
    let _ = data.merge(
        data,
        WeightedMomentsLimits {
            max_work: 0,
            ..limits()
        },
    );
    assert_eq!(data, before);
}
