#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};

pub const DEFAULT_MAX_INPUT_ROWS: usize = 4096;
pub const DEFAULT_MAX_OUTPUT_ROWS: usize = 16_384;
pub const DEFAULT_MAX_OUTPUT_CELLS: usize = 65_536;
pub const DEFAULT_MAX_OUTPUT_TEXT_BYTES: usize = 262_144;
pub const DEFAULT_MAX_WORK_UNITS: usize = 65_536;

/// Explicit scalar kinds with no implicit coercions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScalarKind {
    Int,
    Text,
    Bool,
}

/// Typed cell value used in the standalone full outer join prototype.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum CellValue {
    Int(i64),
    Text(String),
    Bool(bool),
}

impl CellValue {
    pub fn kind(&self) -> ScalarKind {
        match self {
            Self::Int(_) => ScalarKind::Int,
            Self::Text(_) => ScalarKind::Text,
            Self::Bool(_) => ScalarKind::Bool,
        }
    }

    pub fn text_bytes(&self) -> usize {
        match self {
            Self::Text(s) => s.len(),
            Self::Int(_) | Self::Bool(_) => 0,
        }
    }
}

/// Explicit typed representation of a possibly missing join side.
/// Avoids inventing a language-level null literal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MatchState<T> {
    Present(T),
    Missing,
}

/// One typed column in a table schema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnDef {
    pub name: String,
    pub kind: ScalarKind,
}

/// Immutable typed table with explicit schema and ordered rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    pub columns: Vec<ColumnDef>,
    pub rows: Vec<Vec<CellValue>>,
}

/// Output schema policy for handling non-key column name collisions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollisionPolicy {
    /// Reject any overlapping non-key column name between left and right schemas.
    Reject,
    /// Prefix non-key columns with `left.` and `right.` in the output schema.
    PrefixSides,
}

/// Hard bounds checked before expanding or allocating the join output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JoinLimits {
    pub max_input_rows: usize,
    pub max_output_rows: usize,
    pub max_output_cells: usize,
    pub max_output_text_bytes: usize,
    pub max_work_units: usize,
}

impl Default for JoinLimits {
    fn default() -> Self {
        Self {
            max_input_rows: DEFAULT_MAX_INPUT_ROWS,
            max_output_rows: DEFAULT_MAX_OUTPUT_ROWS,
            max_output_cells: DEFAULT_MAX_OUTPUT_CELLS,
            max_output_text_bytes: DEFAULT_MAX_OUTPUT_TEXT_BYTES,
            max_work_units: DEFAULT_MAX_WORK_UNITS,
        }
    }
}

/// Documented output schema for a full outer join.
///
/// Unresolved missing-value design: callers consume `MatchState<Vec<CellValue>>`
/// per side rather than a flattened row containing an implicit null literal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinOutputSchema {
    pub join_key: String,
    pub key_kind: ScalarKind,
    pub left_columns: Vec<ColumnDef>,
    pub right_columns: Vec<ColumnDef>,
}

