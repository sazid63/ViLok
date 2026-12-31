//! Opt-in exact matrix and vector operations on existing typed collections.
use super::*;
use crate::big_decimal_prototype::{BigDecimal as Wide, Error as WideError, Limits as WideLimits};

const WIDE: WideLimits = WideLimits {
    digits: 1_024,
    places: 1_024,
    work: 32_000_000,
};
const MAX_ALGEBRA_DIMENSION: usize = 24;
const MAX_MATRIX_SIDE: usize = 100;
const MAX_VECTOR_LENGTH: usize = 10_000;
const MAX_PRECISION: i64 = 10;

fn matrix_kind() -> Kind {
    Kind::Fixed(FixedKind::Matrix)
}

fn numbers_kind() -> Kind {
    Kind::List(ElementKind::Decimal)
}

pub(super) fn signature(name: &str) -> Option<(Vec<Kind>, Kind)> {
    let matrix = matrix_kind();
    let numbers = numbers_kind();
    let number = Kind::Number;
    Some(match name {
        "matrix.identity" => (vec![number], matrix),
        "matrix.diagonal" => (vec![numbers], matrix),
        "matrix.is_square" => (vec![matrix], Kind::Boolean),
        "matrix.trace" | "matrix.determinant" => (vec![matrix], number),
        "matrix.inverse" => (vec![matrix, number], matrix),
        "matrix.solve" => (vec![matrix, numbers, number], numbers),
        "vector.dot" => (vec![numbers, numbers], number),
        "vector.add" => (vec![numbers, numbers], numbers),
        "vector.scale" => (vec![numbers, number], numbers),
        "vector.norm" => (vec![numbers, number], number),
        _ => return None,
    })
}

fn charge(budget: &EvalBudget, work: usize) -> Result<(), Fault> {
    budget
        .lists
        .charge_steps(work)
        .map_err(|error| error.to_string().into())
}

fn number(value: &Value) -> Result<Decimal, Fault> {
    match value {
        Value::Number(number) => Ok(*number),
        _ => Err(Fault::from("Expected a number in this library call.")),
    }
}

fn matrix(value: &Value, budget: &EvalBudget) -> Result<(usize, usize, Vec<Decimal>), Fault> {
    let Value::Fixed(value) = value else {
        return Err(Fault::from("Expected a numeric matrix."));
    };
    let value = value.borrow();
    if value.kind != FixedKind::Matrix {
        return Err(Fault::from("Expected a numeric matrix."));
    }
    Ok((
        value.first,
        value.columns,
        value.number_values(&budget.lists)?,
    ))
}

fn numbers(value: &Value, budget: &EvalBudget) -> Result<Vec<Decimal>, Fault> {
    let Value::List(list) = value else {
        return Err(Fault::from("Expected a list of numbers."));
    };
    let list = list.borrow();
    charge(budget, list.len().saturating_add(1))?;
    let mut values = Vec::new();
    values
        .try_reserve_exact(list.len())
        .map_err(|_| Fault::from("Could not reserve vector values."))?;
    for index in 0..list.len() {
        let item = list.get(index).map_err(|error| error.to_string())?;
        values.push(
            numeric_element(item)
                .ok_or_else(|| Fault::from("A checked number list contained a non-number."))?,
        );
    }
    Ok(values)
}

fn nonempty(values: &[Decimal], name: &str) -> Result<(), Fault> {
    if values.is_empty() {
        Err(Fault::skippable(format!(
            "{name} needs at least one number."
        )))
    } else {
        Ok(())
    }
}

fn whole(value: Decimal, low: i64, high: i64, label: &str) -> Result<usize, Fault> {
    value
        .to_i64()
        .filter(|value| (low..=high).contains(value))
        .and_then(|value| usize::try_from(value).ok())
        .ok_or_else(|| {
            Fault::skippable(format!(
                "{label} must be a whole number from {low} through {high}."
            ))
        })
}

