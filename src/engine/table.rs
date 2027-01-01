//! Source adapter for Lillhoss134's bounded typed table model (#236).
//! Keep the model and its CSV consumers intact; charge its validation work
//! before calls and retain per-row/schema resource reservations.
use super::*;
use crate::list::StorageClaim;
use crate::table_prototype as model;

#[derive(Debug)]
pub(super) struct Table {
    model: model::Table,
    _schema_claim: StorageClaim,
    rows: Vec<(StorageClaim, usize)>,
    bytes: usize,
    /// Rows the row lists can hold before they move, on a machine that doubles them.
    room: usize,
    limits: model::TableBudget,
}

pub(super) fn lookup<'v>(values: &'v Values<'_>, name: &str) -> Result<&'v RefCell<Table>, Fault> {
    match values.get(name) {
        Some(Value::Table(table)) => Ok(table),
        _ => Err("Expected a typed table.".into()),
    }
}

fn column_kind(kind: Kind) -> Result<model::ColumnKind, Fault> {
    match kind {
        Kind::Text => Ok(model::ColumnKind::Text),
        Kind::Number => Ok(model::ColumnKind::Number),
        Kind::Boolean => Ok(model::ColumnKind::Flag),
        _ => Err("A table column holds one scalar kind.".into()),
    }
}

pub(super) fn wrong_cell_kind(column: &str, expected: Kind, actual: Kind) -> String {
    format!(
        "Column '{}' expects {}, got {}.",
        parser::table_diagnostic_name(column),
        parser::kind_name_with_article(expected),
        parser::kind_name_with_article(actual)
    )
}

fn cell_bytes(cell: &model::Cell) -> usize {
    match cell {
        model::Cell::Text(text) | model::Cell::Number(text) => text.len(),
        model::Cell::Flag(_) => 1,
    }
}
fn scalar_bytes(value: &Value) -> Result<usize, Fault> {
    match value {
        Value::Text(text) => Ok(text.len()),
        Value::Number(number) => Ok(number.to_string().len()),
        Value::Boolean(_) => Ok(1),
        _ => Err("A table cell holds one scalar value.".into()),
    }
}

fn own_text(text: &str) -> Result<String, Fault> {
    let mut owned = String::new();
    owned
        .try_reserve_exact(text.len())
        .map_err(|_| Fault::from("Could not reserve table text."))?;
    owned.push_str(text);
    Ok(owned)
}
fn cell(value: Value) -> Result<model::Cell, Fault> {
    match value {
        Value::Text(text) => Ok(model::Cell::Text(own_text(&text)?)),
        Value::Number(number) => Ok(model::Cell::Number(number.to_string())),
        Value::Boolean(value) => Ok(model::Cell::Flag(value)),
        _ => Err("A table holds only scalar values.".into()),
    }
}

fn charge(budget: &RunBudget, steps: usize) -> Result<(), Fault> {
    budget.charge_steps(steps).map_err(|e| e.to_string().into())
}

impl Table {
    pub fn new(columns: &[(&str, Kind)], budget: &RunBudget) -> Result<Self, Fault> {
        Self::with_limits(columns, budget, model::TableBudget::default())
    }

    fn with_limits(
        columns: &[(&str, Kind)],
        budget: &RunBudget,
        limits: model::TableBudget,
    ) -> Result<Self, Fault> {
        if columns.is_empty() || columns.len() > limits.max_columns {
            return Err("The table needs at least one column within its column limit.".into());
        }
        let bytes = columns
            .iter()
            .try_fold(0usize, |sum, (name, _)| sum.checked_add(name.len()))
            .filter(|&n| n <= limits.max_bytes)
            .ok_or_else(|| Fault::from("The table reached its schema byte limit."))?;
        charge(
            budget,
            bytes
                .saturating_add(columns.len())
                .saturating_mul(columns.len()),
        )?;
        let schema_claim = budget
            .claim_storage(columns.len(), bytes)
            .map_err(|e| e.to_string())?;
        let mut schema = Vec::new();
        schema
            .try_reserve_exact(columns.len())
            .map_err(|_| Fault::from("Could not reserve the table schema."))?;
        for (name, kind) in columns {
            schema.push(model::Column {
                name: own_text(name)?,
                kind: column_kind(*kind)?,
            });
        }
        let model = model::Table::empty(schema, limits)
            .map_err(|_| Fault::from("The table schema is invalid or exceeds its limit."))?;
        Ok(Self {
            model,
            _schema_claim: schema_claim,
            rows: Vec::new(),
            bytes,
            room: 0,
            limits,
        })
    }

