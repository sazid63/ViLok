//! Proposal-only left anti-join over existing typed tables, never host data.
#![forbid(unsafe_code)]

use vilok::{
    decimal::Decimal,
    table_prototype::{Cell, Table, TableBudget},
};

type R<T> = Result<T, String>;

fn charge(work: &mut usize, limit: TableBudget, amount: usize) -> R<()> {
    *work = work
        .checked_add(amount)
        .filter(|v| *v <= limit.max_work)
        .ok_or("anti-join work limit exceeded")?;
    Ok(())
}

fn add_checked(a: usize, b: usize) -> R<usize> {
    a.checked_add(b)
        .ok_or_else(|| "anti-join size overflow".into())
}

fn cell_bytes(cell: &Cell) -> usize {
    match cell {
        Cell::Flag(_) => 1,
        Cell::Text(s) | Cell::Number(s) => s.len(),
    }
}

fn column_index(table: &Table, name: &str) -> R<usize> {
    table
        .schema()
        .iter()
        .position(|col| col.name == name)
        .ok_or_else(|| "unknown join column".into())
}

#[derive(PartialEq)]
enum Key<'a> {
    Number(Decimal),
    Text(&'a str),
    Flag(bool),
}

fn extract_keys<'a>(
    table: &'a Table,
    col_idx: usize,
    limit: TableBudget,
    work: &mut usize,
) -> R<Vec<Key<'a>>> {
    let mut out = Vec::new();
    out.try_reserve_exact(table.row_count())
        .map_err(|_| "anti-join memory limit exceeded")?;
    for row in table.rows() {
        charge(work, limit, cell_bytes(&row[col_idx]).max(1))?;
        out.push(match &row[col_idx] {
            Cell::Text(s) => Key::Text(s),
            Cell::Flag(b) => Key::Flag(*b),
            Cell::Number(s) => {
                Key::Number(Decimal::parse(s).map_err(|_| "join key is outside Number range")?)
            }
        });
    }
    Ok(out)
}

fn keys_equal(a: &Key, b: &Key, limit: TableBudget, work: &mut usize) -> R<bool> {
    let cost = match (a, b) {
        (Key::Text(x), Key::Text(y)) => x.len().min(y.len()).max(1),
        _ => 1,
    };
    charge(work, limit, cost)?;
    Ok(a == b)
}

/// Returns a new table containing all rows from `left` whose `left_key` has no
/// matching `right_key` in `right`, preserving left input order.
pub fn anti_join(
    left: &Table,
    left_key: &str,
    right: &Table,
    right_key: &str,
    limit: TableBudget,
    max_cells: usize,
) -> R<Table> {
    let mut work = 0;
    left.validate_for_budget(limit, &mut work)?;
    right.validate_for_budget(limit, &mut work)?;

    let li = column_index(left, left_key)?;
    let ri = column_index(right, right_key)?;
    if left.schema()[li].kind != right.schema()[ri].kind {
        return Err("join columns have incompatible types".into());
    }

    let width = left.schema().len();
    if width > limit.max_columns {
        return Err("anti-join column limit exceeded".into());
    }
    let mut total_bytes = 0usize;
    for col in left.schema() {
        total_bytes = add_checked(total_bytes, col.name.len())?;
    }
    if total_bytes > limit.max_bytes {
        return Err("anti-join schema exceeds byte limit".into());
    }

    let l_keys = extract_keys(left, li, limit, &mut work)?;
    let r_keys = extract_keys(right, ri, limit, &mut work)?;

    let mut kept = Vec::new();
    for (i, lk) in l_keys.iter().enumerate() {
        let mut matched = false;
        for rk in &r_keys {
            if keys_equal(lk, rk, limit, &mut work)? {
                matched = true;
                break;
            }
        }
        if matched {
            continue;
        }

        let next_count = add_checked(kept.len(), 1)?;
        if next_count > limit.max_rows
            || next_count.checked_mul(width).is_none_or(|v| v > max_cells)
        {
            return Err("anti-join output row or cell limit exceeded".into());
        }
        for cell in &left.rows()[i] {
            charge(&mut work, limit, 1)?;
            total_bytes = add_checked(total_bytes, cell_bytes(cell))?;
            if total_bytes > limit.max_bytes {
                return Err("anti-join output byte limit exceeded".into());
            }
        }
        kept.push(i);
    }

    let mut result = Table::empty(left.schema().to_vec(), limit)?;
    let mut rows = Vec::new();
    rows.try_reserve_exact(kept.len())
        .map_err(|_| "anti-join memory limit exceeded")?;
    for i in kept {
        charge(&mut work, limit, width)?;
        rows.push(left.rows()[i].clone());
    }
    result.add_rows_with_work(rows, limit, &mut work)?;
    Ok(result)
}
