//! Proposal-only bounded polynomial root bracketing via exact-decimal bisection.
//!
//! Uses descending-power coefficients `[a_n, ..., a_0]` matching
//! `numerics.polynomial`. Guarantees a root only inside `[low, high]` when
//! an endpoint is zero or `p(low)` and `p(high)` have opposite signs; makes
//! no guarantee about roots outside the bracket or unbracketed even roots.
#![forbid(unsafe_code)]

use std::cmp::Ordering;
use vilok::{
    big_decimal_prototype::{BigDecimal, Error as BigError, Limits},
    decimal::Decimal,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BisectionLimits {
    pub max_coefficients: usize,
    pub max_iterations: usize,
    pub big: Limits,
}

impl Default for BisectionLimits {
    fn default() -> Self {
        Self {
            max_coefficients: 64,
            max_iterations: 128,
            big: Limits::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RootResult {
    pub root: BigDecimal,
    pub iterations: usize,
    pub exact_zero: bool,
    pub work_used: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RootError {
    EmptyCoefficients,
    TooManyCoefficients,
    InvalidInterval,
    InvalidTolerance,
    NoSignChange,
    IterationLimit,
    Big(BigError),
}

impl From<BigError> for RootError {
    fn from(err: BigError) -> Self {
        Self::Big(err)
    }
}

struct Work {
    limits: Limits,
    used: usize,
}

impl Work {
    fn new(limits: Limits) -> Self {
        Self { limits, used: 0 }
    }

    fn spend(&mut self, cost: Option<usize>) -> Result<(), RootError> {
        let n = cost.ok_or(RootError::Big(BigError::WorkLimit))?;
        self.used = self
            .used
            .checked_add(n)
            .filter(|&v| v <= self.limits.work)
            .ok_or(RootError::Big(BigError::WorkLimit))?;
        Ok(())
    }

    fn parse(&mut self, raw: &str) -> Result<BigDecimal, RootError> {
        self.spend(Some(raw.len()))?;
        Ok(BigDecimal::parse(raw, self.limits)?)
    }

    fn widen(&mut self, d: Decimal) -> Result<BigDecimal, RootError> {
        self.parse(&d.to_string())
    }

    fn add(&mut self, a: &BigDecimal, b: &BigDecimal) -> Result<BigDecimal, RootError> {
        self.spend(a.aligned_work(b))?;
        Ok(a.checked_add(b, self.limits)?)
    }

    fn sub(&mut self, a: &BigDecimal, b: &BigDecimal) -> Result<BigDecimal, RootError> {
        self.spend(a.aligned_work(b))?;
        Ok(a.checked_sub(b, self.limits)?)
    }

    fn mul(&mut self, a: &BigDecimal, b: &BigDecimal) -> Result<BigDecimal, RootError> {
        self.spend(a.multiplication_work(b))?;
        Ok(a.checked_mul(b, self.limits)?)
    }

    fn div(
        &mut self,
        a: &BigDecimal,
        b: &BigDecimal,
        places: usize,
    ) -> Result<BigDecimal, RootError> {
        self.spend(a.division_work(b, places))?;
        Ok(a.checked_div(b, places, self.limits)?)
    }

    fn cmp(&mut self, a: &BigDecimal, b: &BigDecimal) -> Result<Ordering, RootError> {
        self.spend(a.aligned_work(b))?;
        Ok(a.checked_cmp(b, self.limits)?)
    }
}

fn eval_horner(
    coeffs: &[BigDecimal],
    x: &BigDecimal,
    w: &mut Work,
) -> Result<BigDecimal, RootError> {
    let mut acc = coeffs[0].clone();
    for c in &coeffs[1..] {
        acc = w.mul(&acc, x)?;
        acc = w.add(&acc, c)?;
    }
    Ok(acc)
}

/// Finds a root of `coefficients` on `[low, high]` by bounded bisection,
/// rounding the returned root half away from zero to `places` decimal places.
pub fn bisect_root(
    coefficients: &[Decimal],
    low: Decimal,
    high: Decimal,
    tolerance: Decimal,
    places: usize,
    limits: BisectionLimits,
) -> Result<RootResult, RootError> {
    if coefficients.is_empty() {
        return Err(RootError::EmptyCoefficients);
    }
    if coefficients.len() > limits.max_coefficients {
        return Err(RootError::TooManyCoefficients);
    }
    if low > high {
        return Err(RootError::InvalidInterval);
    }
    if tolerance <= Decimal::ZERO {
        return Err(RootError::InvalidTolerance);
    }
    if places > limits.big.places {
        return Err(RootError::Big(BigError::PrecisionLimit));
    }

    let mut w = Work::new(limits.big);
    let mut coeffs = Vec::new();
    coeffs
        .try_reserve_exact(coefficients.len())
        .map_err(|_| RootError::Big(BigError::WorkLimit))?;
    for &c in coefficients {
        coeffs.push(w.widen(c)?);
    }

    let zero = w.parse("0")?;
    let one = w.parse("1")?;
    let two = w.parse("2")?;
    let tol = w.widen(tolerance)?;

    let mut a = w.widen(low)?;
    let mut b = w.widen(high)?;
    let fa = eval_horner(&coeffs, &a, &mut w)?;
    let mut sign_a = w.cmp(&fa, &zero)?;
    if sign_a == Ordering::Equal {
        let root = w.div(&a, &one, places)?;
        return Ok(RootResult {
            root,
            iterations: 0,
            exact_zero: true,
            work_used: w.used,
        });
    }

    let fb = eval_horner(&coeffs, &b, &mut w)?;
    let sign_b = w.cmp(&fb, &zero)?;
    if sign_b == Ordering::Equal {
        let root = w.div(&b, &one, places)?;
        return Ok(RootResult {
            root,
            iterations: 0,
            exact_zero: true,
            work_used: w.used,
        });
    }
    if sign_a == sign_b {
        return Err(RootError::NoSignChange);
    }

    let mid_places = limits.big.places.min(places.saturating_add(64));
    for iter in 0..limits.max_iterations {
        let sum = w.add(&a, &b)?;
        let mid = w.div(&sum, &two, mid_places)?;
        let fm = eval_horner(&coeffs, &mid, &mut w)?;
        let sign_m = w.cmp(&fm, &zero)?;
        let width = w.sub(&b, &a)?;
        if sign_m == Ordering::Equal || w.cmp(&width, &tol)? != Ordering::Greater {
            let root = w.div(&mid, &one, places)?;
            return Ok(RootResult {
                root,
                iterations: iter + 1,
                exact_zero: sign_m == Ordering::Equal,
                work_used: w.used,
            });
        }
        if sign_m == sign_a {
            a = mid;
            sign_a = sign_m;
        } else {
            b = mid;
        }
    }

    Err(RootError::IterationLimit)
}