/// One row emitted by a full outer join.
///
/// Order invariant: all left rows appear in original left order (matched rows expanded
/// in original right order for duplicate keys), followed by unmatched right rows in
/// original right order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinedRow {
    pub key: CellValue,
    pub left: MatchState<Vec<CellValue>>,
    pub right: MatchState<Vec<CellValue>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FullOuterJoinResult {
    pub schema: JoinOutputSchema,
    pub rows: Vec<JoinedRow>,
    pub projected_rows: usize,
    pub projected_cells: usize,
    pub projected_text_bytes: usize,
    pub work_units: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JoinError {
    DuplicateColumn {
        side: &'static str,
        column: String,
    },
    MissingJoinKey {
        side: &'static str,
        key: String,
    },
    JoinKeyKindMismatch {
        left_kind: ScalarKind,
        right_kind: ScalarKind,
    },
    SchemaCollision {
        column: String,
    },
    RowWidthMismatch {
        side: &'static str,
        row: usize,
        expected: usize,
        found: usize,
    },
    CellKindMismatch {
        side: &'static str,
        row: usize,
        column: String,
        expected: ScalarKind,
        found: ScalarKind,
    },
    InputRowLimitExceeded {
        side: &'static str,
        found: usize,
        max_input_rows: usize,
    },
    OutputRowOverflow,
    OutputRowLimitExceeded {
        projected_rows: usize,
        max_output_rows: usize,
    },
    OutputCellLimitExceeded {
        projected_cells: usize,
        max_output_cells: usize,
    },
    OutputTextByteLimitExceeded {
        projected_text_bytes: usize,
        max_output_text_bytes: usize,
    },
    WorkLimitExceeded {
        max_work_units: usize,
    },
}

fn validate_table(
    table: &Table,
    side: &'static str,
    join_key: &str,
    limits: &JoinLimits,
) -> Result<(usize, ScalarKind), JoinError> {
    if table.rows.len() > limits.max_input_rows {
        return Err(JoinError::InputRowLimitExceeded {
            side,
            found: table.rows.len(),
            max_input_rows: limits.max_input_rows,
        });
    }

    let mut seen_cols = BTreeSet::new();
    let mut key_idx = None;
    let mut key_kind = None;
    for (idx, col) in table.columns.iter().enumerate() {
        if !seen_cols.insert(col.name.as_str()) {
            return Err(JoinError::DuplicateColumn {
                side,
                column: col.name.clone(),
            });
        }
        if col.name == join_key {
            key_idx = Some(idx);
            key_kind = Some(col.kind);
        }
    }

    let (key_idx, key_kind) = key_idx
        .zip(key_kind)
        .ok_or_else(|| JoinError::MissingJoinKey {
            side,
            key: join_key.to_string(),
        })?;

    for (r_idx, row) in table.rows.iter().enumerate() {
        if row.len() != table.columns.len() {
            return Err(JoinError::RowWidthMismatch {
                side,
                row: r_idx,
                expected: table.columns.len(),
                found: row.len(),
            });
        }
        for (c_idx, cell) in row.iter().enumerate() {
            let expected = table.columns[c_idx].kind;
            let found = cell.kind();
            if found != expected {
                return Err(JoinError::CellKindMismatch {
                    side,
                    row: r_idx,
                    column: table.columns[c_idx].name.clone(),
                    expected,
                    found,
                });
            }
        }
    }

    Ok((key_idx, key_kind))
}

fn row_text_bytes(row: &[CellValue]) -> Result<usize, JoinError> {
    let mut total = 0usize;
    for cell in row {
        total = total
            .checked_add(cell.text_bytes())
            .ok_or(JoinError::OutputRowOverflow)?;
    }
    Ok(total)
}

fn tick_work(work: &mut usize, max_work: usize) -> Result<(), JoinError> {
    *work = work.checked_add(1).ok_or(JoinError::WorkLimitExceeded {
        max_work_units: max_work,
    })?;
    if *work > max_work {
        return Err(JoinError::WorkLimitExceeded {
            max_work_units: max_work,
        });
    }
    Ok(())
}

fn account_output(
    projected_rows: &mut usize,
    projected_cells: &mut usize,
    projected_text_bytes: &mut usize,
    add_rows: usize,
    add_cells: usize,
    add_text_bytes: usize,
    limits: &JoinLimits,
) -> Result<(), JoinError> {
    *projected_rows = projected_rows
        .checked_add(add_rows)
        .ok_or(JoinError::OutputRowOverflow)?;
    if *projected_rows > limits.max_output_rows {
        return Err(JoinError::OutputRowLimitExceeded {
            projected_rows: *projected_rows,
            max_output_rows: limits.max_output_rows,
        });
    }

    *projected_cells = projected_cells
        .checked_add(add_cells)
        .ok_or(JoinError::OutputRowOverflow)?;
    if *projected_cells > limits.max_output_cells {
        return Err(JoinError::OutputCellLimitExceeded {
            projected_cells: *projected_cells,
            max_output_cells: limits.max_output_cells,
        });
    }

    *projected_text_bytes = projected_text_bytes
        .checked_add(add_text_bytes)
        .ok_or(JoinError::OutputRowOverflow)?;
    if *projected_text_bytes > limits.max_output_text_bytes {
        return Err(JoinError::OutputTextByteLimitExceeded {
            projected_text_bytes: *projected_text_bytes,
            max_output_text_bytes: limits.max_output_text_bytes,
        });
    }

    Ok(())
}

/// Executes a standalone full outer join over two immutable typed tables.
///
/// Precomputes exact projected output rows, copied cells, and copied text bytes with
/// checked arithmetic before allocating the result vector. Preserves left order for
/// matched and left-only rows, then emits unmatched right rows in their original right order.
pub fn full_outer_join(
    left: &Table,
    right: &Table,
    join_key: &str,
    collision_policy: CollisionPolicy,
    limits: &JoinLimits,
) -> Result<FullOuterJoinResult, JoinError> {
    let (left_key_idx, left_key_kind) = validate_table(left, "left", join_key, limits)?;
    let (right_key_idx, right_key_kind) = validate_table(right, "right", join_key, limits)?;

    if left_key_kind != right_key_kind {
        return Err(JoinError::JoinKeyKindMismatch {
            left_kind: left_key_kind,
            right_kind: right_key_kind,
        });
    }

    let left_names: BTreeSet<&str> = left
        .columns
        .iter()
        .map(|c| c.name.as_str())
        .filter(|&n| n != join_key)
        .collect();
    for col in &right.columns {
        if col.name != join_key
            && left_names.contains(col.name.as_str())
            && collision_policy == CollisionPolicy::Reject
        {
            return Err(JoinError::SchemaCollision {
                column: col.name.clone(),
            });
        }
    }

    let mut work: usize = 0;

    // Precompute per-row text bytes and index right rows by exact join key.
    let mut right_row_bytes = Vec::with_capacity(right.rows.len());
    let mut right_groups: BTreeMap<&CellValue, (Vec<usize>, usize)> = BTreeMap::new();
    for (r_idx, row) in right.rows.iter().enumerate() {
        tick_work(&mut work, limits.max_work_units)?;
        let bytes = row_text_bytes(row)?;
        right_row_bytes.push(bytes);
        let entry = right_groups
            .entry(&row[right_key_idx])
            .or_insert_with(|| (Vec::new(), 0));
        entry.0.push(r_idx);
        entry.1 = entry
            .1
            .checked_add(bytes)
            .ok_or(JoinError::OutputRowOverflow)?;
    }

    let left_width = left.columns.len();
    let right_width = right.columns.len();
    let matched_row_width = left_width
        .checked_add(right_width)
        .ok_or(JoinError::OutputRowOverflow)?;

    // Precompute exact projected rows, copied cells, and copied text bytes before allocation.
    let mut projected_rows: usize = 0;
    let mut projected_cells: usize = 0;
    let mut projected_text_bytes: usize = 0;
    let mut matched_right_keys: BTreeSet<&CellValue> = BTreeSet::new();

    for lrow in &left.rows {
        tick_work(&mut work, limits.max_work_units)?;
        let key = &lrow[left_key_idx];
        let lbytes = row_text_bytes(lrow)?;
        if let Some((group, rbytes_sum)) = right_groups.get(key) {
            matched_right_keys.insert(key);
            let add_rows = group.len();
            let add_cells = add_rows
                .checked_mul(matched_row_width)
                .ok_or(JoinError::OutputRowOverflow)?;
            let add_text_bytes = lbytes
                .checked_mul(add_rows)
                .and_then(|lb| lb.checked_add(*rbytes_sum))
                .ok_or(JoinError::OutputRowOverflow)?;
            account_output(
                &mut projected_rows,
                &mut projected_cells,
                &mut projected_text_bytes,
                add_rows,
                add_cells,
                add_text_bytes,
                limits,
            )?;
        } else {
            account_output(
                &mut projected_rows,
                &mut projected_cells,
                &mut projected_text_bytes,
                1,
                left_width,
                lbytes,
                limits,
            )?;
        }
    }

    for (r_idx, rrow) in right.rows.iter().enumerate() {
        tick_work(&mut work, limits.max_work_units)?;
        if !matched_right_keys.contains(&rrow[right_key_idx]) {
            account_output(
                &mut projected_rows,
                &mut projected_cells,
                &mut projected_text_bytes,
                1,
                right_width,
                right_row_bytes[r_idx],
                limits,
            )?;
        }
    }

    let left_columns = left
        .columns
        .iter()
        .map(|c| {
            let name = if collision_policy == CollisionPolicy::PrefixSides && c.name != join_key {
                format!("left.{}", c.name)
            } else {
                c.name.clone()
            };
            ColumnDef { name, kind: c.kind }
        })
        .collect();
    let right_columns = right
        .columns
        .iter()
        .map(|c| {
            let name = if collision_policy == CollisionPolicy::PrefixSides && c.name != join_key {
                format!("right.{}", c.name)
            } else {
                c.name.clone()
            };
            ColumnDef { name, kind: c.kind }
        })
        .collect();

    let mut out = Vec::with_capacity(projected_rows);

    // Emit matched and left-only rows in original left order (duplicate keys in right order).
    for lrow in &left.rows {
        let key = &lrow[left_key_idx];
        if let Some((group, _)) = right_groups.get(key) {
            for &r_idx in group {
                tick_work(&mut work, limits.max_work_units)?;
                out.push(JoinedRow {
                    key: key.clone(),
                    left: MatchState::Present(lrow.clone()),
                    right: MatchState::Present(right.rows[r_idx].clone()),
                });
            }
        } else {
            tick_work(&mut work, limits.max_work_units)?;
            out.push(JoinedRow {
                key: key.clone(),
                left: MatchState::Present(lrow.clone()),
                right: MatchState::Missing,
            });
        }
    }

    // Emit unmatched right rows in original right order.
    for rrow in &right.rows {
        let key = &rrow[right_key_idx];
        if !matched_right_keys.contains(key) {
            tick_work(&mut work, limits.max_work_units)?;
            out.push(JoinedRow {
                key: key.clone(),
                left: MatchState::Missing,
                right: MatchState::Present(rrow.clone()),
            });
        }
    }

    Ok(FullOuterJoinResult {
        schema: JoinOutputSchema {
            join_key: join_key.to_string(),
            key_kind: left_key_kind,
            left_columns,
            right_columns,
        },
        rows: out,
        projected_rows,
        projected_cells,
        projected_text_bytes,
        work_units: work,
    })
}