fn precision(value: Decimal) -> Result<usize, Fault> {
    whole(value, 0, MAX_PRECISION, "Precision")
}

fn shape_work(rows: usize, columns: usize, factor: usize) -> Result<usize, Fault> {
    rows.checked_mul(columns)
        .and_then(|cells| cells.checked_mul(factor))
        .and_then(|work| work.checked_add(1))
        .ok_or_else(|| Fault::from("Matrix work exceeds the host limit."))
}

fn make_matrix(
    rows: usize,
    columns: usize,
    values: Vec<Decimal>,
    budget: &EvalBudget,
) -> Result<Value, Fault> {
    Fixed::from_matrix_values(rows, columns, values, &budget.lists)
        .map(|fixed| Value::Fixed(Rc::new(RefCell::new(fixed))))
}

fn make_numbers(values: Vec<Decimal>, budget: &EvalBudget) -> Result<Value, Fault> {
    if values.len() > MAX_VECTOR_LENGTH {
        return Err(Fault::from(
            "Vector length exceeds the host collection limit.",
        ));
    }
    let mut list = List::new_typed(ElementKind::Decimal, ListLimits::default(), &budget.lists);
    for value in values {
        list.add(ListElement::Decimal(value))
            .map_err(|error| error.to_string())?;
    }
    Ok(Value::List(Rc::new(RefCell::new(list))))
}

fn arithmetic(error: DecimalError) -> Fault {
    Fault::skippable(decimal_error(error))
}

fn wide_error(error: WideError) -> Fault {
    match error {
        WideError::DivisionByZero => Fault::skippable("You cannot divide by zero."),
        WideError::InvalidNumber => Fault::skippable("An exact matrix value is invalid."),
        WideError::DigitLimit | WideError::PrecisionLimit | WideError::WorkLimit => {
            Fault::from("This matrix calculation exceeds the host's exact-work limit.")
        }
    }
}

fn wide(value: Decimal, budget: &EvalBudget) -> Result<Wide, Fault> {
    let text = value.to_string();
    budget.spend(Some(text.len()))?;
    Wide::parse(&text, WIDE).map_err(wide_error)
}

fn wide_add(a: &Wide, b: &Wide, budget: &EvalBudget) -> Result<Wide, Fault> {
    budget.spend(a.aligned_work(b))?;
    a.checked_add(b, WIDE).map_err(wide_error)
}

fn wide_sub(a: &Wide, b: &Wide, budget: &EvalBudget) -> Result<Wide, Fault> {
    budget.spend(a.aligned_work(b))?;
    a.checked_sub(b, WIDE).map_err(wide_error)
}

fn wide_mul(a: &Wide, b: &Wide, budget: &EvalBudget) -> Result<Wide, Fault> {
    budget.spend(a.multiplication_work(b))?;
    a.checked_mul(b, WIDE).map_err(wide_error)
}

fn wide_div(a: &Wide, b: &Wide, places: usize, budget: &EvalBudget) -> Result<Wide, Fault> {
    budget.spend(a.division_work(b, places))?;
    a.checked_div(b, places, WIDE).map_err(wide_error)
}

fn wide_cmp(a: &Wide, b: &Wide, budget: &EvalBudget) -> Result<std::cmp::Ordering, Fault> {
    budget.spend(a.aligned_work(b))?;
    a.checked_cmp(b, WIDE).map_err(wide_error)
}

fn narrow(value: &Wide, budget: &EvalBudget) -> Result<Decimal, Fault> {
    budget.spend(Some(value.rendered_bytes()))?;
    Decimal::parse(&value.to_string()).map_err(|_| {
        Fault::skippable("The exact matrix result cannot be represented as an ordinary number.")
    })
}