    /// Borrow the contributor model without exposing it as a language alias.
    pub(super) fn csv_model(&self) -> &model::Table {
        &self.model
    }

    /// Consume a temporary parsed model, normalize all numeric cells to the
    /// language Number, claim retained storage before constructing the result,
    /// and leave all reservations untouched on failure.
    pub(super) fn from_csv_model(
        parsed: model::Table,
        budget: &RunBudget,
        work: &mut usize,
        work_limit: usize,
    ) -> Result<Self, Fault> {
        let (schema, mut data) = parsed.into_parts();
        let limits = model::TableBudget {
            max_work: work_limit,
            ..Default::default()
        };
        let schema_bytes = schema
            .iter()
            .try_fold(0usize, |sum, column| sum.checked_add(column.name.len()))
            .filter(|&n| n <= limits.max_bytes)
            .ok_or_else(|| Fault::from("CSV table schema exceeds its byte limit."))?;
        let spend = |work: &mut usize, units| {
            crate::csv_prototype::spend_work(work, work_limit, units).map_err(Fault::from)
        };
        spend(
            work,
            schema_bytes
                .saturating_add(schema.len())
                .saturating_mul(schema.len()),
        )?;
        let schema_claim = budget
            .claim_storage(schema.len(), schema_bytes)
            .map_err(|e| e.to_string())?;
        let mut bytes = schema_bytes;
        let mut rows = Vec::new();
        rows.try_reserve_exact(data.len())
            .map_err(|_| Fault::from("Could not reserve imported table rows."))?;
        for row in &mut data {
            let mut row_bytes = 0usize;
            for cell in row.iter_mut() {
                spend(work, cell_bytes(cell).max(1))?;
                if let model::Cell::Text(raw) = cell
                    && raw
                        .chars()
                        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
                {
                    return Err(Fault::skippable(
                        "CSV text contains an unsupported control character.",
                    ));
                }
                if let model::Cell::Number(raw) = cell {
                    let value = Decimal::parse(raw).map_err(|_| {
                        Fault::skippable(
                            "A CSV number is outside the ordinary Number range or precision.",
                        )
                    })?;
                    *raw = value.to_string();
                    spend(work, raw.len().max(1))?;
                }
                row_bytes = row_bytes
                    .checked_add(cell_bytes(cell))
                    .ok_or_else(|| Fault::from("CSV row exceeds its byte limit."))?;
            }
            bytes = bytes
                .checked_add(row_bytes)
                .filter(|&n| n <= limits.max_bytes)
                .ok_or_else(|| Fault::from("CSV table exceeds its byte limit."))?;
            let claim = budget
                .claim_storage(row.len().saturating_add(1), row_bytes)
                .map_err(|e| e.to_string())?;
            rows.push((claim, row_bytes));
        }
        let mut model = model::Table::empty(schema, limits)
            .map_err(|_| Fault::from("CSV table schema exceeds its storage limit."))?;
        model
            .add_rows_with_work(data, limits, work)
            .map_err(Fault::from)?;
        // Later source operations use normal per-table bounds and the shared
        // run ledger, not the temporary import's remaining work ceiling.
        Ok(Self {
            model,
            _schema_claim: schema_claim,
            // Imported lists are exactly full, so the next row moves them.
            room: rows.len(),
            rows,
            bytes,
            limits: model::TableBudget::default(),
        })
    }

    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    fn row(&self, row: Decimal) -> Result<usize, Fault> {
        row.to_i64()
            .and_then(|n| usize::try_from(n).ok())
            .filter(|&n| n > 0 && n <= self.rows.len())
            .ok_or_else(|| {
                let msg = if self.rows.is_empty() {
                    format!("row {row} is outside the table; this table has no rows yet.")
                } else {
                    format!(
                        "row {row} is outside the table; valid rows are 1 through {}.",
                        self.rows.len()
                    )
                };
                Fault::skippable(format!("{msg} Use a positive whole-number row position."))
            })
    }

