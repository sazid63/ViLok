//! Isolated, bounded exact weighted-moment summary prototype (#465).
//!
//! # Model
//! A [`WeightedMoments`] summary stores only exact, reduced rational
//! accumulators (reusing [`rational_fraction_prototype::Fraction`]):
//!
//! - `observations`: how many `(value, weight)` pairs were seen, including
//!   zero-weight pairs;
//! - `total_weight` `W = sum(w)` — the weighted count;
//! - `weighted_sum` `S = sum(w * x)`;
//! - `weighted_square_sum` `Q = sum(w * x * x)`.
//!
//! No floating-point value is ever stored, so merging partitioned summaries
//! is component-wise exact addition: merge is associative and commutative,
//! and every merge order gives bit-for-bit the same summary as summarising
//! the whole data set at once, as long as each intermediate stays within
//! the configured magnitude limit (see below).
//!
//! # Conventions
//! - Weights must be nonnegative. A negative weight is rejected; values may
//!   be any sign.
//! - A zero-weight observation counts toward `observations` but contributes
//!   nothing to `W`, `S`, or `Q`; its value is not inspected further.
//! - Zero total weight (`W = 0`, including the empty summary): weighted
//!   count and weighted sum are still defined (both zero), but mean and
//!   variance are not, and asking for them fails with
//!   [`WeightedMomentsError::ZeroTotalWeight`] instead of inventing a value.
//! - Mean is `S / W`. Population variance is `(W * Q - S * S) / (W * W)`,
//!   which is exact and never negative for summaries built through this
//!   API, so no clamping is needed or applied.
//! - Sample variance uses the frequency-weight convention
//!   `(W * Q - S * S) / (W * (W - 1))` and requires `W > 1`; at `W <= 1`
//!   it fails with [`WeightedMomentsError::InsufficientWeight`]. Weights are
//!   therefore frequency weights for the sample figure. The population
//!   figure is the usual weighted population variance for any nonnegative
//!   weights. Reliability-weight sample variance is not modelled here.
//! - Display rounding is explicit and separate from storage:
//!   [`WeightedMoments::display_mean`] and
//!   [`WeightedMoments::display_population_variance`] round the exact
//!   fraction to a caller-chosen number of decimal places, half away from
//!   zero, via `Fraction::number`. The stored summary is never rounded.
//!
//! # Complexity and resource limits
//! - Summarising `n` observations is `O(n)` exact rational operations;
//!   merging two summaries and deriving mean/variance are `O(1)`.
//! - `max_observations` bounds the pairs accepted by
//!   [`WeightedMoments::summarize`] and the combined count of a merge.
//! - Every reduced numerator and denominator, including intermediates such
//!   as `S * S` while deriving variance, must stay within
//!   `fraction.magnitude`; exceeding it fails explicitly rather than
//!   switching to arbitrary-precision arithmetic. A consequence is that a
//!   variance whose final value is small can still fail if `S * S` itself
//!   exceeds the magnitude limit.
//! - Work is charged deterministically: 4 units per observation summarised
//!   or added, 4 units per merge, 1 unit for a mean or a display rounding,
//!   and 5 units for a variance. Exceeding `max_work` fails atomically.
//!
//! # Failure semantics and limitations
//! - Every operation is atomic: on error no partial summary is returned and
//!   the inputs (which are `Copy`) are unchanged.
//! - Proposal-only: no new ViLok syntax, runtime behaviour, dependencies,
//!   I/O, or permissions. Distinct from the unweighted statistics surface
//!   and the #387 covariance work: this is weighted, partitioned, and
//!   mergeable by construction.

#![forbid(unsafe_code)]

#[allow(dead_code)]
#[path = "rational_fraction_prototype.rs"]
pub mod rational_fraction_prototype;

use rational_fraction_prototype::{Error as FractionError, Fraction, Limits as FractionLimits};
use vilok::decimal::Decimal;

#[derive(Clone, Copy)]
pub struct WeightedMomentsLimits {
    pub fraction: FractionLimits,
    pub max_observations: usize,
    pub max_work: usize,
}