fn round_wide(value: &Wide, places: usize, budget: &EvalBudget) -> Result<Wide, Fault> {
    let rendered = value.to_string();
    let unsigned = rendered.strip_prefix('-').unwrap_or(&rendered);
    let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    if fraction.len() <= places {
        return Ok(value.clone());
    }
    let kept = if places == 0 {
        whole.to_string()
    } else {
        format!("{whole}.{}", &fraction[..places])
    };
    budget.spend(Some(kept.len()))?;
    let mut rounded = Wide::parse(&kept, WIDE).map_err(wide_error)?;
    if fraction.as_bytes()[places] >= b'5' {
        let unit = if places == 0 {
            "1".to_string()
        } else {
            format!("0.{}1", "0".repeat(places - 1))
        };
        budget.spend(Some(unit.len()))?;
        rounded = wide_add(
            &rounded,
            &Wide::parse(&unit, WIDE).map_err(wide_error)?,
            budget,
        )?;
    }
    if rendered.starts_with('-') && rounded != wide_zero(budget)? {
        wide_sub(&wide_zero(budget)?, &rounded, budget)
    } else {
        Ok(rounded)
    }
}

fn wide_zero(budget: &EvalBudget) -> Result<Wide, Fault> {
    wide(Decimal::ZERO, budget)
}

fn wide_one(budget: &EvalBudget) -> Result<Wide, Fault> {
    wide(Decimal::from(1), budget)
}

fn scaled_integers(values: &[Decimal], scale: u8, budget: &EvalBudget) -> Result<Vec<Wide>, Fault> {
    charge(budget, values.len().saturating_add(1))?;
    let factor_text = format!("1{}", "0".repeat(usize::from(scale)));
    let factor = Wide::parse(&factor_text, WIDE).map_err(wide_error)?;
    let mut result = Vec::new();
    result
        .try_reserve_exact(values.len())
        .map_err(|_| Fault::from("Could not reserve exact matrix values."))?;
    for value in values {
        result.push(wide_mul(&wide(*value, budget)?, &factor, budget)?);
    }
    Ok(result)
}

fn exact_div(numerator: &Wide, denominator: &Wide, budget: &EvalBudget) -> Result<Wide, Fault> {
    let quotient = wide_div(numerator, denominator, 0, budget)?;
    let restored = wide_mul(&quotient, denominator, budget)?;
    if restored != *numerator {
        return Err(Fault::from(
            "Exact matrix elimination produced a non-integral division.",
        ));
    }
    Ok(quotient)
}

fn rank(
    mut values: Vec<Vec<Wide>>,
    rows: usize,
    columns: usize,
    budget: &EvalBudget,
) -> Result<usize, Fault> {
    charge(budget, shape_work(rows, columns, rows.max(columns))?)?;
    let mut pivot_row = 0;
    let mut previous = wide_one(budget)?;
    let zero = wide_zero(budget)?;
    for column in 0..columns {
        let Some(found) = (pivot_row..rows).find(|&row| values[row][column] != zero) else {
            continue;
        };
        values.swap(pivot_row, found);
        let pivot = values[pivot_row][column].clone();
        for row in (pivot_row + 1)..rows {
            let factor = values[row][column].clone();
            for next_column in (column + 1)..columns {
                let first = wide_mul(&values[row][next_column], &pivot, budget)?;
                let second = wide_mul(&factor, &values[pivot_row][next_column], budget)?;
                let numerator = wide_sub(&first, &second, budget)?;
                values[row][next_column] = if pivot_row == 0 {
                    numerator
                } else {
                    exact_div(&numerator, &previous, budget)?
                };
            }
            values[row][column] = zero.clone();
        }
        previous = pivot;
        pivot_row += 1;
        if pivot_row == rows {
            break;
        }
    }
    Ok(pivot_row)
}