    fn column(&self, name: &str) -> Result<usize, Fault> {
        self.model
            .schema()
            .iter()
            .position(|c| c.name == name)
            .ok_or_else(|| {
                Fault::from(format!(
                    "Unknown table column '{}'.",
                    parser::table_diagnostic_name(name)
                ))
            })
    }

    fn validate_cell(&self, value: &Value, index: usize) -> Result<usize, Fault> {
        let column = &self.model.schema()[index];
        let expected = match column.kind {
            model::ColumnKind::Text => Kind::Text,
            model::ColumnKind::Number => Kind::Number,
            model::ColumnKind::Flag => Kind::Boolean,
        };
        if value.kind() != expected {
            return Err(wrong_cell_kind(&column.name, expected, value.kind()).into());
        }
        let bytes = scalar_bytes(value)?;
        if bytes > self.limits.max_cell_bytes {
            return Err("The table reached its cell byte limit.".into());
        }
        Ok(bytes)
    }

    // The shared model also validates retained rows on each mutation. Charge a
    // conservative upper bound before entering it, so repeated validation cannot
    // bypass run work accounting. No user-selected host limits.
    fn scan_work(&self) -> usize {
        self.bytes.saturating_add(
            self.model
                .schema()
                .len()
                .saturating_mul(self.rows.len().saturating_add(1)),
        )
    }

    fn add_work(&self, bytes: usize) -> usize {
        let new = bytes.saturating_add(self.model.schema().len());
        if model::TRUST_CHECKED_ROWS {
            self.growth_work().saturating_add(new).saturating_add(1)
        } else {
            self.scan_work().saturating_add(new)
        }
    }

    fn update_work(&self, column: &str, old: usize, bytes: usize) -> usize {
        let new = bytes.saturating_add(column.len());
        if model::TRUST_CHECKED_ROWS {
            // Finding the column reads the schema's names. The old text is measured and
            // dropped, the new text is checked and copied.
            self.schema_claim_bytes()
                .saturating_add(self.model.schema().len())
                .saturating_add(old)
                .saturating_add(new)
                .saturating_add(1)
        } else {
            self.scan_work().saturating_add(new)
        }
    }

    // Adding a row checks and copies only that row. When the two row lists are full, they
    // also move to an allocation twice as large. The real moment depends on the platform,
    // so `room` models it: the charge is the same on every machine, and covers every move
    // of lists that at least double. Removing a row keeps the room, as the lists do.
    fn growth_work(&self) -> usize {
        if self.rows.len() < self.room {
            0
        } else {
            self.rows.len().saturating_mul(2)
        }
    }

