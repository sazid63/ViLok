//! Proposal-only schema-aware JSON conversion for fixed `Record` values.
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use vilok::{
    decimal::Decimal,
    json_prototype::{
        JsonError, JsonVal, MAX_JSON_BYTES, format_json_with_work, parse_json_with_work,
    },
    record::{
        FieldKind, Record, RecordError, RecordLimits, RecordRunBudget, RecordSchema, RecordValue,
    },
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordJsonError {
    Json(JsonError),
    Record(RecordError),
    ExpectedObject,
    RequiresFixedSchema,
    UnknownField(String),
    MissingField(String),
    WrongKind { field: String, expected: FieldKind },
    InvalidNumber(String),
}

impl From<JsonError> for RecordJsonError {
    fn from(err: JsonError) -> Self {
        Self::Json(err)
    }
}

impl From<RecordError> for RecordJsonError {
    fn from(err: RecordError) -> Self {
        Self::Record(err)
    }
}

fn work_budget(limit: usize) -> impl FnMut(usize) -> Result<(), JsonError> {
    let mut remaining = limit;
    move |cost| {
        remaining = remaining
            .checked_sub(cost)
            .ok_or_else(|| JsonError::limit("JSON work limit exceeded."))?;
        Ok(())
    }
}

fn decode_value(
    name: &str,
    kind: FieldKind,
    val: &JsonVal,
) -> Result<RecordValue, RecordJsonError> {
    match (kind, val) {
        (FieldKind::Text, JsonVal::Text(s)) => Ok(RecordValue::text(s)?),
        (FieldKind::Decimal, JsonVal::Decimal(s)) => {
            let d = Decimal::parse(s).map_err(|e| RecordJsonError::InvalidNumber(e.to_string()))?;
            Ok(RecordValue::decimal(d))
        }
        (FieldKind::Number, JsonVal::Decimal(s)) => {
            let n = s
                .parse::<i64>()
                .map_err(|_| RecordJsonError::InvalidNumber(format!("invalid number {s:?}")))?;
            Ok(RecordValue::number(n))
        }
        (FieldKind::Boolean, JsonVal::Flag(b)) => Ok(RecordValue::boolean(*b)),
        _ => Err(RecordJsonError::WrongKind {
            field: name.to_string(),
            expected: kind,
        }),
    }
}

/// Parses a JSON object into a complete fixed-schema `Record`.
pub fn record_from_json(
    input: &str,
    schema: &RecordSchema,
    limits: RecordLimits,
    budget: &RecordRunBudget,
    max_json_bytes: usize,
) -> Result<Record, RecordJsonError> {
    if input.len() > max_json_bytes.min(MAX_JSON_BYTES) {
        return Err(JsonError::limit("JSON input byte limit exceeded.").into());
    }
    let mut charge = work_budget(1_000_000);
    let JsonVal::Record(map) = parse_json_with_work(input, &mut charge)? else {
        return Err(RecordJsonError::ExpectedObject);
    };
    for key in map.keys() {
        if schema.find(key).is_none() {
            return Err(RecordJsonError::UnknownField(key.clone()));
        }
    }
    let mut fields = Vec::with_capacity(schema.len());
    for spec in schema.iter() {
        let raw = map
            .get(spec.name.as_ref())
            .ok_or_else(|| RecordJsonError::MissingField(spec.name.to_string()))?;
        let value = decode_value(&spec.name, spec.kind, raw)?;
        fields.push(Record::field(&spec.name, value)?);
    }
    Ok(Record::build_fixed(
        schema.clone(),
        &fields,
        limits,
        budget,
    )?)
}

/// Serializes a complete fixed-schema `Record` to deterministic JSON.
pub fn record_to_json(record: &Record, max_bytes: usize) -> Result<String, RecordJsonError> {
    if record.schema().is_none() {
        return Err(RecordJsonError::RequiresFixedSchema);
    }
    record.require_complete()?;
    let mut map = BTreeMap::new();
    for field in record.iter() {
        let val = match field.value() {
            RecordValue::Text(s) => JsonVal::Text(s.to_string()),
            RecordValue::Decimal(d) => JsonVal::Decimal(d.to_string()),
            RecordValue::Number(n) => JsonVal::Decimal(n.to_string()),
            RecordValue::Boolean(b) => JsonVal::Flag(*b),
        };
        map.insert(field.name().to_string(), val);
    }
    let mut charge = work_budget(1_000_000);
    let out = format_json_with_work(&JsonVal::Record(map), max_bytes, &mut charge)?;
    Ok(out)
}
