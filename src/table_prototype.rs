//! Isolated, bounded typed in-memory table prototype.
//! No public ViLok syntax, host I/O, unsafe code, or external dependencies.

#![forbid(unsafe_code)]

pub const MAX_TABLE_ROWS: usize = 512;
pub const MAX_TABLE_COLUMNS: usize = 32;
pub const MAX_TABLE_BYTES: usize = 65_536;
pub const MAX_TABLE_CELL_BYTES: usize = 1_024;
pub const MAX_NUMBER_BYTES: usize = 64;
pub const MAX_TABLE_WORK: usize = 1_000_000;

/// Opt-in: trust rows that were checked when they were written, instead of checking
/// them all again before each change.
pub const TRUST_CHECKED_ROWS: bool = cfg!(feature = "candidate-table-costs");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnKind {
    Text,
    Number,
    Flag,
}

impl ColumnKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Number => "number",
            Self::Flag => "flag",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    pub name: String,
    pub kind: ColumnKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cell {
    Text(String),
    Number(String),
    Flag(bool),
}

impl Cell {
    fn kind(&self) -> ColumnKind {
        match self {
            Self::Text(_) => ColumnKind::Text,
            Self::Number(_) => ColumnKind::Number,
            Self::Flag(_) => ColumnKind::Flag,
        }
    }

    pub(crate) fn byte_size(&self) -> usize {
        match self {
            Self::Text(value) | Self::Number(value) => value.len(),
            Self::Flag(_) => 1,
        }
    }

