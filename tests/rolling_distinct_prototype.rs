#![forbid(unsafe_code)]

#[path = "../src/rolling_distinct_prototype.rs"]
mod rolling_distinct_prototype;

use rolling_distinct_prototype::{RollingError, RollingLimits, rolling_distinct_counts};
use vilok::{decimal::Decimal, list::ListElement};

fn decs(xs: &[&str]) -> Vec<ListElement> {
    xs.iter()
        .map(|s| ListElement::decimal(Decimal::parse(s).unwrap()))
        .collect()
}

#[test]
fn mixed_decimal_spellings_and_repeated_items() {
    let limits = RollingLimits::default();
    let items = decs(&["1", "1.0", "1.00", "2.50", "2.5", "3"]);

    let (w3, work) = rolling_distinct_counts(&items, 3, limits).unwrap();
    assert_eq!(w3, vec![1, 2, 2, 2]);
    assert_eq!(work, 10);

    // Window == 1 and window == len boundaries.
    let (w1, _) = rolling_distinct_counts(&items, 1, limits).unwrap();
    assert_eq!(w1, vec![1, 1, 1, 1, 1, 1]);

    let (w_all, _) = rolling_distinct_counts(&items, items.len(), limits).unwrap();
    assert_eq!(w_all, vec![3]);
}

#[test]
fn text_and_flag_lists_preserve_exact_identity() {
    let limits = RollingLimits::default();
    let texts = ["a", "A", "a", "b", "b"]
        .into_iter()
        .map(|s| ListElement::text(s).unwrap())
        .collect::<Vec<_>>();
    let (counts, _) = rolling_distinct_counts(&texts, 3, limits).unwrap();
    assert_eq!(counts, vec![2, 3, 2]);

    let flags = [true, true, false, true]
        .into_iter()
        .map(ListElement::boolean)
        .collect::<Vec<_>>();
    let (flag_counts, _) = rolling_distinct_counts(&flags, 2, limits).unwrap();
    assert_eq!(flag_counts, vec![1, 2, 2]);
}

#[test]
fn rejects_invalid_windows_heterogeneous_lists_and_budget_exhaustion() {
    let limits = RollingLimits::default();
    let items = decs(&["1", "2", "3"]);

    assert_eq!(
        rolling_distinct_counts(&items, 0, limits),
        Err(RollingError::InvalidWindowLength(0))
    );
    assert_eq!(
        rolling_distinct_counts(&[], 1, limits),
        Err(RollingError::WindowExceedsInput { window: 1, len: 0 })
    );
    assert_eq!(
        rolling_distinct_counts(&items, 4, limits),
        Err(RollingError::WindowExceedsInput { window: 4, len: 3 })
    );

    let mixed = vec![ListElement::number(1), ListElement::boolean(true)];
    assert_eq!(
        rolling_distinct_counts(&mixed, 2, limits),
        Err(RollingError::HeterogeneousList)
    );

    let item_cap = RollingLimits {
        max_items: 2,
        ..limits
    };
    assert_eq!(
        rolling_distinct_counts(&items, 2, item_cap),
        Err(RollingError::TooManyItems { len: 3, max: 2 })
    );

    let distinct_cap = RollingLimits {
        max_distinct_per_window: 2,
        ..limits
    };
    assert_eq!(
        rolling_distinct_counts(&items, 3, distinct_cap),
        Err(RollingError::DistinctLimitExceeded)
    );

    let work_cap = RollingLimits {
        max_work: 3,
        ..limits
    };
    assert_eq!(
        rolling_distinct_counts(&items, 2, work_cap),
        Err(RollingError::WorkLimitExceeded)
    );
}
