//! Proposal-only bounded sliding-window distinct counts over homogeneous scalar lists.
#![forbid(unsafe_code)]

use std::collections::HashMap;
use vilok::list::ListElement;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RollingLimits {
    pub max_items: usize,
    pub max_distinct_per_window: usize,
    pub max_work: usize,
}

impl Default for RollingLimits {
    fn default() -> Self {
        Self {
            max_items: 10_000,
            max_distinct_per_window: 10_000,
            max_work: 1_000_000,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RollingError {
    InvalidWindowLength(usize),
    WindowExceedsInput { window: usize, len: usize },
    TooManyItems { len: usize, max: usize },
    HeterogeneousList,
    DistinctLimitExceeded,
    WorkLimitExceeded,
    MemoryLimitExceeded,
}

fn kind_tag(elem: &ListElement) -> u8 {
    match elem {
        ListElement::Text(_) => 0,
        ListElement::Number(_) => 1,
        ListElement::Decimal(_) => 2,
        ListElement::Boolean(_) => 3,
    }
}

fn insert_item<'a>(
    counts: &mut HashMap<&'a ListElement, usize>,
    item: &'a ListElement,
    max_distinct: usize,
) -> Result<(), RollingError> {
    if let Some(n) = counts.get_mut(item) {
        *n += 1;
        return Ok(());
    }
    if counts.len() >= max_distinct {
        return Err(RollingError::DistinctLimitExceeded);
    }
    counts.insert(item, 1);
    Ok(())
}

fn remove_item(counts: &mut HashMap<&ListElement, usize>, item: &ListElement) {
    if let Some(n) = counts.get_mut(item) {
        if *n <= 1 {
            counts.remove(item);
        } else {
            *n -= 1;
        }
    }
}

/// Returns the distinct-element count for each complete `window` in `items`
/// along with the work units charged.
pub fn rolling_distinct_counts(
    items: &[ListElement],
    window: usize,
    limits: RollingLimits,
) -> Result<(Vec<usize>, usize), RollingError> {
    if window == 0 {
        return Err(RollingError::InvalidWindowLength(window));
    }
    if items.len() > limits.max_items {
        return Err(RollingError::TooManyItems {
            len: items.len(),
            max: limits.max_items,
        });
    }
    if window > items.len() {
        return Err(RollingError::WindowExceedsInput {
            window,
            len: items.len(),
        });
    }
    let first_kind = kind_tag(&items[0]);
    if items.iter().any(|e| kind_tag(e) != first_kind) {
        return Err(RollingError::HeterogeneousList);
    }

    let out_len = items.len() - window + 1;
    let total_work = items
        .len()
        .checked_add(out_len)
        .filter(|&w| w <= limits.max_work)
        .ok_or(RollingError::WorkLimitExceeded)?;

    let mut out = Vec::new();
    out.try_reserve_exact(out_len)
        .map_err(|_| RollingError::MemoryLimitExceeded)?;
    let mut counts: HashMap<&ListElement, usize> = HashMap::new();
    counts
        .try_reserve(window.min(limits.max_distinct_per_window))
        .map_err(|_| RollingError::MemoryLimitExceeded)?;

    for item in &items[..window] {
        insert_item(&mut counts, item, limits.max_distinct_per_window)?;
    }
    out.push(counts.len());

    for i in window..items.len() {
        remove_item(&mut counts, &items[i - window]);
        insert_item(&mut counts, &items[i], limits.max_distinct_per_window)?;
        out.push(counts.len());
    }

    Ok((out, total_work))
}