fn exact_integer_matrix(
    values: &[Decimal],
    rows: usize,
    columns: usize,
    scale: u8,
    budget: &EvalBudget,
) -> Result<Vec<Vec<Wide>>, Fault> {
    let scaled = scaled_integers(values, scale, budget)?;
    let mut matrix = Vec::new();
    matrix
        .try_reserve_exact(rows)
        .map_err(|_| Fault::from("Could not reserve exact matrix rows."))?;
    for row in 0..rows {
        let start = row
            .checked_mul(columns)
            .ok_or_else(|| Fault::from("Matrix row offset overflowed."))?;
        let mut values = Vec::new();
        values
            .try_reserve_exact(columns)
            .map_err(|_| Fault::from("Could not reserve exact matrix row."))?;
        values.extend_from_slice(&scaled[start..start + columns]);
        matrix.push(values);
    }
    Ok(matrix)
}

fn determinant_scaled(
    mut values: Vec<Vec<Wide>>,
    size: usize,
    budget: &EvalBudget,
) -> Result<Wide, Fault> {
    if size == 1 {
        return Ok(values[0][0].clone());
    }
    let mut previous = wide_one(budget)?;
    let zero = wide_zero(budget)?;
    let mut negative = false;
    for pivot_index in 0..(size - 1) {
        let Some(found) = (pivot_index..size).find(|&row| values[row][pivot_index] != zero) else {
            return Ok(zero);
        };
        if found != pivot_index {
            values.swap(pivot_index, found);
            negative = !negative;
        }
        let pivot = values[pivot_index][pivot_index].clone();
        for row in (pivot_index + 1)..size {
            for column in (pivot_index + 1)..size {
                let first = wide_mul(&values[row][column], &pivot, budget)?;
                let second = wide_mul(
                    &values[row][pivot_index],
                    &values[pivot_index][column],
                    budget,
                )?;
                let numerator = wide_sub(&first, &second, budget)?;
                values[row][column] = if pivot_index == 0 {
                    numerator
                } else {
                    exact_div(&numerator, &previous, budget)?
                };
            }
            values[row][pivot_index] = zero.clone();
        }
        previous = pivot;
    }
    let determinant = values[size - 1][size - 1].clone();
    if negative {
        wide_sub(&zero, &determinant, budget)
    } else {
        Ok(determinant)
    }
}

fn divide_power_of_ten(value: &Wide, places: usize, budget: &EvalBudget) -> Result<Wide, Fault> {
    if places == 0 || value == &wide_zero(budget)? {
        return Ok(value.clone());
    }
    let divisor_text = format!("1{}", "0".repeat(places));
    budget.spend(Some(divisor_text.len()))?;
    let divisor = Wide::parse(&divisor_text, WIDE).map_err(wide_error)?;
    let result = wide_div(value, &divisor, places, budget)?;
    if wide_mul(&result, &divisor, budget)? != *value {
        return Err(Fault::from(
            "Exact determinant scaling was not representable.",
        ));
    }
    Ok(result)
}

fn wide_matrix(
    values: &[Decimal],
    rows: usize,
    columns: usize,
    budget: &EvalBudget,
) -> Result<Vec<Vec<Wide>>, Fault> {
    charge(budget, values.len().saturating_add(1))?;
    let mut matrix = Vec::new();
    matrix
        .try_reserve_exact(rows)
        .map_err(|_| Fault::from("Could not reserve matrix rows."))?;
    for row in 0..rows {
        let mut entries = Vec::new();
        entries
            .try_reserve_exact(columns)
            .map_err(|_| Fault::from("Could not reserve matrix row."))?;
        for column in 0..columns {
            entries.push(wide(values[row * columns + column], budget)?);
        }
        matrix.push(entries);
    }
    Ok(matrix)
}

fn square_matrix(rows: usize, columns: usize) -> Result<(), Fault> {
    if rows != columns {
        Err(Fault::skippable(
            "This operation needs a square matrix with matching row and column counts.",
        ))
    } else {
        Ok(())
    }
}

