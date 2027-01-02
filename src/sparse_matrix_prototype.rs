//! Proposal-only fixed-shape sparse numeric matrix with bounded dense conversion.
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use vilok::{
    decimal::Decimal,
    matrix_prototype::{Matrix, MatrixLimits},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SparseLimits {
    pub max_rows: usize,
    pub max_columns: usize,
    pub max_nonzeros: usize,
    pub max_work: usize,
    pub dense: MatrixLimits,
}

impl Default for SparseLimits {
    fn default() -> Self {
        Self {
            max_rows: 1_000_000,
            max_columns: 1_000_000,
            max_nonzeros: 65_536,
            max_work: 1_000_000,
            dense: MatrixLimits::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SparseMatrix {
    rows: usize,
    columns: usize,
    entries: BTreeMap<(usize, usize), Decimal>,
}

fn charge(work: &mut usize, limit: usize, amount: usize) -> Result<(), String> {
    *work = work
        .checked_add(amount)
        .filter(|&v| v <= limit)
        .ok_or("sparse matrix work limit exceeded")?;
    Ok(())
}

fn check_dims(rows: usize, columns: usize, limits: SparseLimits) -> Result<(), String> {
    if rows == 0 || columns == 0 {
        return Err("matrix dimensions must be positive".into());
    }
    if rows > limits.max_rows || columns > limits.max_columns {
        return Err("matrix dimensions exceed sparse limits".into());
    }
    Ok(())
}

fn check_coord(row: usize, col: usize, rows: usize, cols: usize) -> Result<(), String> {
    if row == 0 || row > rows || col == 0 || col > cols {
        return Err(format!(
            "coordinate ({row}, {col}) is outside {rows}x{cols} matrix"
        ));
    }
    Ok(())
}

impl SparseMatrix {
    pub fn empty(
        rows: usize,
        columns: usize,
        limits: SparseLimits,
    ) -> Result<(Self, usize), String> {
        check_dims(rows, columns, limits)?;
        let mut work = 0;
        charge(&mut work, limits.max_work, 1)?;
        Ok((
            Self {
                rows,
                columns,
                entries: BTreeMap::new(),
            },
            work,
        ))
    }

    pub fn from_entries(
        rows: usize,
        columns: usize,
        raw: &[(usize, usize, Decimal)],
        limits: SparseLimits,
    ) -> Result<(Self, usize), String> {
        check_dims(rows, columns, limits)?;
        let mut work = 0;
        charge(&mut work, limits.max_work, raw.len().max(1))?;
        let mut seen = BTreeSet::new();
        let mut entries = BTreeMap::new();
        for &(r, c, v) in raw {
            check_coord(r, c, rows, columns)?;
            if !seen.insert((r, c)) {
                return Err(format!("duplicate sparse coordinate ({r}, {c})"));
            }
            if !v.is_zero() {
                if entries.len() >= limits.max_nonzeros {
                    return Err("sparse nonzero limit exceeded".into());
                }
                entries.insert((r, c), v);
            }
        }
        Ok((
            Self {
                rows,
                columns,
                entries,
            },
            work,
        ))
    }

    pub fn rows(&self) -> usize {
        self.rows
    }

    pub fn columns(&self) -> usize {
        self.columns
    }

    pub fn nonzero_count(&self) -> usize {
        self.entries.len()
    }

    pub fn entries(&self) -> Vec<(usize, usize, Decimal)> {
        self.entries.iter().map(|(&(r, c), &v)| (r, c, v)).collect()
    }

    pub fn get(&self, row: usize, column: usize) -> Result<Decimal, String> {
        check_coord(row, column, self.rows, self.columns)?;
        Ok(self
            .entries
            .get(&(row, column))
            .copied()
            .unwrap_or(Decimal::ZERO))
    }

    pub fn from_dense(matrix: &Matrix, limits: SparseLimits) -> Result<(Self, usize), String> {
        let mut work = 0;
        let first = matrix.row(1)?;
        let columns = first.len();
        if columns == 0 || columns > limits.max_columns {
            return Err("dense matrix column count exceeds sparse limits".into());
        }
        let mut entries = BTreeMap::new();
        let mut rows = 0usize;
        let mut row_vals = first;
        loop {
            rows += 1;
            if rows > limits.max_rows {
                return Err("dense matrix row count exceeds sparse limits".into());
            }
            charge(&mut work, limits.max_work, columns)?;
            for (c_idx, &val) in row_vals.iter().enumerate() {
                if !val.is_zero() {
                    if entries.len() >= limits.max_nonzeros {
                        return Err("sparse nonzero limit exceeded".into());
                    }
                    entries.insert((rows, c_idx + 1), val);
                }
            }
            match matrix.row(rows + 1) {
                Ok(next) => row_vals = next,
                Err(_) => break,
            }
        }
        Ok((
            Self {
                rows,
                columns,
                entries,
            },
            work,
        ))
    }

    pub fn to_dense(&self, limits: SparseLimits) -> Result<(Matrix, usize), String> {
        if self.rows > limits.dense.max_rows || self.columns > limits.dense.max_columns {
            return Err("sparse matrix exceeds dense dimension limits".into());
        }
        let cells = self
            .rows
            .checked_mul(self.columns)
            .filter(|&n| n <= limits.dense.max_elements)
            .ok_or("sparse matrix exceeds dense element limit")?;
        let mut work = 0;
        let total_work = cells.checked_add(self.entries.len());
        charge(&mut work, limits.max_work, total_work.unwrap_or(usize::MAX))?;

        let mut dense = Matrix::filled(self.rows, self.columns, Decimal::ZERO, limits.dense)?;
        for (&(r, c), &v) in &self.entries {
            dense.set(r, c, v)?;
        }
        Ok((dense, work))
    }
}
