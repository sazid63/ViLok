#![forbid(unsafe_code)]

#[path = "integer_math_prototype.rs"]
pub(crate) mod integer_math;

pub use integer_math::{ExactNumber, MathError, MathErrorKind, MathLimits, gcd, is_divisible, lcm};

fn require_whole(d: ExactNumber) -> Result<i128, MathError> {
    if d.scale == 0 {
        return Ok(d.unscaled);
    }
    let factor = 10i128.checked_pow(d.scale).ok_or_else(|| MathError {
        kind: MathErrorKind::ArithmeticOverflow,
        message: "decimal scale overflow".into(),
    })?;
    if d.unscaled % factor != 0 {
        return Err(MathError {
            kind: MathErrorKind::FractionalValue,
            message: "operand must be a whole number".into(),
        });
    }
    Ok(d.unscaled / factor)
}

pub fn sign(n: ExactNumber) -> Result<i8, MathError> {
    let v = require_whole(n)?;
    Ok(if v < 0 {
        -1
    } else if v > 0 {
        1
    } else {
        0
    })
}

pub fn is_even(n: ExactNumber) -> Result<bool, MathError> {
    Ok(require_whole(n)? % 2 == 0)
}

pub fn is_odd(n: ExactNumber) -> Result<bool, MathError> {
    Ok(require_whole(n)? % 2 != 0)
}