fn algebra_size(size: usize) -> Result<(), Fault> {
    if size == 0 || size > MAX_ALGEBRA_DIMENSION {
        Err(Fault::from(format!(
            "Linear algebra supports square dimensions from 1 through {MAX_ALGEBRA_DIMENSION}."
        )))
    } else {
        Ok(())
    }
}

fn bareiss_rank(
    values: &[Decimal],
    rows: usize,
    columns: usize,
    budget: &EvalBudget,
) -> Result<usize, Fault> {
    let scale = values.iter().map(|value| value.scale()).max().unwrap_or(0);
    let matrix = exact_integer_matrix(values, rows, columns, scale, budget)?;
    rank(matrix, rows, columns, budget)
}

fn inverse_values(
    values: &[Decimal],
    size: usize,
    places: usize,
    budget: &EvalBudget,
) -> Result<Vec<Decimal>, Fault> {
    charge(
        budget,
        shape_work(size, size.saturating_mul(2), size.saturating_mul(4))?,
    )?;
    let mut rows = wide_matrix(values, size, size, budget)?;
    for (index, row) in rows.iter_mut().enumerate() {
        row.try_reserve_exact(size)
            .map_err(|_| Fault::from("Could not reserve inverse workspace."))?;
        for column in 0..size {
            row.push(wide(
                if index == column {
                    Decimal::from(1)
                } else {
                    Decimal::ZERO
                },
                budget,
            )?);
        }
    }
    eliminate(&mut rows, size, budget)?;
    let mut result = Vec::new();
    result
        .try_reserve_exact(size.saturating_mul(size))
        .map_err(|_| Fault::from("Could not reserve inverse result."))?;
    for (index, row) in rows.into_iter().enumerate() {
        let diagonal = row[index].clone();
        for value in &row[size..] {
            let quotient = wide_div(value, &diagonal, places, budget)?;
            result.push(narrow(&round_wide(&quotient, places, budget)?, budget)?);
        }
    }
    Ok(result)
}

fn solve_values(
    values: &[Decimal],
    rhs: &[Decimal],
    size: usize,
    places: usize,
    budget: &EvalBudget,
) -> Result<Vec<Decimal>, Fault> {
    let mut augmented = Vec::new();
    augmented
        .try_reserve_exact(values.len().saturating_add(rhs.len()))
        .map_err(|_| Fault::from("Could not reserve augmented matrix."))?;
    for row in 0..size {
        augmented.extend_from_slice(&values[row * size..(row + 1) * size]);
        augmented.push(rhs[row]);
    }
    let coefficients_rank = bareiss_rank(values, size, size, budget)?;
    let augmented_rank = bareiss_rank(&augmented, size, size + 1, budget)?;
    if coefficients_rank < size {
        if augmented_rank > coefficients_rank {
            return Err(Fault::skippable(
                "This system is inconsistent: its equations have no common solution.",
            ));
        }
        return Err(Fault::skippable(
            "This system is singular: it does not have one unique solution.",
        ));
    }
    charge(budget, shape_work(size, size + 1, size.saturating_mul(3))?)?;
    let mut rows = wide_matrix(&augmented, size, size + 1, budget)?;
    eliminate(&mut rows, size, budget)?;
    rows.into_iter()
        .enumerate()
        .map(|(index, row)| {
            let quotient = wide_div(&row[size], &row[index], places, budget)?;
            narrow(&round_wide(&quotient, places, budget)?, budget)
        })
        .collect()
}

