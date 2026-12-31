//! Default-off exact engineering helpers over ViLok Numbers and typed lists.
use super::*;
use crate::big_decimal_prototype::{BigDecimal as Wide, Limits as WideLimits};

const MAX_COEFFICIENTS: usize = 256;
const MAX_SEQUENCE_ITEMS: usize = 256;
const MAX_SAMPLES: usize = 512;
const MAX_ROUNDING_PLACES: i64 = 10;
const WIDE: WideLimits = WideLimits {
    digits: 256,
    places: 64,
    work: 1_000_000,
};

fn number_list_kind() -> Kind {
    Kind::List(ElementKind::Decimal)
}

pub(super) fn signature(name: &str) -> Option<(Vec<Kind>, Kind)> {
    use Kind::Number;
    let numbers = number_list_kind();
    Some(match name {
        "numerics.polynomial" => (vec![numbers, Number], Number),
        "numerics.sequence" => (vec![Number, Number, Number], numbers),
        "numerics.interpolate" => (vec![Number; 6], Number),
        "numerics.trapezoidal_integral" => (vec![numbers, Number], Number),
        _ => return None,
    })
}

fn charge(budget: &EvalBudget, steps: usize) -> Result<(), Fault> {
    budget
        .lists
        .charge_steps(steps)
        .map_err(|error| error.to_string().into())
}

fn whole(value: Decimal, low: i64, high: i64, what: &str) -> Result<i64, Fault> {
    value
        .to_i64()
        .filter(|number| (low..=high).contains(number))
        .ok_or_else(|| {
            Fault::skippable(format!(
                "{what} must be a whole number from {low} through {high}."
            ))
        })
}

fn number(value: &Value) -> Result<Decimal, Fault> {
    match value {
        Value::Number(number) => Ok(*number),
        _ => Err("Expected a Number input.".into()),
    }
}

fn numbers(
    value: &Value,
    maximum: usize,
    what: &str,
    budget: &EvalBudget,
) -> Result<Vec<Decimal>, Fault> {
    let Value::List(list) = value else {
        return Err("Expected a typed list of numbers.".into());
    };
    let list = list.borrow();
    if list.len() > maximum {
        return Err(Fault::skippable(format!(
            "{what} may contain at most {maximum} numbers."
        )));
    }
    charge(budget, list.len().saturating_add(1))?;
    let mut values = Vec::new();
    values
        .try_reserve_exact(list.len())
        .map_err(|_| Fault::from("Could not reserve the numerical inputs."))?;
    for index in 0..list.len() {
        let item = list
            .get(index)
            .map_err(|error| Fault::from(error.to_string()))?;
        values.push(
            numeric_element(item)
                .ok_or_else(|| Fault::from("The typed list does not contain Numbers."))?,
        );
    }
    Ok(values)
}

fn wide(value: Decimal, budget: &EvalBudget) -> Result<Wide, Fault> {
    let text = value.to_string();
    charge(budget, 1)?;
    budget.spend(Some(text.len()))?;
    Wide::parse(&text, WIDE).map_err(big_fault)
}

fn wide_add(left: &Wide, right: &Wide, budget: &EvalBudget) -> Result<Wide, Fault> {
    charge(budget, 1)?;
    budget.spend(left.aligned_work(right))?;
    left.checked_add(right, WIDE).map_err(big_fault)
}

fn wide_sub(left: &Wide, right: &Wide, budget: &EvalBudget) -> Result<Wide, Fault> {
    charge(budget, 1)?;
    budget.spend(left.aligned_work(right))?;
    left.checked_sub(right, WIDE).map_err(big_fault)
}

fn wide_mul(left: &Wide, right: &Wide, budget: &EvalBudget) -> Result<Wide, Fault> {
    charge(budget, 1)?;
    budget.spend(left.multiplication_work(right))?;
    left.checked_mul(right, WIDE).map_err(big_fault)
}

fn wide_div(
    numerator: &Wide,
    denominator: &Wide,
    places: usize,
    budget: &EvalBudget,
) -> Result<Wide, Fault> {
    charge(budget, 1)?;
    budget.spend(numerator.division_work(denominator, places))?;
    numerator
        .checked_div(denominator, places, WIDE)
        .map_err(big_fault)
}

fn narrow(value: &Wide, budget: &EvalBudget) -> Result<Decimal, Fault> {
    let text = value.to_string();
    charge(budget, 1)?;
    budget.spend(Some(text.len()))?;
    Decimal::parse(&text).map_err(|error| Fault::skippable(decimal_error(error)))
}

fn number_list(values: Vec<Decimal>, budget: &EvalBudget) -> Result<Value, Fault> {
    let mut list = List::new_typed(ElementKind::Decimal, ListLimits::default(), &budget.lists);
    for value in values {
        list.add(ListElement::decimal(value))
            .map_err(|error| error.to_string())?;
    }
    Ok(Value::List(Rc::new(RefCell::new(list))))
}