impl Default for WeightedMomentsLimits {
    fn default() -> Self {
        Self {
            fraction: FractionLimits {
                magnitude: 1_000_000_000_000,
                places: 10,
            },
            max_observations: 10_000,
            max_work: 100_000,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum WeightedMomentsError {
    /// A weight below zero. `index` is the position in the input slice for
    /// `summarize`, and `None` for a single `add`.
    NegativeWeight {
        index: Option<usize>,
    },
    /// Mean or variance was requested but the total weight is zero.
    ZeroTotalWeight,
    /// Sample variance was requested but the total weight is at most 1.
    InsufficientWeight,
    ObservationLimitExceeded {
        limit: usize,
        actual: usize,
    },
    WorkLimitExceeded {
        limit: usize,
    },
    Arithmetic(FractionError),
}

impl From<FractionError> for WeightedMomentsError {
    fn from(error: FractionError) -> Self {
        Self::Arithmetic(error)
    }
}

type Result<T> = std::result::Result<T, WeightedMomentsError>;

fn charge_work(work: &mut usize, limits: WeightedMomentsLimits, units: usize) -> Result<()> {
    *work = work
        .checked_add(units)
        .filter(|total| *total <= limits.max_work)
        .ok_or(WeightedMomentsError::WorkLimitExceeded {
            limit: limits.max_work,
        })?;
    Ok(())
}

fn zero() -> Fraction {
    // 0/1 is within any magnitude limit that admits a denominator of 1;
    // constructing it under a permissive limit keeps `empty` infallible.
    // Later operations re-check it against the caller's limit.
    Fraction::new(
        0,
        1,
        FractionLimits {
            magnitude: u64::MAX,
            places: 0,
        },
    )
    .expect("0/1 is a valid fraction")
}

fn one() -> Fraction {
    Fraction::new(
        1,
        1,
        FractionLimits {
            magnitude: u64::MAX,
            places: 0,
        },
    )
    .expect("1/1 is a valid fraction")
}

/// An exact, mergeable weighted-moment summary. Fields are private so every
/// summary satisfies the model invariants (nonnegative weights were used,
/// `W * Q >= S * S`); build one with [`WeightedMoments::empty`],
/// [`WeightedMoments::summarize`], [`WeightedMoments::add`], or
/// [`WeightedMoments::merge`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WeightedMoments {
    observations: usize,
    total_weight: Fraction,
    weighted_sum: Fraction,
    weighted_square_sum: Fraction,
}

impl WeightedMoments {
    pub fn empty() -> Self {
        Self {
            observations: 0,
            total_weight: zero(),
            weighted_sum: zero(),
            weighted_square_sum: zero(),
        }
    }

    /// Summarise `(value, weight)` pairs in order. The result is identical
    /// to merging per-partition summaries of the same pairs in any order.
    pub fn summarize(
        pairs: &[(Fraction, Fraction)],
        limits: WeightedMomentsLimits,
    ) -> Result<Self> {
        if pairs.len() > limits.max_observations {
            return Err(WeightedMomentsError::ObservationLimitExceeded {
                limit: limits.max_observations,
                actual: pairs.len(),
            });
        }
        let mut summary = Self::empty();
        let mut work = 0usize;
        for (index, &(value, weight)) in pairs.iter().enumerate() {
            charge_work(&mut work, limits, 4)?;
            summary = summary.add_inner(value, weight, Some(index), limits)?;
        }
        Ok(summary)
    }

    /// Return a new summary with one more `(value, weight)` pair.
    pub fn add(
        self,
        value: Fraction,
        weight: Fraction,
        limits: WeightedMomentsLimits,
    ) -> Result<Self> {
        if self.observations >= limits.max_observations {
            return Err(WeightedMomentsError::ObservationLimitExceeded {
                limit: limits.max_observations,
                actual: self.observations.saturating_add(1),
            });
        }
        let mut work = 0usize;
        charge_work(&mut work, limits, 4)?;
        self.add_inner(value, weight, None, limits)
    }

    fn add_inner(
        self,
        value: Fraction,
        weight: Fraction,
        index: Option<usize>,
        limits: WeightedMomentsLimits,
    ) -> Result<Self> {
        if weight < zero() {
            return Err(WeightedMomentsError::NegativeWeight { index });
        }
        let observations = self.observations + 1;
        if weight == zero() {
            return Ok(Self {
                observations,
                ..self
            });
        }
        let f = limits.fraction;
        Ok(Self {
            observations,
            total_weight: self.total_weight.add(weight, f)?,
            weighted_sum: self.weighted_sum.add(weight.mul(value, f)?, f)?,
            weighted_square_sum: self
                .weighted_square_sum
                .add(weight.mul(value.mul(value, f)?, f)?, f)?,
        })
    }

    /// Combine two partitioned summaries. Associative and commutative:
    /// `a.merge(b) == b.merge(a)`, and grouping never changes the result.
    pub fn merge(self, other: Self, limits: WeightedMomentsLimits) -> Result<Self> {
        let observations = self
            .observations
            .checked_add(other.observations)
            .filter(|total| *total <= limits.max_observations)
            .ok_or(WeightedMomentsError::ObservationLimitExceeded {
                limit: limits.max_observations,
                actual: self.observations.saturating_add(other.observations),
            })?;
        let mut work = 0usize;
        charge_work(&mut work, limits, 4)?;
        let f = limits.fraction;
        Ok(Self {
            observations,
            total_weight: self.total_weight.add(other.total_weight, f)?,
            weighted_sum: self.weighted_sum.add(other.weighted_sum, f)?,
            weighted_square_sum: self.weighted_square_sum.add(other.weighted_square_sum, f)?,
        })
    }

    pub fn observations(self) -> usize {
        self.observations
    }

    /// The weighted count `W = sum(w)`.
    pub fn total_weight(self) -> Fraction {
        self.total_weight
    }

    /// `S = sum(w * x)`.
    pub fn weighted_sum(self) -> Fraction {
        self.weighted_sum
    }

    /// `Q = sum(w * x * x)`.
    pub fn weighted_square_sum(self) -> Fraction {
        self.weighted_square_sum
    }

    pub fn mean(self, limits: WeightedMomentsLimits) -> Result<Fraction> {
        let mut work = 0usize;
        charge_work(&mut work, limits, 1)?;
        if self.total_weight == zero() {
            return Err(WeightedMomentsError::ZeroTotalWeight);
        }
        Ok(self.weighted_sum.div(self.total_weight, limits.fraction)?)
    }

    /// `W * Q - S * S`, exact and nonnegative for any summary built here.
    fn variance_numerator(self, limits: WeightedMomentsLimits) -> Result<Fraction> {
        let f = limits.fraction;
        Ok(self
            .total_weight
            .mul(self.weighted_square_sum, f)?
            .sub(self.weighted_sum.mul(self.weighted_sum, f)?, f)?)
    }

    pub fn population_variance(self, limits: WeightedMomentsLimits) -> Result<Fraction> {
        let mut work = 0usize;
        charge_work(&mut work, limits, 5)?;
        if self.total_weight == zero() {
            return Err(WeightedMomentsError::ZeroTotalWeight);
        }
        let f = limits.fraction;
        Ok(self
            .variance_numerator(limits)?
            .div(self.total_weight.mul(self.total_weight, f)?, f)?)
    }

    /// Frequency-weight sample variance; requires total weight above 1.
    pub fn sample_variance(self, limits: WeightedMomentsLimits) -> Result<Fraction> {
        let mut work = 0usize;
        charge_work(&mut work, limits, 5)?;
        if self.total_weight == zero() {
            return Err(WeightedMomentsError::ZeroTotalWeight);
        }
        if self.total_weight <= one() {
            return Err(WeightedMomentsError::InsufficientWeight);
        }
        let f = limits.fraction;
        let denominator = self.total_weight.mul(self.total_weight.sub(one(), f)?, f)?;
        Ok(self.variance_numerator(limits)?.div(denominator, f)?)
    }

    /// The exact mean rounded for display to `places` decimal places,
    /// half away from zero. Storage stays exact; only this copy rounds.
    pub fn display_mean(self, places: u8, limits: WeightedMomentsLimits) -> Result<Decimal> {
        let mut work = 0usize;
        charge_work(&mut work, limits, 1)?;
        if self.total_weight == zero() {
            return Err(WeightedMomentsError::ZeroTotalWeight);
        }
        let mean = self.weighted_sum.div(self.total_weight, limits.fraction)?;
        Ok(mean.number(places, limits.fraction)?)
    }

    /// The exact population variance rounded for display, as above.
    pub fn display_population_variance(
        self,
        places: u8,
        limits: WeightedMomentsLimits,
    ) -> Result<Decimal> {
        let variance = self.population_variance(limits)?;
        Ok(variance.number(places, limits.fraction)?)
    }
}
