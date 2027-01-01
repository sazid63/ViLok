//! Default-off source bridge for the exact whole-number helpers.
use super::*;

#[path = "../whole_number_helpers_prototype.rs"]
#[allow(dead_code, unused_imports)]
mod whole_number_helpers;
use whole_number_helpers::integer_math::{
    ExactNumber, MathError, MathLimits, gcd_with_step_charge, is_divisible, lcm_with_step_charge,
};
use whole_number_helpers::{is_even, is_odd, sign};

const MAX_GCD_STEPS: usize = 128;
const PRIME_WITNESSES: [u64; 7] = [2, 325, 9_375, 28_178, 450_775, 9_780_504, 1_795_265_022];
const SMALL_PRIMES: [u64; 12] = [2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37];

pub(super) fn signature(name: &str) -> Option<(Vec<Kind>, Kind)> {
    use Kind::{Boolean, Number};
    Some(match name {
        "integer.gcd" | "integer.lcm" | "integer.is_divisible" => (
            vec![Number, Number],
            if name == "integer.is_divisible" {
                Boolean
            } else {
                Number
            },
        ),
        "integer.sign" => (vec![Number], Number),
        "integer.is_even" | "integer.is_odd" | "integer.is_prime" => (vec![Number], Boolean),
        _ => return None,
    })
}

fn charge(budget: &EvalBudget, steps: usize) -> Result<(), Fault> {
    budget
        .lists
        .charge_steps(steps)
        .map_err(|error| error.to_string().into())
}

fn integer(value: &Value) -> Result<ExactNumber, Fault> {
    let Value::Number(number) = value else {
        return Err("An integer helper input must be a Number.".into());
    };
    let value = number.to_i64().ok_or_else(|| {
        Fault::skippable("An integer helper needs a whole number within the Number range.")
    })?;
    Ok(ExactNumber {
        unscaled: i128::from(value),
        scale: 0,
    })
}

fn math_fault(error: MathError) -> Fault {
    if error.is_uncatchable() {
        error.message.into()
    } else {
        Fault::skippable(error.message)
    }
}

fn number_result(value: i128) -> Result<Value, Fault> {
    Decimal::parse(&value.to_string())
        .map(Value::Number)
        .map_err(|error| Fault::skippable(decimal_error(error)))
}

fn modular_product(
    a: u64,
    b: u64,
    modulus: u64,
    charge_step: &mut impl FnMut() -> Result<(), Fault>,
) -> Result<u64, Fault> {
    charge_step()?;
    let product = u128::from(a) * u128::from(b);
    u64::try_from(product % u128::from(modulus))
        .map_err(|_| Fault::from("The bounded primality calculation exceeded its range."))
}

fn modular_power(
    mut base: u64,
    mut exponent: u64,
    modulus: u64,
    charge_step: &mut impl FnMut() -> Result<(), Fault>,
) -> Result<u64, Fault> {
    let mut result = 1;
    base %= modulus;
    while exponent > 0 {
        if exponent & 1 == 1 {
            result = modular_product(result, base, modulus, charge_step)?;
        }
        exponent >>= 1;
        if exponent > 0 {
            base = modular_product(base, base, modulus, charge_step)?;
        }
    }
    Ok(result)
}

fn is_prime_with_charge(
    value: i64,
    mut charge_step: impl FnMut() -> Result<(), Fault>,
) -> Result<bool, Fault> {
    charge_step()?;
    if value < 2 {
        return Ok(false);
    }
    let n = value as u64;
    for prime in SMALL_PRIMES {
        charge_step()?;
        if n == prime {
            return Ok(true);
        }
        if n.is_multiple_of(prime) {
            return Ok(false);
        }
    }

    let mut odd_part = n - 1;
    let mut powers_of_two = 0;
    while odd_part & 1 == 0 {
        charge_step()?;
        odd_part >>= 1;
        powers_of_two += 1;
    }
    for witness in PRIME_WITNESSES {
        charge_step()?;
        let base = witness % n;
        if base == 0 {
            continue;
        }
        let mut residue = modular_power(base, odd_part, n, &mut charge_step)?;
        if residue == 1 || residue == n - 1 {
            continue;
        }
        let mut reaches_minus_one = false;
        for _ in 1..powers_of_two {
            residue = modular_product(residue, residue, n, &mut charge_step)?;
            if residue == n - 1 {
                reaches_minus_one = true;
                break;
            }
        }
        if !reaches_minus_one {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(super) fn call(name: &str, args: Vec<Value>, budget: &EvalBudget) -> Result<Value, Fault> {
    match name {
        "integer.gcd" => {
            let a = integer(&args[0])?;
            let b = integer(&args[1])?;
            let value = gcd_with_step_charge(
                a,
                b,
                MathLimits {
                    max_steps: MAX_GCD_STEPS,
                },
                || budget.lists.charge_steps(1).is_ok(),
            )
            .map_err(math_fault)?;
            number_result(value)
        }
        "integer.lcm" => {
            let a = integer(&args[0])?;
            let b = integer(&args[1])?;
            let value = lcm_with_step_charge(
                a,
                b,
                MathLimits {
                    max_steps: MAX_GCD_STEPS,
                },
                || budget.lists.charge_steps(1).is_ok(),
            )
            .map_err(math_fault)?;
            number_result(value)
        }
        "integer.is_divisible" => {
            let a = integer(&args[0])?;
            let b = integer(&args[1])?;
            charge(budget, 1)?;
            is_divisible(a, b).map(Value::Boolean).map_err(math_fault)
        }
        "integer.sign" => {
            let value = integer(&args[0])?;
            charge(budget, 1)?;
            sign(value)
                .map(|sign| Value::Number(Decimal::from(i64::from(sign))))
                .map_err(math_fault)
        }
        "integer.is_even" => {
            let value = integer(&args[0])?;
            charge(budget, 1)?;
            is_even(value).map(Value::Boolean).map_err(math_fault)
        }
        "integer.is_odd" => {
            let value = integer(&args[0])?;
            charge(budget, 1)?;
            is_odd(value).map(Value::Boolean).map_err(math_fault)
        }
        "integer.is_prime" => {
            let value = integer(&args[0])?.unscaled;
            let value = i64::try_from(value)
                .map_err(|_| Fault::from("The integer is outside the Number range."))?;
            is_prime_with_charge(value, || charge(budget, 1)).map(Value::Boolean)
        }
        _ => Err("Unknown integer library function.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prime(n: i64) -> bool {
        is_prime_with_charge(n, || Ok(())).unwrap()
    }

    #[test]
    fn deterministic_primality_handles_signed_numbers_carmichael_and_large_primes() {
        for n in [-7, 0, 1, 4, 561, 3_215_031_751] {
            assert!(!prime(n), "{n}");
        }
        for n in [2, 3, 97, 2_305_843_009_213_693_951] {
            assert!(prime(n), "{n}");
        }
    }

    #[test]
    fn primality_stops_when_the_shared_step_charge_fails() {
        let mut remaining = 3;
        let error = is_prime_with_charge(97, || {
            if remaining == 0 {
                Err(Fault::from("step limit"))
            } else {
                remaining -= 1;
                Ok(())
            }
        })
        .unwrap_err();
        assert!(!error.skippable);
        assert_eq!(error.why, "step limit");
    }
}
