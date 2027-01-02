#![forbid(unsafe_code)]

#[path = "../src/schema_migration_prototype.rs"]
mod schema_migration_prototype;

use schema_migration_prototype::{
    FieldDef, MigrationError, MigrationLimits, MigrationPlan, MigrationStep, Record, RenameMapping,
    ScalarKind, Schema, Value, apply_migration, plan_migration,
};

fn field(name: &str, kind: ScalarKind, optional: bool) -> FieldDef {
    FieldDef {
        name: name.to_string(),
        kind,
        optional,
    }
}

fn rename(from: &str, to: &str) -> RenameMapping {
    RenameMapping {
        from: from.to_string(),
        to: to.to_string(),
    }
}

#[test]
fn plans_added_removed_renamed_and_unchanged_in_stable_order() {
    let source = Schema {
        fields: vec![
            field("id", ScalarKind::Int, false),
            field("old_name", ScalarKind::Text, false),
            field("legacy", ScalarKind::Bool, false),
        ],
    };
    let target = Schema {
        fields: vec![
            field("id", ScalarKind::Int, false),
            field("name", ScalarKind::Text, false),
            field("note", ScalarKind::Text, true),
        ],
    };

    let plan = plan_migration(
        &source,
        &target,
        &[rename("old_name", "name")],
        &MigrationLimits::default(),
    )
    .unwrap();

    assert!(!plan.has_incompatible);
    assert_eq!(
        plan.steps,
        vec![
            MigrationStep::Added {
                field: "note".to_string(),
                kind: ScalarKind::Text,
                optional: true,
            },
            MigrationStep::Removed {
                field: "legacy".to_string(),
                kind: ScalarKind::Bool,
            },
            MigrationStep::Renamed {
                from: "old_name".to_string(),
                to: "name".to_string(),
                kind: ScalarKind::Text,
            },
            MigrationStep::Unchanged {
                field: "id".to_string(),
                kind: ScalarKind::Int,
            },
        ]
    );

    // Pure lossless record transformation with explicit allow_drop=true.
    let mut rec = Record::new();
    rec.insert("id".to_string(), Value::Int(42));
    rec.insert("old_name".to_string(), Value::Text("alice".to_string()));
    rec.insert("legacy".to_string(), Value::Bool(true));

    let migrated = apply_migration(&plan, &target, &rec, &Record::new(), true).unwrap();
    assert_eq!(migrated.get("id"), Some(&Value::Int(42)));
    assert_eq!(
        migrated.get("name"),
        Some(&Value::Text("alice".to_string()))
    );
    assert_eq!(migrated.get("note"), Some(&Value::Null));
    assert!(!migrated.contains_key("legacy"));

    // Refuses dropping fields when allow_drop=false.
    assert_eq!(
        apply_migration(&plan, &target, &rec, &Record::new(), false),
        Err(MigrationError::LossyMigrationRefused(
            "dropping fields is disallowed"
        ))
    );
}

#[test]
fn rejects_incompatible_scalar_kinds_and_refuses_lossy_apply() {
    let source = Schema {
        fields: vec![field("age", ScalarKind::Int, false)],
    };
    let target = Schema {
        fields: vec![field("age", ScalarKind::Text, false)],
    };
    let plan = plan_migration(&source, &target, &[], &MigrationLimits::default()).unwrap();
    assert!(plan.has_incompatible);
    assert_eq!(
        plan.steps,
        vec![MigrationStep::Incompatible {
            from: "age".to_string(),
            to: "age".to_string(),
            from_kind: ScalarKind::Int,
            to_kind: ScalarKind::Text,
            reason: "scalar kind mismatch",
        }]
    );

    let mut rec = Record::new();
    rec.insert("age".to_string(), Value::Int(21));
    assert_eq!(
        apply_migration(&plan, &target, &rec, &Record::new(), true),
        Err(MigrationError::LossyMigrationRefused(
            "plan contains incompatible field changes"
        ))
    );
}

#[test]
fn rejects_duplicate_fields_and_conflicting_rename_mappings() {
    let dup_src = Schema {
        fields: vec![
            field("a", ScalarKind::Int, false),
            field("a", ScalarKind::Int, false),
        ],
    };
    let clean = Schema {
        fields: vec![field("b", ScalarKind::Int, false)],
    };
    assert_eq!(
        plan_migration(&dup_src, &clean, &[], &MigrationLimits::default()),
        Err(MigrationError::DuplicateField {
            schema: "source",
            field: "a".to_string(),
        })
    );

    let src = Schema {
        fields: vec![
            field("a", ScalarKind::Int, false),
            field("b", ScalarKind::Int, false),
        ],
    };
    let dst = Schema {
        fields: vec![
            field("b", ScalarKind::Int, false),
            field("c", ScalarKind::Int, false),
        ],
    };

    assert_eq!(
        plan_migration(
            &src,
            &dst,
            &[rename("missing", "c")],
            &MigrationLimits::default()
        ),
        Err(MigrationError::UnknownRenameSource("missing".to_string()))
    );
    assert_eq!(
        plan_migration(
            &src,
            &dst,
            &[rename("a", "missing")],
            &MigrationLimits::default()
        ),
        Err(MigrationError::UnknownRenameTarget("missing".to_string()))
    );
    assert_eq!(
        plan_migration(
            &src,
            &dst,
            &[rename("a", "c"), rename("a", "b")],
            &MigrationLimits::default()
        ),
        Err(MigrationError::DuplicateRenameSource("a".to_string()))
    );
    assert_eq!(
        plan_migration(
            &src,
            &dst,
            &[rename("a", "c"), rename("b", "c")],
            &MigrationLimits::default()
        ),
        Err(MigrationError::DuplicateRenameTarget("c".to_string()))
    );
    assert_eq!(
        plan_migration(&src, &dst, &[rename("a", "b")], &MigrationLimits::default()),
        Err(MigrationError::ConflictingRenameTarget("b".to_string()))
    );
}

