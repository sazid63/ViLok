#![forbid(unsafe_code)]

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExactNumber {
    pub unscaled: i128,
    pub scale: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MathErrorKind {
    FractionalValue,
    DivisionByZero,
    ArithmeticOverflow,
    StepLimitExceeded,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MathError {
    pub kind: MathErrorKind,
    pub message: String,
}

impl MathError {
    fn new(kind: MathErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
    pub fn is_uncatchable(&self) -> bool {
        matches!(
            self.kind,
            MathErrorKind::ArithmeticOverflow | MathErrorKind::StepLimitExceeded
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MathLimits {
    pub max_steps: usize,
}

fn require_whole_int(n: ExactNumber) -> Result<i128, MathError> {
    if n.scale == 0 {
        return Ok(n.unscaled);
    }
    let mut v = n.unscaled;
    for _ in 0..n.scale {
        if v % 10 != 0 {
            return Err(MathError::new(
                MathErrorKind::FractionalValue,
                "fractional decimal values are not allowed in integer math",
            ));
        }
        v /= 10;
    }
    Ok(v)
}

fn checked_abs_i128(n: i128) -> Result<i128, MathError> {
    n.checked_abs().ok_or_else(|| {
        MathError::new(
            MathErrorKind::ArithmeticOverflow,
            "integer magnitude overflow (minimum signed integer)",
        )
    })
}

pub fn gcd(a: ExactNumber, b: ExactNumber, limits: MathLimits) -> Result<i128, MathError> {
    gcd_with_step_charge(a, b, limits, || true)
}

/// Runs Euclid's algorithm while charging the caller before each division.
pub fn gcd_with_step_charge(
    a: ExactNumber,
    b: ExactNumber,
    limits: MathLimits,
    mut charge_step: impl FnMut() -> bool,
) -> Result<i128, MathError> {
    let mut x = checked_abs_i128(require_whole_int(a)?)?;
    let mut y = checked_abs_i128(require_whole_int(b)?)?;
    let mut steps = 0usize;
    while y != 0 {
        steps = steps.checked_add(1).ok_or_else(|| {
            MathError::new(MathErrorKind::StepLimitExceeded, "step counter overflow")
        })?;
        if steps > limits.max_steps {
            return Err(MathError::new(
                MathErrorKind::StepLimitExceeded,
                format!("gcd exceeded max_steps ({})", limits.max_steps),
            ));
        }
        if !charge_step() {
            return Err(MathError::new(
                MathErrorKind::StepLimitExceeded,
                "gcd exceeded the run step limit",
            ));
        }
        let r = x % y;
        x = y;
        y = r;
    }
    Ok(x)
}

pub fn lcm(a: ExactNumber, b: ExactNumber, limits: MathLimits) -> Result<i128, MathError> {
    lcm_with_step_charge(a, b, limits, || true)
}

/// Runs LCM's GCD phase with the caller's shared per-step charge.
pub fn lcm_with_step_charge(
    a: ExactNumber,
    b: ExactNumber,
    limits: MathLimits,
    mut charge_step: impl FnMut() -> bool,
) -> Result<i128, MathError> {
    let x = checked_abs_i128(require_whole_int(a)?)?;
    let y = checked_abs_i128(require_whole_int(b)?)?;
    if x == 0 || y == 0 {
        return Ok(0);
    }
    let g = gcd_with_step_charge(
        ExactNumber {
            unscaled: x,
            scale: 0,
        },
        ExactNumber {
            unscaled: y,
            scale: 0,
        },
        limits,
        &mut charge_step,
    )?;
    (x / g).checked_mul(y).ok_or_else(|| {
        MathError::new(
            MathErrorKind::ArithmeticOverflow,
            "lcm multiplication overflow",
        )
    })
}

pub fn is_divisible(a: ExactNumber, b: ExactNumber) -> Result<bool, MathError> {
    let x = require_whole_int(a)?;
    let y = require_whole_int(b)?;
    if y == 0 {
        return Err(MathError::new(
            MathErrorKind::DivisionByZero,
            "divisor cannot be zero",
        ));
    }
    Ok(x % y == 0)
}