    pub fn add(&mut self, values: Vec<Value>, budget: &RunBudget) -> Result<(), Fault> {
        if self.rows.len() >= self.limits.max_rows {
            return Err("The table reached its row limit.".into());
        }
        if values.len() != self.model.schema().len() {
            return Err("Supply one value for each table column.".into());
        }
        let mut bytes = 0usize;
        for (i, value) in values.iter().enumerate() {
            bytes = bytes
                .checked_add(self.validate_cell(value, i)?)
                .ok_or_else(|| Fault::from("Table row is too large."))?;
        }
        let next = self
            .bytes
            .checked_add(bytes)
            .filter(|&n| n <= self.limits.max_bytes)
            .ok_or_else(|| Fault::from("The table reached its stored byte limit."))?;
        charge(budget, self.add_work(bytes))?;
        let claim = budget
            .claim_storage(values.len().saturating_add(1), bytes)
            .map_err(|e| e.to_string())?;
        let mut cells = Vec::new();
        cells
            .try_reserve_exact(values.len())
            .map_err(|_| Fault::from("Could not reserve table cells."))?;
        for value in values {
            cells.push(cell(value)?);
        }
        self.rows
            .try_reserve(1)
            .map_err(|_| Fault::from("Could not reserve table rows."))?;
        self.model
            .add_row(cells, self.limits)
            .map_err(|_| Fault::from("The checked table row could not be stored."))?;
        if self.rows.len() >= self.room {
            self.room = self.room.saturating_mul(2).max(4);
        }
        self.rows.push((claim, bytes));
        self.bytes = next;
        Ok(())
    }

    pub fn get(&self, row: Decimal, column: &str, budget: &RunBudget) -> Result<Value, Fault> {
        let row = self.row(row)?;
        charge(
            budget,
            self.schema_claim_bytes()
                .saturating_add(column.len())
                .saturating_add(1),
        )?;
        let value = self.model.cell(row, column).map_err(|_| {
            Fault::from(format!(
                "The checked table cell could not be read for column '{}'.",
                parser::table_diagnostic_name(column)
            ))
        })?;
        charge(budget, cell_bytes(value).saturating_add(1))?;
        match value {
            model::Cell::Text(text) => Ok(Value::Text(Rc::from(text.as_str()))),
            model::Cell::Number(text) => Decimal::parse(text)
                .map(Value::Number)
                .map_err(|_| Fault::from("The table contains an invalid Number.")),
            model::Cell::Flag(value) => Ok(Value::Boolean(*value)),
        }
    }

    fn schema_claim_bytes(&self) -> usize {
        self.model
            .schema()
            .iter()
            .map(|column| column.name.len())
            .sum()
    }

    pub fn update(
        &mut self,
        row: Decimal,
        column: &str,
        value: Value,
        budget: &RunBudget,
    ) -> Result<(), Fault> {
        let row = self.row(row)?;
        let index = self.column(column)?;
        let bytes = self.validate_cell(&value, index)?;
        let old = cell_bytes(
            self.model
                .cell(row, column)
                .map_err(|_| Fault::from("Expected a checked table cell."))?,
        );
        let previous = self.rows[row - 1].1;
        let new_row = previous
            .checked_sub(old)
            .and_then(|n| n.checked_add(bytes))
            .ok_or_else(|| Fault::from("Table row is too large."))?;
        let next = self
            .bytes
            .checked_sub(old)
            .and_then(|n| n.checked_add(bytes))
            .filter(|&n| n <= self.limits.max_bytes)
            .ok_or_else(|| Fault::from("The table reached its stored byte limit."))?;
        charge(budget, self.update_work(column, old, bytes))?;
        let value = cell(value)?;
        self.rows[row - 1]
            .0
            .replace_text_bytes(new_row)
            .map_err(|e| e.to_string())?;
        if self
            .model
            .update_cell(row, column, value, self.limits)
            .is_err()
        {
            // Model validates before changing; restoring the earlier reservation
            // cannot exceed the unchanged run allowance.
            self.rows[row - 1]
                .0
                .replace_text_bytes(previous)
                .map_err(|e| e.to_string())?;
            return Err("The checked table cell could not be updated.".into());
        }
        self.rows[row - 1].1 = new_row;
        self.bytes = next;
        Ok(())
    }

