#![forbid(unsafe_code)]

#[path = "../src/record_json_prototype.rs"]
mod record_json_prototype;

use record_json_prototype::{RecordJsonError, record_from_json, record_to_json};
use vilok::record::{
    FieldKind, FieldSpec, RecordError, RecordLimits, RecordRunBudget, RecordSchema,
};

fn schema() -> RecordSchema {
    RecordSchema::new(&[
        FieldSpec::new("title", FieldKind::Text),
        FieldSpec::new("price", FieldKind::Decimal),
        FieldSpec::new("count", FieldKind::Number),
        FieldSpec::new("active", FieldKind::Boolean),
    ])
    .unwrap()
}

#[test]
fn order_independent_unicode_exact_decimal_and_roundtrip() {
    let s = schema();
    let limits = RecordLimits::default();
    let budget = RecordRunBudget::new();
    let input = r#"{"active":true,"price":12.50,"title":"Café ☕","count":3}"#;

    let rec = record_from_json(input, &s, limits, &budget, 4096).unwrap();
    let out = record_to_json(&rec, 4096).unwrap();
    assert_eq!(
        out,
        r#"{"active":true,"count":3,"price":12.5,"title":"Café ☕"}"#
    );

    let reparsed = record_from_json(&out, &s, limits, &budget, 4096).unwrap();
    assert_eq!(reparsed, rec);
}

#[test]
fn rejects_duplicates_unknown_missing_wrong_kind_and_controls() {
    let s = schema();
    let limits = RecordLimits::default();
    let budget = RecordRunBudget::new();

    // Duplicate key
    let dup = r#"{"title":"a","title":"b","price":1,"count":1,"active":true}"#;
    assert!(matches!(
        record_from_json(dup, &s, limits, &budget, 4096),
        Err(RecordJsonError::Json(_))
    ));

    // Unknown field
    let extra = r#"{"title":"a","price":1,"count":1,"active":true,"extra":1}"#;
    assert_eq!(
        record_from_json(extra, &s, limits, &budget, 4096),
        Err(RecordJsonError::UnknownField("extra".into()))
    );

    // Missing field
    let missing = r#"{"title":"a","price":1,"count":1}"#;
    assert_eq!(
        record_from_json(missing, &s, limits, &budget, 4096),
        Err(RecordJsonError::MissingField("active".into()))
    );

    // Wrong kind
    let wrong_kind = r#"{"title":"a","price":"1.5","count":1,"active":true}"#;
    assert_eq!(
        record_from_json(wrong_kind, &s, limits, &budget, 4096),
        Err(RecordJsonError::WrongKind {
            field: "price".into(),
            expected: FieldKind::Decimal,
        })
    );

    // Control character in text
    let ctrl = r#"{"title":"bad\u0007","price":1,"count":1,"active":true}"#;
    assert_eq!(
        record_from_json(ctrl, &s, limits, &budget, 4096),
        Err(RecordJsonError::Record(RecordError::InvalidText))
    );
}

#[test]
fn rejects_empty_malformed_and_strict_bounds() {
    let s = schema();
    let limits = RecordLimits::default();
    let budget = RecordRunBudget::new();

    for bad in ["", "{bad", "[]", "null", "42"] {
        assert!(record_from_json(bad, &s, limits, &budget, 4096).is_err());
    }

    let valid = r#"{"active":false,"count":1,"price":2.5,"title":"ok"}"#;
    assert!(record_from_json(valid, &s, limits, &budget, 10).is_err());

    let tight_text = RecordLimits {
        max_text_bytes: 20,
        ..limits
    };
    let long_title =
        r#"{"active":false,"count":1,"price":2.5,"title":"abcdefghijklmnopqrstuvwxyz"}"#;
    assert!(record_from_json(long_title, &s, tight_text, &budget, 4096).is_err());

    let rec = record_from_json(valid, &s, limits, &budget, 4096).unwrap();
    assert!(record_to_json(&rec, 10).is_err());
}