/// Fraction-free (Bareiss) full Gauss-Jordan reduction: eliminates every column
/// using only exact integer-style arithmetic (multiply, subtract, and an exact
/// division by the previous pivot that is checked to have no remainder), so no
/// rounding occurs until the caller performs a single final division of each
/// augmented entry by its row's diagonal value. Rounding at every intermediate
/// pivot step (as this function used to do) compounds error across steps and
/// can silently return a substantially wrong result; see the regression test
/// `inverse_and_solve_avoid_incremental_rounding_error`.
fn eliminate(rows: &mut [Vec<Wide>], columns: usize, budget: &EvalBudget) -> Result<(), Fault> {
    let width = rows.first().map_or(0, Vec::len);
    let zero = wide_zero(budget)?;
    let mut previous = wide_one(budget)?;
    for column in 0..columns {
        let pivot_index = (column..rows.len())
            .find(|&row| rows[row][column] != zero)
            .ok_or_else(|| Fault::skippable("The matrix is singular."))?;
        rows.swap(column, pivot_index);
        let pivot = rows[column][column].clone();
        for row in 0..rows.len() {
            if row == column {
                continue;
            }
            let factor = rows[row][column].clone();
            for next_column in 0..width {
                if next_column == column {
                    continue;
                }
                let first = wide_mul(&rows[row][next_column], &pivot, budget)?;
                let second = wide_mul(&factor, &rows[column][next_column], budget)?;
                let numerator = wide_sub(&first, &second, budget)?;
                rows[row][next_column] = if column == 0 {
                    numerator
                } else {
                    exact_div(&numerator, &previous, budget)?
                };
            }
            rows[row][column] = zero.clone();
        }
        previous = pivot;
    }
    Ok(())
}

fn ceil_whole_abs(value: Decimal) -> Result<u128, Fault> {
    let text = value.to_string();
    let unsigned = text.strip_prefix('-').unwrap_or(&text);
    let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    let integer = whole
        .parse::<u128>()
        .map_err(|_| Fault::from("Vector magnitude exceeds the host work limit."))?;
    if fraction.bytes().any(|byte| byte != b'0') {
        integer
            .checked_add(1)
            .ok_or_else(|| Fault::from("Vector magnitude exceeds the host work limit."))
    } else {
        Ok(integer)
    }
}

fn scaled_wide(value: u128, places: usize, budget: &EvalBudget) -> Result<Wide, Fault> {
    let digits = value.to_string();
    let text = if places == 0 {
        digits
    } else if digits.len() <= places {
        format!("0.{}{}", "0".repeat(places - digits.len()), digits)
    } else {
        let split = digits.len() - places;
        format!("{}.{}", &digits[..split], &digits[split..])
    };
    budget.spend(Some(text.len()))?;
    Wide::parse(&text, WIDE).map_err(wide_error)
}

fn norm(values: &[Decimal], places: usize, budget: &EvalBudget) -> Result<Decimal, Fault> {
    nonempty(values, "A vector norm")?;
    charge(budget, values.len().saturating_mul(2).saturating_add(1))?;
    let mut sum = wide_zero(budget)?;
    for value in values {
        let item = wide(*value, budget)?;
        sum = wide_add(&sum, &wide_mul(&item, &item, budget)?, budget)?;
    }
    if sum == wide_zero(budget)? {
        return Ok(Decimal::ZERO);
    }

    // sqrt(n) <= 100 for the maximum permitted 10,000-element vector.
    let mut max_whole = 0;
    for value in values {
        max_whole = max_whole.max(ceil_whole_abs(*value)?);
    }
    let upper = max_whole
        .checked_mul(100)
        .and_then(|value| value.checked_mul(10u128.checked_pow(places as u32)?))
        .ok_or_else(|| Fault::from("Vector magnitude exceeds the host work limit."))?;
    let mut low = 0u128;
    let mut high = upper
        .checked_add(1)
        .ok_or_else(|| Fault::from("Vector magnitude exceeds the host work limit."))?;
    while high - low > 1 {
        charge(budget, 1)?;
        let middle = low + (high - low) / 2;
        let candidate = scaled_wide(middle, places, budget)?;
        let square = wide_mul(&candidate, &candidate, budget)?;
        if wide_cmp(&square, &sum, budget)? != std::cmp::Ordering::Greater {
            low = middle;
        } else {
            high = middle;
        }
    }
    let threshold = scaled_wide(
        low.checked_mul(2)
            .and_then(|value| value.checked_add(1))
            .and_then(|value| value.checked_mul(5))
            .ok_or_else(|| Fault::from("Vector magnitude exceeds the host work limit."))?,
        places + 1,
        budget,
    )?;
    let threshold_square = wide_mul(&threshold, &threshold, budget)?;
    let rounded = if wide_cmp(&sum, &threshold_square, budget)? != std::cmp::Ordering::Less {
        low + 1
    } else {
        low
    };
    let result = scaled_wide(rounded, places, budget)?;
    narrow(&result, budget)
}