fn polynomial(coefficients: &[Decimal], x: Decimal, budget: &EvalBudget) -> Result<Value, Fault> {
    let Some((&first, rest)) = coefficients.split_first() else {
        return Err(Fault::skippable(
            "A polynomial needs at least one coefficient.",
        ));
    };
    let x = wide(x, budget)?;
    let mut value = wide(first, budget)?;
    for &coefficient in rest {
        value = wide_mul(&value, &x, budget)?;
        value = wide_add(&value, &wide(coefficient, budget)?, budget)?;
    }
    narrow(&value, budget).map(Value::Number)
}

fn sequence(
    start: Decimal,
    step: Decimal,
    count: Decimal,
    budget: &EvalBudget,
) -> Result<Value, Fault> {
    let count = whole(count, 0, MAX_SEQUENCE_ITEMS as i64, "The sequence length")? as usize;
    charge(budget, count)?;
    let mut values = Vec::new();
    values
        .try_reserve_exact(count)
        .map_err(|_| Fault::from("Could not reserve the generated sequence."))?;
    let mut current = start;
    for index in 0..count {
        values.push(current);
        if index + 1 < count {
            current = current
                .checked_add(step)
                .map_err(|error| Fault::skippable(decimal_error(error)))?;
        }
    }
    number_list(values, budget)
}

fn interpolate(args: &[Value], budget: &EvalBudget) -> Result<Value, Fault> {
    let x0 = number(&args[0])?;
    let y0 = number(&args[1])?;
    let x1 = number(&args[2])?;
    let y1 = number(&args[3])?;
    let x = number(&args[4])?;
    let places = whole(
        number(&args[5])?,
        0,
        MAX_ROUNDING_PLACES,
        "The interpolation precision",
    )? as usize;
    if x0 == x1 {
        return Err(Fault::skippable(
            "Interpolation endpoints must have different x values.",
        ));
    }
    let x0 = wide(x0, budget)?;
    let y0 = wide(y0, budget)?;
    let x1 = wide(x1, budget)?;
    let y1 = wide(y1, budget)?;
    let x = wide(x, budget)?;
    let dx = wide_sub(&x1, &x0, budget)?;
    let dy = wide_sub(&y1, &y0, budget)?;
    let offset = wide_sub(&x, &x0, budget)?;
    let baseline = wide_mul(&y0, &dx, budget)?;
    let change = wide_mul(&offset, &dy, budget)?;
    let numerator = wide_add(&baseline, &change, budget)?;
    let result = wide_div(&numerator, &dx, places, budget)?;
    narrow(&result, budget).map(Value::Number)
}

/// Composite trapezoidal rule over `samples`, each separated by `spacing`.
///
/// `spacing` is not required to be positive:
/// - `spacing = 0` always yields an area of exactly `0`, for any samples,
///   since every sample pair spans zero width.
/// - `spacing < 0` yields the exact negation of the result for the same
///   samples with `spacing.abs()`, consistent with the standard calculus
///   identity `integral(b, a) == -integral(a, b)`: reversing the direction
///   you walk the samples in reverses the sign of the accumulated area.
///
/// Both cases are ordinary (never refused) and are covered by
/// `trapezoidal_integral_zero_and_negative_spacing_are_well_defined`.
fn trapezoidal_integral(
    samples: &[Decimal],
    spacing: Decimal,
    budget: &EvalBudget,
) -> Result<Value, Fault> {
    if samples.len() < 2 {
        return Err(Fault::skippable(
            "Trapezoidal integration needs at least two samples.",
        ));
    }
    let half_text = "0.5";
    charge(budget, 1)?;
    budget.spend(Some(half_text.len()))?;
    let half = Wide::parse(half_text, WIDE).map_err(big_fault)?;
    let first = wide(samples[0], budget)?;
    let last = wide(samples[samples.len() - 1], budget)?;
    let mut total = wide_mul(&first, &half, budget)?;
    for &sample in &samples[1..samples.len() - 1] {
        total = wide_add(&total, &wide(sample, budget)?, budget)?;
    }
    total = wide_add(&total, &wide_mul(&last, &half, budget)?, budget)?;
    let area = wide_mul(&total, &wide(spacing, budget)?, budget)?;
    narrow(&area, budget).map(Value::Number)
}

pub(super) fn call(name: &str, args: Vec<Value>, budget: &EvalBudget) -> Result<Value, Fault> {
    match name {
        "numerics.polynomial" => {
            let coefficients = numbers(&args[0], MAX_COEFFICIENTS, "A polynomial", budget)?;
            polynomial(&coefficients, number(&args[1])?, budget)
        }
        "numerics.sequence" => sequence(
            number(&args[0])?,
            number(&args[1])?,
            number(&args[2])?,
            budget,
        ),
        "numerics.interpolate" => interpolate(&args, budget),
        "numerics.trapezoidal_integral" => {
            let samples = numbers(&args[0], MAX_SAMPLES, "An integration sample set", budget)?;
            trapezoidal_integral(&samples, number(&args[1])?, budget)
        }
        _ => Err("Unknown numerical helper.".into()),
    }
}