    pub fn remove(&mut self, row: Decimal, budget: &RunBudget) -> Result<(), Fault> {
        let row = self.row(row)?;
        charge(
            budget,
            self.rows
                .len()
                .saturating_sub(row)
                .saturating_add(self.model.schema().len()),
        )?;
        self.model
            .delete_row(row)
            .map_err(|_| Fault::from("Could not remove the checked table row."))?;
        let (reservation, bytes) = self.rows.remove(row - 1);
        self.bytes -= bytes;
        drop(reservation);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::list::RunLimits;
    fn text(t: &str) -> Value {
        Value::Text(Rc::from(t))
    }
    fn number(n: i64) -> Decimal {
        Decimal::from(n)
    }
    #[test]
    fn shared_claims_bounds_and_atomic_update() {
        let budget = RunBudget::with_limits(RunLimits {
            max_live_elements: 5,
            max_live_text_bytes: 8,
            max_iterations: 100,
        });
        let mut table = Table::new(&[("name", Kind::Text)], &budget).unwrap();
        table.add(vec![text("xy")], &budget).unwrap();
        assert_eq!((budget.live_elements(), budget.live_text_bytes()), (3, 6));
        assert!(
            table
                .update(number(1), "name", text("longer"), &budget)
                .is_err()
        );
        assert_eq!(table.get(number(1), "name", &budget).unwrap(), text("xy"));
        table.update(number(1), "name", text("x"), &budget).unwrap();
        table.add(vec![text("y")], &budget).unwrap();
        assert!(table.add(vec![text("")], &budget).is_err());
        table.remove(number(1), &budget).unwrap();
        assert_eq!(table.get(number(1), "name", &budget).unwrap(), text("y"));
        assert_eq!((budget.live_elements(), budget.live_text_bytes()), (3, 5));
        drop(table);
        assert_eq!((budget.live_elements(), budget.live_text_bytes()), (0, 0));
    }

    #[test]
    fn aggregate_bytes_and_work_are_preflighted() {
        let budget = RunBudget::new();
        let limits = model::TableBudget {
            max_rows: 3,
            max_columns: 1,
            max_cell_bytes: 3,
            max_bytes: 4,
            ..Default::default()
        };
        let mut table = Table::with_limits(&[("x", Kind::Text)], &budget, limits).unwrap();
        table.add(vec![text("abc")], &budget).unwrap();
        assert!(table.add(vec![text("z")], &budget).is_err());
        assert_eq!(table.row_count(), 1);
        assert_eq!((budget.live_elements(), budget.live_text_bytes()), (3, 4));
        let budget = RunBudget::with_limits(RunLimits {
            max_live_elements: 10,
            max_live_text_bytes: 10,
            max_iterations: 14,
        });
        let mut table = Table::new(&[("x", Kind::Text)], &budget).unwrap();
        table.add(vec![text("xy")], &budget).unwrap();
        assert!(
            !table
                .update(number(1), "x", text("abc"), &budget)
                .unwrap_err()
                .skippable
        );
        assert_eq!(table.get(number(1), "x", &budget).unwrap(), text("xy"));
        assert_eq!((budget.live_elements(), budget.live_text_bytes()), (3, 3));
    }

    #[cfg(feature = "candidate-table-costs")]
    #[test]
    fn filling_a_table_costs_the_same_per_row_plus_list_growth() {
        // Schema 2. Each row: one cell, one byte, one row. Growth: twice 4 + 8 + ... + 256.
        let exact = 2 + 512 * 3 + 2 * 508;
        for (max_iterations, fits) in [(exact, true), (exact - 1, false)] {
            let budget = RunBudget::with_limits(RunLimits {
                max_iterations,
                ..Default::default()
            });
            let mut table = Table::new(&[("x", Kind::Text)], &budget).unwrap();
            for _ in 0..511 {
                table.add(vec![text("y")], &budget).unwrap();
            }
            assert_eq!(table.add(vec![text("y")], &budget).is_ok(), fits);
            assert_eq!(table.row_count(), if fits { 512 } else { 511 });
        }
    }

    #[cfg(feature = "candidate-table-costs")]
    #[test]
    fn update_cost_does_not_depend_on_the_number_of_rows() {
        // Names 1, columns 1, name asked for 1, old text 1, new text 3, one cell.
        for rows in [1, 300] {
            let filled = 2 + rows * 3 + if rows == 300 { 2 * 508 } else { 0 };
            for (extra, fits) in [(8, true), (7, false)] {
                let budget = RunBudget::with_limits(RunLimits {
                    max_iterations: filled + extra,
                    ..Default::default()
                });
                let mut table = Table::new(&[("x", Kind::Text)], &budget).unwrap();
                for _ in 0..rows {
                    table.add(vec![text("y")], &budget).unwrap();
                }
                let done = table.update(number(1), "x", text("abc"), &budget);
                assert_eq!(done.is_ok(), fits);
            }
        }
    }

    #[cfg(feature = "candidate-table-costs")]
    #[test]
    fn removing_and_adding_at_a_growth_point_charges_the_move_once() {
        let budget = RunBudget::new();
        let mut table = Table::new(&[("x", Kind::Text)], &budget).unwrap();
        for _ in 0..8 {
            table.add(vec![text("y")], &budget).unwrap();
        }
        let steps = |table: &mut Table| {
            let before = budget.steps();
            table.add(vec![text("y")], &budget).unwrap();
            budget.steps() - before
        };
        assert_eq!(steps(&mut table), 3 + 2 * 8); // full at eight rows, so the lists move
        for _ in 0..5 {
            table.remove(number(9), &budget).unwrap();
            assert_eq!(steps(&mut table), 3); // they kept their room
        }
    }

    #[cfg(feature = "candidate-table-costs")]
    #[test]
    fn the_first_row_after_an_import_pays_for_the_move() {
        let budget = RunBudget::new();
        let schema = vec![model::Column {
            name: "x".into(),
            kind: model::ColumnKind::Text,
        }];
        let mut parsed = model::Table::empty(schema, Default::default()).unwrap();
        for _ in 0..5 {
            parsed
                .add_row(vec![model::Cell::Text("y".into())], Default::default())
                .unwrap();
        }
        let mut table = Table::from_csv_model(parsed, &budget, &mut 0, 1_000).unwrap();
        for expected in [3 + 2 * 5, 3, 3, 3, 3, 3 + 2 * 10] {
            let before = budget.steps();
            table.add(vec![text("y")], &budget).unwrap();
            assert_eq!(budget.steps() - before, expected);
        }
    }

    /// A small fixed generator, so every platform runs the same sequence.
    fn next_random(state: &mut u32) -> usize {
        *state ^= *state << 13;
        *state ^= *state >> 17;
        *state ^= *state << 5;
        *state as usize
    }

    #[cfg(not(feature = "candidate-table-costs"))]
    #[test]
    fn the_default_build_charges_for_checking_every_retained_row() {
        let budget = RunBudget::new();
        let mut table = Table::new(&[("x", Kind::Text)], &budget).unwrap();
        for expected in [4, 6, 8, 10, 12, 14] {
            let before = budget.steps();
            table.add(vec![text("y")], &budget).unwrap();
            assert_eq!(budget.steps() - before, expected);
        }
        let before = budget.steps();
        table.update(number(1), "x", text("abc"), &budget).unwrap();
        assert_eq!(budget.steps() - before, 7 + 7 + 3 + 1); // bytes, rows, new text, name
    }

    #[test]
    fn random_changes_keep_steps_and_storage_in_agreement_with_the_rows() {
        for seed in 1..=40u32 {
            let mut state = seed;
            // Odd seeds run out of storage or steps, so refusals are covered too.
            let budget = RunBudget::with_limits(if seed % 2 == 1 {
                RunLimits {
                    max_live_elements: 60,
                    max_live_text_bytes: 90,
                    max_iterations: 6_000,
                }
            } else {
                RunLimits::default()
            });
            let mut table = Table::new(&[("a", Kind::Text), ("bc", Kind::Text)], &budget).unwrap();
            let mut rows: Vec<[String; 2]> = Vec::new();
            let mut moved = 0;
            let mut growth = 0;
            for _ in 0..600 {
                let before = budget.steps();
                let word = "é".repeat(next_random(&mut state) % 9);
                let choice = next_random(&mut state) % 8;
                let place = next_random(&mut state) % rows.len().max(1);
                let capacity = table.rows.capacity();
                let full = rows.len() == table.room;
                let scan = table.bytes + 2 * (rows.len() + 1);
                let (done, cost) = if choice < 3 || rows.is_empty() {
                    let move_cost = if full { 2 * rows.len() } else { 0 };
                    let done = table.add(vec![text(&word), text("z")], &budget).is_ok();
                    if done {
                        if table.rows.capacity() != capacity {
                            moved += 2 * rows.len();
                        }
                        growth += move_cost;
                        rows.push([word.clone(), "z".into()]);
                    }
                    let new = word.len() + 1 + 2;
                    if model::TRUST_CHECKED_ROWS {
                        (done, move_cost + new + 1)
                    } else {
                        (done, scan + new)
                    }
                } else if choice < 6 {
                    let old = rows[place][1].len();
                    let at = number(place as i64 + 1);
                    let done = table.update(at, "bc", text(&word), &budget).is_ok();
                    if done {
                        rows[place][1].clone_from(&word);
                    }
                    let new = word.len() + 2;
                    if model::TRUST_CHECKED_ROWS {
                        (done, 3 + 2 + old + new + 1)
                    } else {
                        (done, scan + new)
                    }
                } else {
                    let done = table.remove(number(place as i64 + 1), &budget).is_ok();
                    let cost = rows.len() - place - 1 + 2;
                    if done {
                        rows.remove(place);
                    }
                    (done, cost)
                };
                let spent = budget.steps() - before;
                // A refused change costs nothing, or its work when storage refused it.
                assert!(spent == cost || (!done && spent == 0), "seed {seed}");
                let bytes: usize = rows.iter().flatten().map(String::len).sum();
                assert_eq!(budget.live_elements(), 2 + 3 * rows.len(), "seed {seed}");
                assert_eq!(budget.live_text_bytes(), 3 + bytes, "seed {seed}");
                assert_eq!(table.row_count(), rows.len(), "seed {seed}");
                assert_eq!(table.bytes, 3 + bytes, "seed {seed}");
                assert!(growth >= moved, "seed {seed}");
            }
            for (i, row) in rows.iter().enumerate() {
                let cells = table.model.rows()[i].iter();
                assert!(
                    cells
                        .zip(row)
                        .all(|(cell, word)| *cell == model::Cell::Text(word.clone()))
                );
            }
            drop(table);
            assert_eq!((budget.live_elements(), budget.live_text_bytes()), (0, 0));
        }
    }

    #[test]
    fn independent_table_limits_and_work() {
        let budget = RunBudget::new();
        let limits = model::TableBudget {
            max_rows: 1,
            max_columns: 1,
            max_cell_bytes: 2,
            max_bytes: 3,
            ..Default::default()
        };
        assert!(
            Table::with_limits(&[("x", Kind::Text), ("y", Kind::Text)], &budget, limits).is_err()
        );
        let mut table = Table::with_limits(&[("x", Kind::Text)], &budget, limits).unwrap();
        assert!(table.add(vec![text("xxx")], &budget).is_err());
        table.add(vec![text("xy")], &budget).unwrap();
        assert!(table.add(vec![text("")], &budget).is_err());
        assert!(
            table
                .update(number(2), "x", text("z"), &budget)
                .unwrap_err()
                .skippable
        );
        table.update(number(1), "x", text("z"), &budget).unwrap();
        assert_eq!(table.get(number(1), "x", &budget).unwrap(), text("z"));
    }
}

#[cfg(test)]
mod diagnostic_tests {
    use super::*;