    fn validate(&self, budget: TableBudget) -> Result<(), String> {
        if self.byte_size() > budget.max_cell_bytes {
            return Err(format!(
                "cell size {} exceeds limit {}",
                self.byte_size(),
                budget.max_cell_bytes
            ));
        }
        if let Self::Number(value) = self
            && (value.len() > MAX_NUMBER_BYTES || !is_exact_decimal(value))
        {
            return Err(format!("invalid exact number {value:?}"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TableBudget {
    pub max_rows: usize,
    pub max_columns: usize,
    pub max_bytes: usize,
    pub max_cell_bytes: usize,
    pub max_work: usize,
}

impl Default for TableBudget {
    fn default() -> Self {
        Self {
            max_rows: MAX_TABLE_ROWS,
            max_columns: MAX_TABLE_COLUMNS,
            max_bytes: MAX_TABLE_BYTES,
            max_cell_bytes: MAX_TABLE_CELL_BYTES,
            max_work: MAX_TABLE_WORK,
        }
    }
}

/// A fixed-schema table with ordered rows and one-based public row positions.
#[derive(Debug, Clone)]
pub struct Table {
    schema: Vec<Column>,
    rows: Vec<Vec<Cell>>,
    byte_size: usize,
    /// The largest cell ever accepted, in bytes. It never shrinks, so it is an upper
    /// bound on every retained cell and spares a scan of rows that were already checked.
    widest_cell: usize,
}

/// `widest_cell` is history, not content, so it does not take part in equality.
impl PartialEq for Table {
    fn eq(&self, other: &Self) -> bool {
        self.schema == other.schema && self.rows == other.rows
    }
}

impl Eq for Table {}

impl Table {
    pub fn empty(schema: Vec<Column>, budget: TableBudget) -> Result<Self, String> {
        validate_schema(&schema, budget)?;
        let byte_size = schema.iter().try_fold(0usize, |total, column| {
            total
                .checked_add(column.name.len())
                .ok_or_else(|| "table byte size overflow".to_string())
        })?;
        check_byte_limit(byte_size, budget)?;
        Ok(Self {
            schema,
            rows: Vec::new(),
            byte_size,
            widest_cell: 0,
        })
    }

    pub fn schema(&self) -> &[Column] {
        &self.schema
    }

    pub fn rows(&self) -> &[Vec<Cell>] {
        &self.rows
    }

    /// Consume the checked model without copying rows or schema.
    pub fn into_parts(self) -> (Vec<Column>, Vec<Vec<Cell>>) {
        (self.schema, self.rows)
    }

    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    pub fn cell(&self, row: usize, column: &str) -> Result<&Cell, String> {
        let row_index = self.row_index(row)?;
        let column_index = self.column_index(column)?;
        Ok(&self.rows[row_index][column_index])
    }

    /// Appends a complete row. Validation finishes before the table changes.
    pub fn add_row(&mut self, values: Vec<Cell>, budget: TableBudget) -> Result<(), String> {
        self.add_rows_with_work(vec![values], budget, &mut 0)
    }

    /// Appends a batch atomically, charging validation against the caller's
    /// cumulative work counter.
    pub fn add_rows_with_work(
        &mut self,
        rows: Vec<Vec<Cell>>,
        budget: TableBudget,
        work: &mut usize,
    ) -> Result<(), String> {
        let current_size = self.retained_size(budget, work)?;
        let new_row_count = self
            .rows
            .len()
            .checked_add(rows.len())
            .ok_or_else(|| "table row count overflow".to_string())?;
        if new_row_count > budget.max_rows {
            return Err(format!(
                "table row count {new_row_count} exceeds limit {}",
                budget.max_rows
            ));
        }

        let mut added_bytes = 0usize;
        let mut widest_cell = self.widest_cell;
        for row in &rows {
            spend_table_work(work, budget.max_work, 1)?;
            if row.len() != self.schema.len() {
                return Err(format!(
                    "row has {} cells, expected {}",
                    row.len(),
                    self.schema.len()
                ));
            }
            for (value, column) in row.iter().zip(&self.schema) {
                spend_table_work(work, budget.max_work, value.byte_size().max(1))?;
                validate_cell_for_column(value, column, budget)?;
                widest_cell = widest_cell.max(value.byte_size());
                added_bytes = added_bytes
                    .checked_add(value.byte_size())
                    .ok_or_else(|| "table byte size overflow".to_string())?;
            }
        }
        let new_size = current_size
            .checked_add(added_bytes)
            .ok_or_else(|| "table byte size overflow".to_string())?;
        check_byte_limit(new_size, budget)?;
        self.rows
            .try_reserve(rows.len())
            .map_err(|_| "not enough memory to add table rows".to_string())?;
        self.rows.extend(rows);
        self.byte_size = new_size;
        self.widest_cell = widest_cell;
        Ok(())
    }

    pub fn validate_for_budget(&self, budget: TableBudget, work: &mut usize) -> Result<(), String> {
        self.validate_budget(budget, work).map(|_| ())
    }

    /// Replaces one cell. A failed update leaves both the cell and budget unchanged.
    pub fn update_cell(
        &mut self,
        row: usize,
        column: &str,
        value: Cell,
        budget: TableBudget,
    ) -> Result<(), String> {
        let mut work = 0;
        let current_size = self.retained_size(budget, &mut work)?;
        spend_table_work(&mut work, budget.max_work, value.byte_size().max(1))?;
        let row_index = self.row_index(row)?;
        let column_index = self.column_index(column)?;
        let column_spec = &self.schema[column_index];
        validate_cell_for_column(&value, column_spec, budget)?;

        let previous_size = self.rows[row_index][column_index].byte_size();
        let new_size = current_size
            .checked_sub(previous_size)
            .and_then(|size| size.checked_add(value.byte_size()))
            .ok_or_else(|| "table byte size overflow".to_string())?;
        check_byte_limit(new_size, budget)?;

        self.widest_cell = self.widest_cell.max(value.byte_size());
        self.rows[row_index][column_index] = value;
        self.byte_size = new_size;
        Ok(())
    }

    /// Removes and returns a row by its one-based position.
    pub fn delete_row(&mut self, row: usize) -> Result<Vec<Cell>, String> {
        let row_index = self.row_index(row)?;
        let removed = self.rows.remove(row_index);
        let removed_size = removed.iter().map(Cell::byte_size).sum::<usize>();
        self.byte_size -= removed_size;
        Ok(removed)
    }

    fn row_index(&self, row: usize) -> Result<usize, String> {
        if row == 0 || row > self.rows.len() {
            return Err(format!(
                "row {row} is outside the table; valid rows are 1 through {}",
                self.rows.len()
            ));
        }
        Ok(row - 1)
    }

    fn column_index(&self, name: &str) -> Result<usize, String> {
        self.schema
            .iter()
            .position(|column| column.name == name)
            .ok_or_else(|| format!("unknown column {name:?}"))
    }

    /// The size of the retained rows, without reading them when that is already known.
    ///
    /// Without the candidate feature this is always the full scan. With it: every write goes through this type and is checked against its column, so kinds and
    /// number spelling cannot have changed. Only the limits can differ between calls. When
    /// the totals show that everything kept still fits them, there is nothing to look for.
    /// Otherwise the full scan runs, and reports exactly what it always did.
    fn retained_size(&self, budget: TableBudget, work: &mut usize) -> Result<usize, String> {
        if TRUST_CHECKED_ROWS
            && self.schema.len() <= budget.max_columns
            && self.rows.len() <= budget.max_rows
            && self.widest_cell <= budget.max_cell_bytes
            && self.byte_size <= budget.max_bytes
        {
            return Ok(self.byte_size);
        }
        self.validate_budget(budget, work)
    }

    fn validate_budget(&self, budget: TableBudget, work: &mut usize) -> Result<usize, String> {
        if self.schema.len() > budget.max_columns {
            return Err(format!(
                "table column count {} exceeds limit {}",
                self.schema.len(),
                budget.max_columns
            ));
        }
        if self.rows.len() > budget.max_rows {
            return Err(format!(
                "table row count {} exceeds limit {}",
                self.rows.len(),
                budget.max_rows
            ));
        }
        let mut size = self.schema.iter().try_fold(0usize, |total, column| {
            total
                .checked_add(column.name.len())
                .ok_or_else(|| "table byte size overflow".to_string())
        })?;
        for row in &self.rows {
            spend_table_work(work, budget.max_work, 1)?;
            for (cell, column) in row.iter().zip(&self.schema) {
                spend_table_work(work, budget.max_work, cell.byte_size().max(1))?;
                validate_cell_for_column(cell, column, budget)?;
                size = size
                    .checked_add(cell.byte_size())
                    .ok_or_else(|| "table byte size overflow".to_string())?;
            }
        }
        check_byte_limit(size, budget)?;
        Ok(size)
    }
}

fn spend_table_work(work: &mut usize, max_work: usize, amount: usize) -> Result<(), String> {
    *work = work
        .checked_add(amount)
        .ok_or_else(|| "table work counter overflow".to_string())?;
    if *work > max_work {
        return Err(format!("table work exceeds limit {max_work}"));
    }
    Ok(())
}

fn validate_schema(schema: &[Column], budget: TableBudget) -> Result<(), String> {
    if schema.is_empty() {
        return Err("table schema must contain at least one column".to_string());
    }
    if schema.len() > budget.max_columns {
        return Err(format!(
            "table column count {} exceeds limit {}",
            schema.len(),
            budget.max_columns
        ));
    }
    for (index, column) in schema.iter().enumerate() {
        if !is_valid_name(&column.name) {
            return Err(format!("invalid column name {:?}", column.name));
        }
        if schema[..index]
            .iter()
            .any(|previous| previous.name == column.name)
        {
            return Err(format!("duplicate column {:?}", column.name));
        }
    }
    Ok(())
}

fn validate_cell_for_column(
    cell: &Cell,
    column: &Column,
    budget: TableBudget,
) -> Result<(), String> {
    if cell.kind() != column.kind {
        return Err(format!(
            "column {:?} expects {}, got {}",
            column.name,
            column.kind.name(),
            cell.kind().name()
        ));
    }
    cell.validate(budget)
}

fn check_byte_limit(size: usize, budget: TableBudget) -> Result<(), String> {
    if size > budget.max_bytes {
        return Err(format!(
            "table size {size} exceeds byte limit {}",
            budget.max_bytes
        ));
    }
    Ok(())
}

fn is_valid_name(name: &str) -> bool {
    let mut chars = name.bytes();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_lowercase() {
        return false;
    }
    let mut previous_underscore = false;
    for byte in chars {
        if byte == b'_' {
            if previous_underscore {
                return false;
            }
            previous_underscore = true;
        } else if byte.is_ascii_lowercase() {
            previous_underscore = false;
        } else {
            return false;
        }
    }
    !previous_underscore
}

fn is_exact_decimal(value: &str) -> bool {
    let unsigned = value.strip_prefix('-').unwrap_or(value);
    if unsigned.is_empty() {
        return false;
    }
    let mut parts = unsigned.split('.');
    let Some(whole) = parts.next() else {
        return false;
    };
    if whole.is_empty() || !whole.bytes().all(|byte| byte.is_ascii_digit()) {
        return false;
    }
    match parts.next() {
        None => true,
        Some(fraction) => {
            !fraction.is_empty()
                && fraction.bytes().all(|byte| byte.is_ascii_digit())
                && parts.next().is_none()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consuming_table_retains_schema_and_rows() {
        let schema = vec![Column {
            name: "item".into(),
            kind: ColumnKind::Text,
        }];
        let mut table = Table::empty(schema.clone(), TableBudget::default()).unwrap();
        table
            .add_row(vec![Cell::Text("tea".into())], TableBudget::default())
            .unwrap();
        let (actual_schema, rows) = table.into_parts();
        assert_eq!(actual_schema, schema);
        assert_eq!(rows, vec![vec![Cell::Text("tea".into())]]);
    }

    fn expense_schema() -> Vec<Column> {
        vec![
            Column {
                name: "item".into(),
                kind: ColumnKind::Text,
            },
            Column {
                name: "amount".into(),
                kind: ColumnKind::Number,
            },
            Column {
                name: "paid".into(),
                kind: ColumnKind::Flag,
            },
        ]
    }

    fn expense_table() -> Table {
        let mut table = Table::empty(expense_schema(), TableBudget::default()).unwrap();
        table
            .add_row(
                vec![
                    Cell::Text("Coffee".into()),
                    Cell::Number("250".into()),
                    Cell::Flag(true),
                ],
                TableBudget::default(),
            )
            .unwrap();
        table
            .add_row(
                vec![
                    Cell::Text("Lunch".into()),
                    Cell::Number("12.50".into()),
                    Cell::Flag(false),
                ],
                TableBudget::default(),
            )
            .unwrap();
        table
    }

    #[test]
    fn expense_ledger_reads_updates_and_deletes_ordered_rows() {
        let mut expenses = expense_table();
        assert_eq!(expenses.row_count(), 2);
        assert_eq!(
            expenses.cell(1, "item").unwrap(),
            &Cell::Text("Coffee".into())
        );
        assert_eq!(
            expenses.cell(2, "amount").unwrap(),
            &Cell::Number("12.50".into())
        );

        expenses
            .update_cell(2, "paid", Cell::Flag(true), TableBudget::default())
            .unwrap();
        assert_eq!(expenses.cell(2, "paid").unwrap(), &Cell::Flag(true));

        let removed = expenses.delete_row(1).unwrap();
        assert_eq!(removed[0], Cell::Text("Coffee".into()));
        assert_eq!(expenses.row_count(), 1);
        assert_eq!(
            expenses.cell(1, "item").unwrap(),
            &Cell::Text("Lunch".into())
        );
    }

    #[test]
    fn rejects_empty_and_duplicate_schemas_and_invalid_names() {
        assert!(
            Table::empty(Vec::new(), TableBudget::default())
                .unwrap_err()
                .contains("at least one column")
        );
        let duplicate = vec![
            Column {
                name: "item".into(),
                kind: ColumnKind::Text,
            },
            Column {
                name: "item".into(),
                kind: ColumnKind::Number,
            },
        ];
        assert!(
            Table::empty(duplicate, TableBudget::default())
                .unwrap_err()
                .contains("duplicate column")
        );

        let invalid = vec![Column {
            name: "Item".into(),
            kind: ColumnKind::Text,
        }];
        assert!(
            Table::empty(invalid, TableBudget::default())
                .unwrap_err()
                .contains("invalid column name")
        );
    }

    #[test]
    fn wrong_row_width_type_missing_column_and_indexes_are_errors() {
        let mut table = Table::empty(expense_schema(), TableBudget::default()).unwrap();
        assert!(
            table
                .add_row(vec![Cell::Text("Coffee".into())], TableBudget::default())
                .unwrap_err()
                .contains("expected 3")
        );
        assert!(
            table
                .add_row(
                    vec![
                        Cell::Text("Coffee".into()),
                        Cell::Text("250".into()),
                        Cell::Flag(true),
                    ],
                    TableBudget::default(),
                )
                .unwrap_err()
                .contains("expects number")
        );
        table
            .add_row(
                vec![
                    Cell::Text("Coffee".into()),
                    Cell::Number("250".into()),
                    Cell::Flag(true),
                ],
                TableBudget::default(),
            )
            .unwrap();
        assert!(
            table
                .cell(1, "missing")
                .unwrap_err()
                .contains("unknown column")
        );
        assert!(table.cell(0, "item").is_err());
        assert!(table.cell(2, "item").is_err());
        assert!(table.delete_row(2).is_err());
    }

    #[test]
    fn failed_insert_and_update_are_atomic_and_obey_host_budgets() {
        let mut table = Table::empty(expense_schema(), TableBudget::default()).unwrap();
        let row = vec![
            Cell::Text("Coffee".into()),
            Cell::Number("250".into()),
            Cell::Flag(true),
        ];
        let tight = TableBudget {
            max_rows: 1,
            max_columns: 3,
            max_bytes: 20,
            max_cell_bytes: 8,
            max_work: MAX_TABLE_WORK,
        };
        assert!(table.add_row(row.clone(), tight).is_err());
        assert_eq!(table.row_count(), 0);

        table.add_row(row, TableBudget::default()).unwrap();
        let before = table.clone();
        assert!(
            table
                .update_cell(
                    1,
                    "item",
                    Cell::Text("A much longer item name".into()),
                    tight,
                )
                .is_err()
        );
        assert_eq!(table, before);
        assert!(
            table
                .add_row(
                    vec![
                        Cell::Text("Tea".into()),
                        Cell::Number("1e3".into()),
                        Cell::Flag(true),
                    ],
                    TableBudget::default(),
                )
                .is_err()
        );
        assert_eq!(table.row_count(), 1);
    }

    #[test]
    fn empty_data_table_has_schema_and_can_add_first_row() {
        let mut table = Table::empty(expense_schema(), TableBudget::default()).unwrap();
        assert_eq!(table.schema().len(), 3);
        assert_eq!(table.rows().len(), 0);
        table
            .add_row(
                vec![
                    Cell::Text(String::new()),
                    Cell::Number("0".into()),
                    Cell::Flag(false),
                ],
                TableBudget::default(),
            )
            .unwrap();
        assert_eq!(table.row_count(), 1);
    }

    #[test]
    fn validating_a_table_spends_caller_selected_work() {
        let mut table = Table::empty(expense_schema(), TableBudget::default()).unwrap();
        table
            .add_row(
                vec![
                    Cell::Text("Coffee".into()),
                    Cell::Number("250".into()),
                    Cell::Flag(true),
                ],
                TableBudget::default(),
            )
            .unwrap();
        let mut work = 0;
        table
            .validate_for_budget(TableBudget::default(), &mut work)
            .unwrap();
        assert!(work > 0);

        let mut exhausted_work = 0;
        assert!(
            table
                .validate_for_budget(
                    TableBudget {
                        max_work: 1,
                        ..TableBudget::default()
                    },
                    &mut exhausted_work,
                )
                .unwrap_err()
                .contains("table work exceeds limit 1")
        );
    }

    #[test]
    fn row_column_and_cell_limits_are_checked_independently() {
        let row_limit = TableBudget {
            max_rows: 0,
            ..TableBudget::default()
        };
        let mut no_rows = Table::empty(expense_schema(), row_limit).unwrap();
        assert!(
            no_rows
                .add_row(
                    vec![
                        Cell::Text("Tea".into()),
                        Cell::Number("1".into()),
                        Cell::Flag(false),
                    ],
                    row_limit,
                )
                .unwrap_err()
                .contains("row count 1 exceeds limit 0")
        );
        assert_eq!(no_rows.row_count(), 0);

        let column_limit = TableBudget {
            max_columns: 2,
            ..TableBudget::default()
        };
        assert!(
            Table::empty(expense_schema(), column_limit)
                .unwrap_err()
                .contains("column count 3 exceeds limit 2")
        );

        let cell_limit = TableBudget {
            max_cell_bytes: 3,
            ..TableBudget::default()
        };
        let mut short_cells = Table::empty(expense_schema(), cell_limit).unwrap();
        assert!(
            short_cells
                .add_row(
                    vec![
                        Cell::Text("Coffee".into()),
                        Cell::Number("1".into()),
                        Cell::Flag(false),
                    ],
                    cell_limit,
                )
                .unwrap_err()
                .contains("cell size 6 exceeds limit 3")
        );
        assert_eq!(short_cells.row_count(), 0);
    }

    #[test]
    fn cloned_tables_do_not_share_mutable_rows() {
        let original = expense_table();
        let mut copy = original.clone();
        copy.update_cell(
            1,
            "item",
            Cell::Text("Changed".into()),
            TableBudget::default(),
        )
        .unwrap();
        copy.delete_row(2).unwrap();

        assert_eq!(
            original.cell(1, "item").unwrap(),
            &Cell::Text("Coffee".into())
        );
        assert_eq!(original.row_count(), 2);
        assert_eq!(copy.cell(1, "item").unwrap(), &Cell::Text("Changed".into()));
        assert_eq!(copy.row_count(), 1);
    }

    fn text_table(cells: &[&str]) -> Table {
        let schema = vec![Column {
            name: "item".into(),
            kind: ColumnKind::Text,
        }];
        let mut table = Table::empty(schema, TableBudget::default()).unwrap();
        for cell in cells {
            table
                .add_row(vec![Cell::Text((*cell).into())], TableBudget::default())
                .unwrap();
        }
        table
    }

    #[test]
    fn a_tighter_budget_still_checks_every_retained_cell() {
        let tight = TableBudget {
            max_cell_bytes: 4,
            ..Default::default()
        };
        let mut table = text_table(&["tea", "coffee"]);
        let before = table.clone();
        let error = table.add_row(vec![Cell::Text("bun".into())], tight);
        assert_eq!(error.unwrap_err(), "cell size 6 exceeds limit 4");
        let error = table.update_cell(1, "item", Cell::Text("bun".into()), tight);
        assert_eq!(error.unwrap_err(), "cell size 6 exceeds limit 4");
        assert_eq!(table, before);

        // The wide cell is gone. Its size is still remembered, so the scan runs, and passes.
        table.delete_row(2).unwrap();
        table
            .add_row(vec![Cell::Text("bun".into())], tight)
            .unwrap();
        assert_eq!(table, text_table(&["tea", "bun"]));

        let small = TableBudget {
            max_bytes: 9,
            ..Default::default()
        };
        let error = table.update_cell(1, "item", Cell::Text("t".into()), small);
        assert_eq!(error.unwrap_err(), "table size 10 exceeds byte limit 9");
    }

    #[test]
    fn a_cell_widened_by_an_update_is_remembered_too() {
        let tight = TableBudget {
            max_cell_bytes: 4,
            ..Default::default()
        };
        let mut table = text_table(&["tea"]);
        table
            .update_cell(
                1,
                "item",
                Cell::Text("coffee".into()),
                TableBudget::default(),
            )
            .unwrap();
        let error = table.add_row(vec![Cell::Text("bun".into())], tight);
        assert_eq!(error.unwrap_err(), "cell size 6 exceeds limit 4");
        assert_eq!(table.row_count(), 1);
    }

    #[test]
    fn tighter_limits_after_any_changes_agree_with_a_full_scan() {
        let mut state = 7u32;
        let mut random = |below: usize| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as usize % below
        };
        let (mut skipped, mut refused) = (0, 0);
        for _ in 0..200 {
            let mut table = text_table(&["tea"]);
            for _ in 0..30 {
                let cell = Cell::Text("x".repeat(random(12)));
                let row = random(table.row_count().max(1)) + 1;
                match random(5) {
                    0 | 1 => table.add_row(vec![cell], TableBudget::default()).unwrap(),
                    2 | 3 if table.row_count() > 0 => table
                        .update_cell(row, "item", cell, TableBudget::default())
                        .unwrap(),
                    _ if table.row_count() > 0 => drop(table.delete_row(row).unwrap()),
                    _ => {}
                }
                let budget = TableBudget {
                    max_rows: random(16),
                    max_cell_bytes: random(14),
                    max_bytes: random(120),
                    ..Default::default()
                };
                let (mut quick, mut full) = (0, 0);
                let answer = table.retained_size(budget, &mut quick);
                assert_eq!(answer, table.validate_budget(budget, &mut full));
                skipped += usize::from(quick < full);
                refused += usize::from(answer.is_err());
            }
        }
        assert!(refused > 100);
        assert_eq!(skipped > 100, TRUST_CHECKED_ROWS); // the default always scans
    }

    #[cfg(feature = "candidate-table-costs")]
    #[test]
    fn work_is_spent_on_new_rows_and_not_on_checked_ones() {
        let mut table = text_table(&["coffee"; 100]);
        let mut work = 0;
        table
            .add_rows_with_work(
                vec![vec![Cell::Text("tea".into())]],
                TableBudget::default(),
                &mut work,
            )
            .unwrap();
        assert_eq!(work, 4); // one row and three bytes
    }
}
