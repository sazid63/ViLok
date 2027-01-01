#![forbid(unsafe_code)]

pub const DEFAULT_MAX_SAMPLES: usize = 1024;
pub const DEFAULT_MAX_WORK: usize = 16_384;
pub const DEFAULT_MAX_SCALE: u32 = 12;

/// Exact decimal value representing `mantissa * 10^(-scale)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Decimal {
    pub mantissa: i128,
    pub scale: u32,
}

impl Decimal {
    pub fn new(mantissa: i128, scale: u32) -> Result<Self, RegressionError> {
        if scale > DEFAULT_MAX_SCALE {
            return Err(RegressionError::InvalidScale {
                scale,
                max_scale: DEFAULT_MAX_SCALE,
            });
        }
        Ok(Self { mantissa, scale })
    }

    pub fn from_int(value: i128) -> Self {
        Self {
            mantissa: value,
            scale: 0,
        }
    }

    fn rescale_up(self, target_scale: u32) -> Result<i128, RegressionError> {
        if target_scale < self.scale {
            return Err(RegressionError::InvalidScale {
                scale: target_scale,
                max_scale: self.scale,
            });
        }
        let diff = target_scale - self.scale;
        let factor = pow10(diff)?;
        self.mantissa
            .checked_mul(factor)
            .ok_or(RegressionError::ArithmeticOverflow)
    }
}

/// Explicit rounding rule for fixed-point division.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoundingMode {
    /// Rounds exact halves away from zero (e.g. 2.5 -> 3, -2.5 -> -3).
    HalfAwayFromZero,
    /// Rounds exact halves to the nearest even integer (banker's rounding).
    HalfToEven,
}

/// Hard bounds to prevent unbounded sample processing or arithmetic cost.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegressionLimits {
    pub max_samples: usize,
    pub max_work: usize,
    pub output_scale: u32,
}

impl Default for RegressionLimits {
    fn default() -> Self {
        Self {
            max_samples: DEFAULT_MAX_SAMPLES,
            max_work: DEFAULT_MAX_WORK,
            output_scale: 4,
        }
    }
}

/// A paired numeric observation `(x, y)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DataPoint {
    pub x: Decimal,
    pub y: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegressionError {
    InsufficientSamples { found: usize },
    ConstantPredictor,
    SampleLimitExceeded { found: usize, max_samples: usize },
    WorkLimitExceeded { max_work: usize },
    InvalidScale { scale: u32, max_scale: u32 },
    ArithmeticOverflow,
}

/// Descriptive ordinary least squares fit and residual statistics.
/// Note: A fitted line summarizes the supplied pairs only and implies no predictive validity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegressionResult {
    pub n: usize,
    pub slope: Decimal,
    pub intercept: Decimal,
    pub residuals: Vec<Decimal>,
    pub sse: Decimal,
    pub mse: Decimal,
    pub work_units: usize,
}

fn pow10(exp: u32) -> Result<i128, RegressionError> {
    let mut acc: i128 = 1;
    for _ in 0..exp {
        acc = acc
            .checked_mul(10)
            .ok_or(RegressionError::ArithmeticOverflow)?;
    }
    Ok(acc)
}

fn tick_work(work: &mut usize, max_work: usize) -> Result<(), RegressionError> {
    *work = work
        .checked_add(1)
        .ok_or(RegressionError::WorkLimitExceeded { max_work })?;
    if *work > max_work {
        return Err(RegressionError::WorkLimitExceeded { max_work });
    }
    Ok(())
}

/// Computes `numerator / denominator` with exact integer division and explicit rounding.
fn div_round(
    numerator: i128,
    denominator: i128,
    mode: RoundingMode,
) -> Result<i128, RegressionError> {
    if denominator == 0 {
        return Err(RegressionError::ConstantPredictor);
    }
    let negative = (numerator < 0) ^ (denominator < 0);
    let abs_num = numerator
        .checked_abs()
        .ok_or(RegressionError::ArithmeticOverflow)?;
    let abs_den = denominator
        .checked_abs()
        .ok_or(RegressionError::ArithmeticOverflow)?;

    let q = abs_num / abs_den;
    let r = abs_num % abs_den;
    let twice_r = r
        .checked_mul(2)
        .ok_or(RegressionError::ArithmeticOverflow)?;

    let round_up = match twice_r.cmp(&abs_den) {
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Equal => match mode {
            RoundingMode::HalfAwayFromZero => true,
            RoundingMode::HalfToEven => (q & 1) == 1,
        },
    };

    let mag = if round_up {
        q.checked_add(1)
            .ok_or(RegressionError::ArithmeticOverflow)?
    } else {
        q
    };

    if negative && mag != 0 {
        mag.checked_neg().ok_or(RegressionError::ArithmeticOverflow)
    } else {
        Ok(mag)
    }
}