fn run_matrix(name: &str, args: Vec<Value>, budget: &EvalBudget) -> Result<Value, Fault> {
    match name {
        "matrix.identity" => {
            let size = whole(number(&args[0])?, 1, MAX_MATRIX_SIDE as i64, "Matrix size")?;
            let count = size
                .checked_mul(size)
                .ok_or_else(|| Fault::from("Matrix dimensions exceed the host limit."))?;
            charge(budget, count.saturating_add(1))?;
            let mut values = Vec::new();
            values
                .try_reserve_exact(count)
                .map_err(|_| Fault::from("Could not reserve identity matrix."))?;
            values.resize(count, Decimal::ZERO);
            for index in 0..size {
                values[index * size + index] = Decimal::from(1);
            }
            make_matrix(size, size, values, budget)
        }
        "matrix.diagonal" => {
            let diagonal = numbers(&args[0], budget)?;
            nonempty(&diagonal, "A diagonal matrix")?;
            let size = diagonal.len();
            if size > MAX_MATRIX_SIDE {
                return Err(Fault::from("Diagonal exceeds the host matrix limit."));
            }
            let count = size
                .checked_mul(size)
                .ok_or_else(|| Fault::from("Matrix dimensions exceed the host limit."))?;
            charge(budget, count.saturating_add(1))?;
            let mut values = Vec::new();
            values
                .try_reserve_exact(count)
                .map_err(|_| Fault::from("Could not reserve diagonal matrix."))?;
            values.resize(count, Decimal::ZERO);
            for (index, value) in diagonal.into_iter().enumerate() {
                values[index * size + index] = value;
            }
            make_matrix(size, size, values, budget)
        }
        "matrix.is_square" => {
            let Value::Fixed(matrix) = &args[0] else {
                return Err(Fault::from("Expected a numeric matrix."));
            };
            let matrix = matrix.borrow();
            charge(budget, 1)?;
            Ok(Value::Boolean(
                matrix.kind == FixedKind::Matrix && matrix.first == matrix.columns,
            ))
        }
        "matrix.trace" => {
            let (rows, columns, values) = matrix(&args[0], budget)?;
            square_matrix(rows, columns)?;
            charge(budget, rows.saturating_add(1))?;
            let mut total = wide_zero(budget)?;
            for index in 0..rows {
                total = wide_add(
                    &total,
                    &wide(values[index * columns + index], budget)?,
                    budget,
                )?;
            }
            narrow(&total, budget).map(Value::Number)
        }
        "matrix.determinant" => {
            let (rows, columns, values) = matrix(&args[0], budget)?;
            square_matrix(rows, columns)?;
            algebra_size(rows)?;
            charge(budget, shape_work(rows, columns, rows.saturating_mul(8))?)?;
            let scale = values.iter().map(|value| value.scale()).max().unwrap_or(0);
            let exact = exact_integer_matrix(&values, rows, columns, scale, budget)?;
            let determinant = determinant_scaled(exact, rows, budget)?;
            divide_power_of_ten(
                &determinant,
                usize::from(scale)
                    .checked_mul(rows)
                    .ok_or_else(|| Fault::from("Determinant scale exceeds the host limit."))?,
                budget,
            )
            .and_then(|result| narrow(&result, budget))
            .map(Value::Number)
        }
        "matrix.inverse" => {
            let (rows, columns, values) = matrix(&args[0], budget)?;
            square_matrix(rows, columns)?;
            algebra_size(rows)?;
            let places = precision(number(&args[1])?)?;
            let rank = bareiss_rank(&values, rows, columns, budget)?;
            if rank != rows {
                return Err(Fault::skippable("A singular matrix has no inverse."));
            }
            make_matrix(
                rows,
                columns,
                inverse_values(&values, rows, places, budget)?,
                budget,
            )
        }
        "matrix.solve" => {
            let (rows, columns, values) = matrix(&args[0], budget)?;
            square_matrix(rows, columns)?;
            algebra_size(rows)?;
            let rhs = numbers(&args[1], budget)?;
            if rhs.len() != rows {
                return Err(Fault::skippable(format!(
                    "The right-hand vector has {} values; the matrix needs {rows}.",
                    rhs.len()
                )));
            }
            let places = precision(number(&args[2])?)?;
            solve_values(&values, &rhs, rows, places, budget)
                .and_then(|result| make_numbers(result, budget))
        }
        _ => Err(Fault::from("Unknown matrix library function.")),
    }
}

