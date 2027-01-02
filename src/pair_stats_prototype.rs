//! Proposal-only exact covariance and rounded Pearson correlation over
//! equal-length `Number` slices, using `BigDecimal` intermediates.
#![forbid(unsafe_code)]

use std::cmp::Ordering;
use vilok::{
    big_decimal_prototype::{BigDecimal, Error as BigError, Limits},
    decimal::Decimal,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CovarianceKind {
    /// Divides by `n` (`n >= 1`). Undefined for empty inputs.
    Population,
    /// Divides by `n - 1` (`n >= 2`). Undefined for fewer than two points.
    Sample,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairStatsError {
    LengthMismatch,
    InsufficientPoints,
    UndefinedCorrelation,
    Big(BigError),
}

impl From<BigError> for PairStatsError {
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

    fn spend(&mut self, cost: Option<usize>) -> Result<(), PairStatsError> {
        let n = cost.ok_or(PairStatsError::Big(BigError::WorkLimit))?;
        self.used = self
            .used
            .checked_add(n)
            .filter(|&v| v <= self.limits.work)
            .ok_or(PairStatsError::Big(BigError::WorkLimit))?;
        Ok(())
    }

    fn parse(&mut self, raw: &str) -> Result<BigDecimal, PairStatsError> {
        self.spend(Some(raw.len()))?;
        Ok(BigDecimal::parse(raw, self.limits)?)
    }

    fn widen(&mut self, d: Decimal) -> Result<BigDecimal, PairStatsError> {
        self.parse(&d.to_string())
    }

    fn add(&mut self, a: &BigDecimal, b: &BigDecimal) -> Result<BigDecimal, PairStatsError> {
        self.spend(a.aligned_work(b))?;
        Ok(a.checked_add(b, self.limits)?)
    }

    fn sub(&mut self, a: &BigDecimal, b: &BigDecimal) -> Result<BigDecimal, PairStatsError> {
        self.spend(a.aligned_work(b))?;
        Ok(a.checked_sub(b, self.limits)?)
    }

    fn mul(&mut self, a: &BigDecimal, b: &BigDecimal) -> Result<BigDecimal, PairStatsError> {
        self.spend(a.multiplication_work(b))?;
        Ok(a.checked_mul(b, self.limits)?)
    }

    fn div(
        &mut self,
        a: &BigDecimal,
        b: &BigDecimal,
        places: usize,
    ) -> Result<BigDecimal, PairStatsError> {
        self.spend(a.division_work(b, places))?;
        Ok(a.checked_div(b, places, self.limits)?)
    }

    fn cmp(&mut self, a: &BigDecimal, b: &BigDecimal) -> Result<Ordering, PairStatsError> {
        self.spend(a.aligned_work(b))?;
        Ok(a.checked_cmp(b, self.limits)?)
    }
}

struct Sums {
    n: BigDecimal,
    sum_x: BigDecimal,
    sum_y: BigDecimal,
    sum_xx: BigDecimal,
    sum_yy: BigDecimal,
    sum_xy: BigDecimal,
}

fn accumulate(xs: &[Decimal], ys: &[Decimal], w: &mut Work) -> Result<Sums, PairStatsError> {
    let mut sum_x = w.parse("0")?;
    let mut sum_y = w.parse("0")?;
    let mut sum_xx = w.parse("0")?;
    let mut sum_yy = w.parse("0")?;
    let mut sum_xy = w.parse("0")?;

    for (&dx, &dy) in xs.iter().zip(ys) {
        let x = w.widen(dx)?;
        let y = w.widen(dy)?;
        sum_x = w.add(&sum_x, &x)?;
        sum_y = w.add(&sum_y, &y)?;
        let xx = w.mul(&x, &x)?;
        let yy = w.mul(&y, &y)?;
        let xy = w.mul(&x, &y)?;
        sum_xx = w.add(&sum_xx, &xx)?;
        sum_yy = w.add(&sum_yy, &yy)?;
        sum_xy = w.add(&sum_xy, &xy)?;
    }

    let n = w.parse(&xs.len().to_string())?;
    Ok(Sums {
        n,
        sum_x,
        sum_y,
        sum_xx,
        sum_yy,
        sum_xy,
    })
}

fn cross_sum(
    n: &BigDecimal,
    sum_a: &BigDecimal,
    sum_b: &BigDecimal,
    sum_ab: &BigDecimal,
    w: &mut Work,
) -> Result<BigDecimal, PairStatsError> {
    let left = w.mul(n, sum_ab)?;
    let right = w.mul(sum_a, sum_b)?;
    w.sub(&left, &right)
}

fn initial_sqrt_guess(p: &BigDecimal, w: &mut Work) -> Result<BigDecimal, PairStatsError> {
    let s = p.to_string();
    w.spend(Some(s.len()))?;
    let half_exp: isize = match s.split_once('.') {
        Some(("0", frac)) => {
            let zeros = frac.bytes().take_while(|&b| b == b'0').count();
            -((zeros as isize + 1) / 2)
        }
        Some((whole, _)) => (whole.len() as isize - 1) / 2,
        None => (s.len() as isize - 1) / 2,
    };
    let guess = if half_exp >= 0 {
        format!("1{}", "0".repeat(half_exp as usize))
    } else {
        format!("0.{}1", "0".repeat((-half_exp - 1) as usize))
    };
    w.parse(&guess)
}

fn sqrt_approx(p: &BigDecimal, guard: usize, w: &mut Work) -> Result<BigDecimal, PairStatsError> {
    let two = w.parse("2")?;
    let tol_str = if guard == 0 {
        "1".to_string()
    } else {
        format!("0.{}1", "0".repeat(guard - 1))
    };
    let tol = w.parse(&tol_str)?;
    let mut x = initial_sqrt_guess(p, w)?;
    for _ in 0..64 {
        let q = w.div(p, &x, guard)?;
        let sum = w.add(&x, &q)?;
        let next = w.div(&sum, &two, guard)?;
        let diff = match w.cmp(&next, &x)? {
            Ordering::Greater => w.sub(&next, &x)?,
            Ordering::Less => w.sub(&x, &next)?,
            Ordering::Equal => return Ok(next),
        };
        x = next;
        if w.cmp(&diff, &tol)? != Ordering::Greater {
            return Ok(x);
        }
    }
    Ok(x)
}

/// Exact-intermediate covariance rounded half away from zero to `places` decimal places.
pub fn covariance(
    xs: &[Decimal],
    ys: &[Decimal],
    kind: CovarianceKind,
    places: usize,
    limits: Limits,
) -> Result<(BigDecimal, usize), PairStatsError> {
    if xs.len() != ys.len() {
        return Err(PairStatsError::LengthMismatch);
    }
    let min_len = match kind {
        CovarianceKind::Population => 1,
        CovarianceKind::Sample => 2,
    };
    if xs.len() < min_len {
        return Err(PairStatsError::InsufficientPoints);
    }
    if places > limits.places {
        return Err(PairStatsError::Big(BigError::PrecisionLimit));
    }

    let mut w = Work::new(limits);
    let sums = accumulate(xs, ys, &mut w)?;
    let s_xy = cross_sum(&sums.n, &sums.sum_x, &sums.sum_y, &sums.sum_xy, &mut w)?;
    let denom = match kind {
        CovarianceKind::Population => w.mul(&sums.n, &sums.n)?,
        CovarianceKind::Sample => {
            let n_minus_1 = w.parse(&(xs.len() - 1).to_string())?;
            w.mul(&sums.n, &n_minus_1)?
        }
    };
    let cov = w.div(&s_xy, &denom, places)?;
    Ok((cov, w.used))
}

/// Pearson correlation rounded half away from zero to `places` decimal places.
/// Rejects `n < 2` (`InsufficientPoints`) and constant data (`UndefinedCorrelation`).
pub fn pearson_correlation(
    xs: &[Decimal],
    ys: &[Decimal],
    places: usize,
    limits: Limits,
) -> Result<(BigDecimal, usize), PairStatsError> {
    if xs.len() != ys.len() {
        return Err(PairStatsError::LengthMismatch);
    }
    if xs.len() < 2 {
        return Err(PairStatsError::InsufficientPoints);
    }
    let guard = places
        .checked_add(6)
        .filter(|&g| g <= limits.places)
        .ok_or(PairStatsError::Big(BigError::PrecisionLimit))?;

    let mut w = Work::new(limits);
    let sums = accumulate(xs, ys, &mut w)?;
    let zero = w.parse("0")?;
    let s_xx = cross_sum(&sums.n, &sums.sum_x, &sums.sum_x, &sums.sum_xx, &mut w)?;
    let s_yy = cross_sum(&sums.n, &sums.sum_y, &sums.sum_y, &sums.sum_yy, &mut w)?;
    if w.cmp(&s_xx, &zero)? == Ordering::Equal || w.cmp(&s_yy, &zero)? == Ordering::Equal {
        return Err(PairStatsError::UndefinedCorrelation);
    }

    let s_xy = cross_sum(&sums.n, &sums.sum_x, &sums.sum_y, &sums.sum_xy, &mut w)?;
    let sign = w.cmp(&s_xy, &zero)?;
    if sign == Ordering::Equal {
        return Ok((zero, w.used));
    }

    let p = w.mul(&s_xx, &s_yy)?;
    let s_xy_sq = w.mul(&s_xy, &s_xy)?;
    if w.cmp(&s_xy_sq, &p)? == Ordering::Equal {
        let exact = if sign == Ordering::Greater {
            w.parse("1")?
        } else {
            w.parse("-1")?
        };
        return Ok((exact, w.used));
    }

    let denom = sqrt_approx(&p, guard, &mut w)?;
    let r = w.div(&s_xy, &denom, places)?;
    Ok((r, w.used))
}