/// Fits an ordinary least squares paired-number regression model using exact decimal
/// intermediates and explicit rounding. Descriptive summary only; implies no predictive validity.
pub fn fit_linear_regression(
    points: &[DataPoint],
    mode: RoundingMode,
    limits: &RegressionLimits,
) -> Result<RegressionResult, RegressionError> {
    if limits.output_scale > DEFAULT_MAX_SCALE {
        return Err(RegressionError::InvalidScale {
            scale: limits.output_scale,
            max_scale: DEFAULT_MAX_SCALE,
        });
    }
    if points.len() > limits.max_samples {
        return Err(RegressionError::SampleLimitExceeded {
            found: points.len(),
            max_samples: limits.max_samples,
        });
    }
    if points.len() < 2 {
        return Err(RegressionError::InsufficientSamples {
            found: points.len(),
        });
    }

    let mut work: usize = 0;
    let mut x_scale = 0u32;
    let mut y_scale = 0u32;
    for pt in points {
        tick_work(&mut work, limits.max_work)?;
        if pt.x.scale > DEFAULT_MAX_SCALE {
            return Err(RegressionError::InvalidScale {
                scale: pt.x.scale,
                max_scale: DEFAULT_MAX_SCALE,
            });
        }
        if pt.y.scale > DEFAULT_MAX_SCALE {
            return Err(RegressionError::InvalidScale {
                scale: pt.y.scale,
                max_scale: DEFAULT_MAX_SCALE,
            });
        }
        x_scale = x_scale.max(pt.x.scale);
        y_scale = y_scale.max(pt.y.scale);
    }

    let n = points.len() as i128;
    let mut sum_x: i128 = 0;
    let mut sum_y: i128 = 0;
    let mut xs = Vec::with_capacity(points.len());
    let mut ys = Vec::with_capacity(points.len());

    for pt in points {
        tick_work(&mut work, limits.max_work)?;
        let xi = pt.x.rescale_up(x_scale)?;
        let yi = pt.y.rescale_up(y_scale)?;
        sum_x = sum_x
            .checked_add(xi)
            .ok_or(RegressionError::ArithmeticOverflow)?;
        sum_y = sum_y
            .checked_add(yi)
            .ok_or(RegressionError::ArithmeticOverflow)?;
        xs.push(xi);
        ys.push(yi);
    }

    // Exact integer centered moments (multiplied by n^2 to avoid dividing before slope):
    // Sxx = sum((n*xi - sum_x)^2)
    // Sxy = sum((n*xi - sum_x) * (n*yi - sum_y))
    let mut sxx: i128 = 0;
    let mut sxy: i128 = 0;
    for (&xi, &yi) in xs.iter().zip(ys.iter()) {
        tick_work(&mut work, limits.max_work)?;
        let dx = xi
            .checked_mul(n)
            .and_then(|v| v.checked_sub(sum_x))
            .ok_or(RegressionError::ArithmeticOverflow)?;
        let dy = yi
            .checked_mul(n)
            .and_then(|v| v.checked_sub(sum_y))
            .ok_or(RegressionError::ArithmeticOverflow)?;
        let dx2 = dx
            .checked_mul(dx)
            .ok_or(RegressionError::ArithmeticOverflow)?;
        let dxy = dx
            .checked_mul(dy)
            .ok_or(RegressionError::ArithmeticOverflow)?;
        sxx = sxx
            .checked_add(dx2)
            .ok_or(RegressionError::ArithmeticOverflow)?;
        sxy = sxy
            .checked_add(dxy)
            .ok_or(RegressionError::ArithmeticOverflow)?;
    }

    if sxx == 0 {
        return Err(RegressionError::ConstantPredictor);
    }

    // True slope has scale (y_scale - x_scale). Target is `limits.output_scale`.
    let out_factor = pow10(limits.output_scale)?;
    let x_factor = pow10(x_scale)?;
    let y_factor = pow10(y_scale)?;

    let slope_num = sxy
        .checked_mul(out_factor)
        .and_then(|v| v.checked_mul(x_factor))
        .ok_or(RegressionError::ArithmeticOverflow)?;
    let slope_den = sxx
        .checked_mul(y_factor)
        .ok_or(RegressionError::ArithmeticOverflow)?;
    let slope_m = div_round(slope_num, slope_den, mode)?;
    let slope = Decimal::new(slope_m, limits.output_scale)?;

    // Intercept = mean_y - slope * mean_x
    // With slope_m at output_scale, mean_x = sum_x / (n * x_factor), mean_y = sum_y / (n * y_factor).
    let term_y = sum_y
        .checked_mul(out_factor)
        .and_then(|v| v.checked_mul(x_factor))
        .ok_or(RegressionError::ArithmeticOverflow)?;
    let term_sx = slope_m
        .checked_mul(sum_x)
        .and_then(|v| v.checked_mul(y_factor))
        .ok_or(RegressionError::ArithmeticOverflow)?;
    let intercept_num = term_y
        .checked_sub(term_sx)
        .ok_or(RegressionError::ArithmeticOverflow)?;
    let intercept_den = n
        .checked_mul(x_factor)
        .and_then(|v| v.checked_mul(y_factor))
        .ok_or(RegressionError::ArithmeticOverflow)?;
    let intercept_m = div_round(intercept_num, intercept_den, mode)?;
    let intercept = Decimal::new(intercept_m, limits.output_scale)?;

    // Residuals r_i = y_i - (slope * x_i + intercept), computed at output_scale.
    let mut residuals = Vec::with_capacity(points.len());
    let mut sse_num: i128 = 0;
    for (&xi, &yi) in xs.iter().zip(ys.iter()) {
        tick_work(&mut work, limits.max_work)?;
        let y_scaled = yi
            .checked_mul(out_factor)
            .and_then(|v| v.checked_mul(x_factor))
            .ok_or(RegressionError::ArithmeticOverflow)?;
        let sx = slope_m
            .checked_mul(xi)
            .and_then(|v| v.checked_mul(y_factor))
            .ok_or(RegressionError::ArithmeticOverflow)?;
        let b_scaled = intercept_m
            .checked_mul(x_factor)
            .and_then(|v| v.checked_mul(y_factor))
            .ok_or(RegressionError::ArithmeticOverflow)?;
        let pred_num = sx
            .checked_add(b_scaled)
            .ok_or(RegressionError::ArithmeticOverflow)?;
        let resid_num = y_scaled
            .checked_sub(pred_num)
            .ok_or(RegressionError::ArithmeticOverflow)?;
        let resid_den = x_factor
            .checked_mul(y_factor)
            .ok_or(RegressionError::ArithmeticOverflow)?;
        let resid_m = div_round(resid_num, resid_den, mode)?;
        residuals.push(Decimal::new(resid_m, limits.output_scale)?);

        let r2 = resid_m
            .checked_mul(resid_m)
            .ok_or(RegressionError::ArithmeticOverflow)?;
        sse_num = sse_num
            .checked_add(r2)
            .ok_or(RegressionError::ArithmeticOverflow)?;
    }

    // sse_num currently has scale 2 * output_scale; round back to output_scale.
    let sse_m = div_round(sse_num, out_factor, mode)?;
    let sse = Decimal::new(sse_m, limits.output_scale)?;
    let mse_m = div_round(
        sse_num,
        out_factor
            .checked_mul(n)
            .ok_or(RegressionError::ArithmeticOverflow)?,
        mode,
    )?;
    let mse = Decimal::new(mse_m, limits.output_scale)?;

    Ok(RegressionResult {
        n: points.len(),
        slope,
        intercept,
        residuals,
        sse,
        mse,
        work_units: work,
    })
}