pub(super) fn call(name: &str, args: Vec<Value>, budget: &EvalBudget) -> Result<Value, Fault> {
    match name.split_once('.').map(|(namespace, _)| namespace) {
        Some("matrix") => run_matrix(name, args, budget),
        Some("vector") => run_vector(name, args, budget),
        _ => Err(Fault::from("Unknown matrix or vector library function.")),
    }
}

fn run_vector(name: &str, args: Vec<Value>, budget: &EvalBudget) -> Result<Value, Fault> {
    match name {
        "vector.add" => {
            let left = numbers(&args[0], budget)?;
            let right = numbers(&args[1], budget)?;
            nonempty(&left, "Vector addition")?;
            if left.len() != right.len() {
                return Err(Fault::skippable(
                    "Vector addition needs two lists with the same number of items.",
                ));
            }
            charge(budget, left.len().saturating_add(1))?;
            let mut result = Vec::new();
            result
                .try_reserve_exact(left.len())
                .map_err(|_| Fault::from("Could not reserve vector sum."))?;
            for (left, right) in left.into_iter().zip(right) {
                result.push(left.checked_add(right).map_err(arithmetic)?);
            }
            make_numbers(result, budget)
        }
        "vector.scale" => {
            let values = numbers(&args[0], budget)?;
            nonempty(&values, "Vector scaling")?;
            let factor = number(&args[1])?;
            charge(budget, values.len().saturating_add(1))?;
            let mut result = Vec::new();
            result
                .try_reserve_exact(values.len())
                .map_err(|_| Fault::from("Could not reserve scaled vector."))?;
            for value in values {
                result.push(value.checked_mul(factor).map_err(arithmetic)?);
            }
            make_numbers(result, budget)
        }
        "vector.dot" => {
            let left = numbers(&args[0], budget)?;
            let right = numbers(&args[1], budget)?;
            nonempty(&left, "A dot product")?;
            if left.len() != right.len() {
                return Err(Fault::skippable(
                    "A dot product needs two vectors with the same number of items.",
                ));
            }
            charge(budget, left.len().saturating_mul(2).saturating_add(1))?;
            let mut total = wide_zero(budget)?;
            for (left, right) in left.into_iter().zip(right) {
                let product = wide_mul(&wide(left, budget)?, &wide(right, budget)?, budget)?;
                total = wide_add(&total, &product, budget)?;
            }
            narrow(&total, budget).map(Value::Number)
        }
        "vector.norm" => {
            let values = numbers(&args[0], budget)?;
            let places = precision(number(&args[1])?)?;
            norm(&values, places, budget).map(Value::Number)
        }
        _ => Err(Fault::from("Unknown vector library function.")),
    }
}