#[test]
fn enforces_field_mapping_and_plan_size_limits() {
    let src = Schema {
        fields: vec![
            field("a", ScalarKind::Int, false),
            field("b", ScalarKind::Int, false),
        ],
    };
    let dst = Schema {
        fields: vec![
            field("x", ScalarKind::Int, false),
            field("y", ScalarKind::Int, false),
        ],
    };

    assert_eq!(
        plan_migration(
            &src,
            &dst,
            &[],
            &MigrationLimits {
                max_fields: 1,
                ..MigrationLimits::default()
            }
        ),
        Err(MigrationError::FieldLimitExceeded {
            schema: "source",
            max_fields: 1,
        })
    );
    assert_eq!(
        plan_migration(
            &src,
            &dst,
            &[rename("a", "x")],
            &MigrationLimits {
                max_mappings: 0,
                ..MigrationLimits::default()
            }
        ),
        Err(MigrationError::MappingLimitExceeded { max_mappings: 0 })
    );
    assert_eq!(
        plan_migration(
            &src,
            &dst,
            &[],
            &MigrationLimits {
                max_plan_steps: 2,
                ..MigrationLimits::default()
            }
        ),
        Err(MigrationError::PlanLimitExceeded { max_plan_steps: 2 })
    );
}

#[test]
fn apply_rejects_mismatched_plan_and_target_schema() {
    let mut rec = Record::new();
    rec.insert("id".to_string(), Value::Int(1));

    // Duplicate target field in schema
    let dup_target = Schema {
        fields: vec![
            field("id", ScalarKind::Int, false),
            field("id", ScalarKind::Int, false),
        ],
    };
    let ok_plan = MigrationPlan {
        steps: vec![MigrationStep::Unchanged {
            field: "id".to_string(),
            kind: ScalarKind::Int,
        }],
        has_incompatible: false,
    };
    assert_eq!(
        apply_migration(&ok_plan, &dup_target, &rec, &Record::new(), true),
        Err(MigrationError::DuplicateField {
            schema: "target",
            field: "id".to_string(),
        })
    );

    // Plan references field missing from target schema (no panic)
    let empty_target = Schema { fields: vec![] };
    assert_eq!(
        apply_migration(&ok_plan, &empty_target, &rec, &Record::new(), true),
        Err(MigrationError::PlanSchemaMismatch {
            field: "id".to_string(),
            reason: "plan references field missing from target schema",
        })
    );

    // Plan step kind disagrees with target schema
    let wrong_kind_target = Schema {
        fields: vec![field("id", ScalarKind::Text, false)],
    };
    assert_eq!(
        apply_migration(&ok_plan, &wrong_kind_target, &rec, &Record::new(), true),
        Err(MigrationError::PlanSchemaMismatch {
            field: "id".to_string(),
            reason: "plan step scalar kind disagrees with target schema",
        })
    );

    // Plan produces duplicate target field
    let target = Schema {
        fields: vec![field("id", ScalarKind::Int, false)],
    };
    let dup_plan = MigrationPlan {
        steps: vec![
            MigrationStep::Unchanged {
                field: "id".to_string(),
                kind: ScalarKind::Int,
            },
            MigrationStep::Added {
                field: "id".to_string(),
                kind: ScalarKind::Int,
                optional: false,
            },
        ],
        has_incompatible: false,
    };
    assert_eq!(
        apply_migration(&dup_plan, &target, &rec, &Record::new(), true),
        Err(MigrationError::PlanSchemaMismatch {
            field: "id".to_string(),
            reason: "plan produces duplicate target field",
        })
    );

    // Target schema field omitted from plan
    let omitted_target = Schema {
        fields: vec![
            field("id", ScalarKind::Int, false),
            field("extra", ScalarKind::Text, true),
        ],
    };
    assert_eq!(
        apply_migration(&ok_plan, &omitted_target, &rec, &Record::new(), true),
        Err(MigrationError::PlanSchemaMismatch {
            field: "extra".to_string(),
            reason: "target schema field omitted from plan",
        })
    );
}