    #[test]
    fn unknown_column_diagnostic_names_the_column() {
        let budget = RunBudget::default();
        let table = Table::new(&[("item", Kind::Text), ("price", Kind::Number)], &budget).unwrap();
        let err = table.column("prcie").unwrap_err();
        assert!(format!("{err:?}").contains("prcie"), "got: {err:?}");
    }

    #[test]
    fn invalid_row_index_reports_valid_bounds() {
        let budget = RunBudget::default();
        let table = Table::new(&[("item", Kind::Text)], &budget).unwrap();
        let empty_err = table.row(Decimal::from(1)).unwrap_err();
        assert!(
            format!("{empty_err:?}").contains("no rows"),
            "got: {empty_err:?}"
        );
        let zero_err = table.row(Decimal::from(0)).unwrap_err();
        assert!(
            format!("{zero_err:?}").contains("outside the table"),
            "got: {zero_err:?}"
        );
    }

    #[test]
    fn adapter_cell_kind_and_lookup_errors_are_specific_nonrecoverable_and_atomic() {
        let budget = RunBudget::default();
        let mut table =
            Table::new(&[("item", Kind::Text), ("amount", Kind::Number)], &budget).unwrap();
        table
            .add(
                vec![
                    Value::Text(Rc::from("Tea")),
                    Value::Number(Decimal::from(12)),
                ],
                &budget,
            )
            .unwrap();
        let claims = (budget.live_elements(), budget.live_text_bytes());

        let add_error = table
            .add(
                vec![Value::Text(Rc::from("Coffee")), Value::Text(Rc::from("30"))],
                &budget,
            )
            .unwrap_err();
        assert!(!add_error.skippable);
        assert_eq!(add_error.why, "Column 'amount' expects a number, got text.");
        let update_error = table
            .update(Decimal::from(1), "amount", Value::Boolean(false), &budget)
            .unwrap_err();
        assert!(!update_error.skippable);
        assert_eq!(
            update_error.why,
            "Column 'amount' expects a number, got a yes/no value."
        );

        let unknown_read = table.get(Decimal::from(1), "amuont", &budget).unwrap_err();
        assert!(!unknown_read.skippable);
        assert!(unknown_read.why.contains("amuont"));
        let unknown_update = table
            .update(
                Decimal::from(1),
                "amuont",
                Value::Number(Decimal::from(9)),
                &budget,
            )
            .unwrap_err();
        assert!(!unknown_update.skippable);
        assert!(unknown_update.why.contains("amuont"));

        let row_error = table
            .update(Decimal::from(0), "amuont", Value::Boolean(false), &budget)
            .unwrap_err();
        assert!(row_error.skippable);
        assert!(row_error.why.contains("row 0 is outside the table"));
        assert_eq!(table.row_count(), 1);
        assert_eq!(
            table.get(Decimal::from(1), "amount", &budget).unwrap(),
            Value::Number(Decimal::from(12))
        );
        assert_eq!((budget.live_elements(), budget.live_text_bytes()), claims);
    }

    #[test]
    fn mixed_kind_row_is_rejected_with_expected_and_actual_kind() {
        let schema = vec![
            model::Column {
                name: "item".into(),
                kind: model::ColumnKind::Text,
            },
            model::Column {
                name: "amount".into(),
                kind: model::ColumnKind::Number,
            },
        ];
        let mut table = model::Table::empty(schema, model::TableBudget::default()).unwrap();
        let err = table
            .add_row(
                vec![
                    model::Cell::Text("Tea".into()),
                    model::Cell::Text("5".into()),
                ],
                model::TableBudget::default(),
            )
            .unwrap_err();
        assert!(err.contains("expects number, got text"), "got: {err}");
    }
}
