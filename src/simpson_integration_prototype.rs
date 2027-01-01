//! Isolated, bounded composite Simpson's 1/3 numerical integration prototype
//! (#434) over equal-spaced supplied `Decimal` samples. No dynamic function
//! evaluation, I/O, external dependencies, or new ViLok syntax.
#![forbid(unsafe_code)]

use std::fmt;
use vilok::decimal::{DIVISION_SCALE, Decimal, DecimalError};

pub const MAX_SAMPLES: usize = 4_097;
pub const MAX_WORK: usize = 16_384;

/// Policy when `start > end` in bounds-based integration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReversedIntervalPolicy {
    Reject,
    Signed,
}

/// Inclusive resource limits for bounded Simpson integration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SimpsonLimits {
    pub max_samples: usize,
    pub max_work: usize,
}

impl Default for SimpsonLimits {
    fn default() -> Self {
        Self {
            max_samples: MAX_SAMPLES,
            max_work: MAX_WORK,
        }
    }
}

/// Checked failure modes for bounded Simpson integration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SimpsonError {
    TooManySamples { len: usize, max: usize },
    WorkLimitExceeded { needed: usize, max: usize },
    InvalidSampleCount { len: usize },
    InvalidSpacing,
    ReversedInterval,
    InvalidPrecision { places: u32, max: u32 },
    Arithmetic(DecimalError),
}

impl fmt::Display for SimpsonError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooManySamples { len, max } => {
                write!(formatter, "sample count {len} exceeds limit {max}.")
            }
            Self::WorkLimitExceeded { needed, max } => {
                write!(formatter, "integration work {needed} exceeds limit {max}.")
            }
            Self::InvalidSampleCount { len } => write!(
                formatter,
                "Simpson's 1/3 rule requires an odd number of samples >= 3 (even number of intervals); got {len}."
            ),
            Self::InvalidSpacing => formatter.write_str("sample spacing must be nonnegative."),
            Self::ReversedInterval => formatter.write_str("integration interval has start > end."),
            Self::InvalidPrecision { places, max } => {
                write!(
                    formatter,
                    "precision {places} exceeds maximum division scale {max}."
                )
            }
            Self::Arithmetic(err) => write!(formatter, "{err}"),
        }
    }
}

impl From<DecimalError> for SimpsonError {
    fn from(err: DecimalError) -> Self {
        Self::Arithmetic(err)
    }
}

fn decimal_from_usize(value: usize) -> Result<Decimal, SimpsonError> {
    Decimal::parse(&value.to_string()).map_err(SimpsonError::from)
}

fn validate_common(
    samples_len: usize,
    places: u32,
    limits: SimpsonLimits,
) -> Result<(), SimpsonError> {
    let max_samples = limits.max_samples.min(MAX_SAMPLES);
    if samples_len > max_samples {
        return Err(SimpsonError::TooManySamples {
            len: samples_len,
            max: max_samples,
        });
    }
    let work = samples_len.saturating_mul(2).saturating_add(4);
    let max_work = limits.max_work.min(MAX_WORK);
    if work > max_work {
        return Err(SimpsonError::WorkLimitExceeded {
            needed: work,
            max: max_work,
        });
    }
    if samples_len < 3 || !(samples_len - 1).is_multiple_of(2) {
        return Err(SimpsonError::InvalidSampleCount { len: samples_len });
    }
    let max_places = u32::from(DIVISION_SCALE);
    if places > max_places {
        return Err(SimpsonError::InvalidPrecision {
            places,
            max: max_places,
        });
    }
    Ok(())
}

fn simpson_weighted_sum(samples: &[Decimal]) -> Result<Decimal, SimpsonError> {
    let two = decimal_from_usize(2)?;
    let four = decimal_from_usize(4)?;
    let last = samples.len() - 1;

    let mut sum = samples[0].checked_add(samples[last])?;
    for (idx, &y) in samples.iter().enumerate().take(last).skip(1) {
        let weight = if idx % 2 == 1 { four } else { two };
        let term = y.checked_mul(weight)?;
        sum = sum.checked_add(term)?;
    }
    Ok(sum)
}

/// Integrate equal-spaced `samples` over `[start, end]` using composite
/// Simpson's 1/3 rule, rounded to `places` decimal places (`0..=10`).
pub fn simpson_integrate_bounds(
    start: Decimal,
    end: Decimal,
    samples: &[Decimal],
    places: u32,
    reversed_policy: ReversedIntervalPolicy,
    limits: SimpsonLimits,
) -> Result<Decimal, SimpsonError> {
    validate_common(samples.len(), places, limits)?;

    if start > end && reversed_policy == ReversedIntervalPolicy::Reject {
        return Err(SimpsonError::ReversedInterval);
    }

    if start == end {
        return Ok(Decimal::parse("0")?);
    }

    let intervals = samples.len() - 1;
    let span = end.checked_sub(start)?;
    let weighted_sum = simpson_weighted_sum(samples)?;
    let numerator = span.checked_mul(weighted_sum)?;
    let denom = decimal_from_usize(intervals.checked_mul(3).ok_or(
        SimpsonError::WorkLimitExceeded {
            needed: usize::MAX,
            max: limits.max_work.min(MAX_WORK),
        },
    )?)?;
    let raw = numerator.checked_div(denom)?;
    Ok(raw.round_to(places)?)
}

/// Integrate equal-spaced `samples` with explicit uniform step size `step >= 0`,
/// rounded to `places` decimal places (`0..=10`).
pub fn simpson_integrate_step(
    step: Decimal,
    samples: &[Decimal],
    places: u32,
    limits: SimpsonLimits,
) -> Result<Decimal, SimpsonError> {
    validate_common(samples.len(), places, limits)?;

    if step.is_negative() {
        return Err(SimpsonError::InvalidSpacing);
    }
    if step.is_zero() {
        return Ok(Decimal::parse("0")?);
    }

    let three = decimal_from_usize(3)?;
    let weighted_sum = simpson_weighted_sum(samples)?;
    let numerator = step.checked_mul(weighted_sum)?;
    let raw = numerator.checked_div(three)?;
    Ok(raw.round_to(places)?)
}
