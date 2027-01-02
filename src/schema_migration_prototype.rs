#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};

pub const DEFAULT_MAX_FIELDS: usize = 256;
pub const DEFAULT_MAX_MAPPINGS: usize = 256;
pub const DEFAULT_MAX_PLAN_STEPS: usize = 512;

/// Explicit scalar kinds with no implicit coercions between variants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ScalarKind {
    Int,
    Text,
    Bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldDef {
    pub name: String,
    pub kind: ScalarKind,
    pub optional: bool,
}

/// Fixed record schema consisting of uniquely named fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schema {
    pub fields: Vec<FieldDef>,
}

/// Explicit rename mapping entry from a source field name to a target field name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenameMapping {
    pub from: String,
    pub to: String,
}

/// Hard bounds to keep schema comparison and migration plans strictly bounded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MigrationLimits {
    pub max_fields: usize,
    pub max_mappings: usize,
    pub max_plan_steps: usize,
}

impl Default for MigrationLimits {
    fn default() -> Self {
        Self {
            max_fields: DEFAULT_MAX_FIELDS,
            max_mappings: DEFAULT_MAX_MAPPINGS,
            max_plan_steps: DEFAULT_MAX_PLAN_STEPS,
        }
    }
}

/// Deterministic classification of each field change between source and target schemas.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum MigrationStep {
    Added {
        field: String,
        kind: ScalarKind,
        optional: bool,
    },
    Incompatible {
        from: String,
        to: String,
        from_kind: ScalarKind,
        to_kind: ScalarKind,
        reason: &'static str,
    },
    Removed {
        field: String,
        kind: ScalarKind,
    },
    Renamed {
        from: String,
        to: String,
        kind: ScalarKind,
    },
    Unchanged {
        field: String,
        kind: ScalarKind,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationPlan {
    pub steps: Vec<MigrationStep>,
    pub has_incompatible: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Int(i64),
    Text(String),
    Bool(bool),
    Null,
}

impl Value {
    pub fn matches_field(&self, field: &FieldDef) -> bool {
        match (self, field.kind) {
            (Self::Null, _) => field.optional,
            (Self::Int(_), ScalarKind::Int) => true,
            (Self::Text(_), ScalarKind::Text) => true,
            (Self::Bool(_), ScalarKind::Bool) => true,
            _ => false,
        }
    }
}

pub type Record = BTreeMap<String, Value>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MigrationError {
    DuplicateField {
        schema: &'static str,
        field: String,
    },
    DuplicateRenameSource(String),
    DuplicateRenameTarget(String),
    UnknownRenameSource(String),
    UnknownRenameTarget(String),
    ConflictingRenameTarget(String),
    FieldLimitExceeded {
        schema: &'static str,
        max_fields: usize,
    },
    MappingLimitExceeded {
        max_mappings: usize,
    },
    PlanLimitExceeded {
        max_plan_steps: usize,
    },
    LossyMigrationRefused(&'static str),
    PlanSchemaMismatch {
        field: String,
        reason: &'static str,
    },
    MissingRequiredField(String),
    ValueTypeMismatch {
        field: String,
    },
}

fn index_schema<'a>(
    schema: &'a Schema,
    label: &'static str,
    max_fields: usize,
) -> Result<BTreeMap<&'a str, &'a FieldDef>, MigrationError> {
    if schema.fields.len() > max_fields {
        return Err(MigrationError::FieldLimitExceeded {
            schema: label,
            max_fields,
        });
    }
    let mut map = BTreeMap::new();
    for field in &schema.fields {
        if map.insert(field.name.as_str(), field).is_some() {
            return Err(MigrationError::DuplicateField {
                schema: label,
                field: field.name.clone(),
            });
        }
    }
    Ok(map)
}

/// Compares two fixed record schemas using only explicit rename mappings and produces
/// a canonically sorted, bounded migration plan with no implicit coercions.
pub fn plan_migration(
    source: &Schema,
    target: &Schema,
    renames: &[RenameMapping],
    limits: &MigrationLimits,
) -> Result<MigrationPlan, MigrationError> {
    if renames.len() > limits.max_mappings {
        return Err(MigrationError::MappingLimitExceeded {
            max_mappings: limits.max_mappings,
        });
    }

    let src_map = index_schema(source, "source", limits.max_fields)?;
    let dst_map = index_schema(target, "target", limits.max_fields)?;

    let mut rename_from: BTreeMap<&str, &str> = BTreeMap::new();
    let mut rename_to: BTreeSet<&str> = BTreeSet::new();

    for m in renames {
        if !src_map.contains_key(m.from.as_str()) {
            return Err(MigrationError::UnknownRenameSource(m.from.clone()));
        }
        if !dst_map.contains_key(m.to.as_str()) {
            return Err(MigrationError::UnknownRenameTarget(m.to.clone()));
        }
        if rename_from.insert(m.from.as_str(), m.to.as_str()).is_some() {
            return Err(MigrationError::DuplicateRenameSource(m.from.clone()));
        }
        if !rename_to.insert(m.to.as_str()) {
            return Err(MigrationError::DuplicateRenameTarget(m.to.clone()));
        }
        // Reject renaming onto an existing target field that is also kept unchanged by source.
        if m.from != m.to && src_map.contains_key(m.to.as_str()) {
            return Err(MigrationError::ConflictingRenameTarget(m.to.clone()));
        }
    }

    let mut steps = Vec::new();
    let mut has_incompatible = false;
    let mut matched_targets: BTreeSet<&str> = BTreeSet::new();

    for (&src_name, &src_field) in &src_map {
        if let Some(&dst_name) = rename_from.get(src_name) {
            let dst_field = dst_map[dst_name];
            matched_targets.insert(dst_name);
            if src_field.kind != dst_field.kind {
                has_incompatible = true;
                steps.push(MigrationStep::Incompatible {
                    from: src_name.to_string(),
                    to: dst_name.to_string(),
                    from_kind: src_field.kind,
                    to_kind: dst_field.kind,
                    reason: "scalar kind mismatch on renamed field",
                });
            } else if src_field.optional && !dst_field.optional {
                has_incompatible = true;
                steps.push(MigrationStep::Incompatible {
                    from: src_name.to_string(),
                    to: dst_name.to_string(),
                    from_kind: src_field.kind,
                    to_kind: dst_field.kind,
                    reason: "cannot narrow optional field to required",
                });
            } else {
                steps.push(MigrationStep::Renamed {
                    from: src_name.to_string(),
                    to: dst_name.to_string(),
                    kind: dst_field.kind,
                });
            }
        } else if let Some(&dst_field) = dst_map.get(src_name) {
            matched_targets.insert(src_name);
            if src_field.kind != dst_field.kind {
                has_incompatible = true;
                steps.push(MigrationStep::Incompatible {
                    from: src_name.to_string(),
                    to: src_name.to_string(),
                    from_kind: src_field.kind,
                    to_kind: dst_field.kind,
                    reason: "scalar kind mismatch",
                });
            } else if src_field.optional && !dst_field.optional {
                has_incompatible = true;
                steps.push(MigrationStep::Incompatible {
                    from: src_name.to_string(),
                    to: src_name.to_string(),
                    from_kind: src_field.kind,
                    to_kind: dst_field.kind,
                    reason: "cannot narrow optional field to required",
                });
            } else {
                steps.push(MigrationStep::Unchanged {
                    field: src_name.to_string(),
                    kind: dst_field.kind,
                });
            }
        } else {
            steps.push(MigrationStep::Removed {
                field: src_name.to_string(),
                kind: src_field.kind,
            });
        }
    }

    for (&dst_name, &dst_field) in &dst_map {
        if !matched_targets.contains(dst_name) {
            steps.push(MigrationStep::Added {
                field: dst_name.to_string(),
                kind: dst_field.kind,
                optional: dst_field.optional,
            });
        }
    }

    if steps.len() > limits.max_plan_steps {
        return Err(MigrationError::PlanLimitExceeded {
            max_plan_steps: limits.max_plan_steps,
        });
    }

    steps.sort();
    Ok(MigrationPlan {
        steps,
        has_incompatible,
    })
}

/// Purely transforms a fixed record according to a lossless `MigrationPlan`.
/// Validates that `plan` and `target_schema` agree before applying: rejects duplicate
/// target fields, unknown or omitted target fields, kind/optionality mismatches,
/// incompatible plans, removed fields when `allow_drop` is false, and missing newly
/// added required fields without explicit defaults.
pub fn apply_migration(
    plan: &MigrationPlan,
    target_schema: &Schema,
    record: &Record,
    defaults: &Record,
    allow_drop: bool,
) -> Result<Record, MigrationError> {
    if plan.has_incompatible {
        return Err(MigrationError::LossyMigrationRefused(
            "plan contains incompatible field changes",
        ));
    }

    let target_map = index_schema(target_schema, "target", usize::MAX)?;
    let mut covered_targets: BTreeSet<&str> = BTreeSet::new();
    let mut out = Record::new();

    for step in &plan.steps {
        match step {
            MigrationStep::Incompatible { .. } => {
                return Err(MigrationError::LossyMigrationRefused(
                    "incompatible step present",
                ));
            }
            MigrationStep::Removed { .. } => {
                if !allow_drop {
                    return Err(MigrationError::LossyMigrationRefused(
                        "dropping fields is disallowed",
                    ));
                }
            }
            MigrationStep::Unchanged { field, kind } => {
                let target_field = target_map.get(field.as_str()).copied().ok_or_else(|| {
                    MigrationError::PlanSchemaMismatch {
                        field: field.clone(),
                        reason: "plan references field missing from target schema",
                    }
                })?;
                if target_field.kind != *kind {
                    return Err(MigrationError::PlanSchemaMismatch {
                        field: field.clone(),
                        reason: "plan step scalar kind disagrees with target schema",
                    });
                }
                if !covered_targets.insert(target_field.name.as_str()) {
                    return Err(MigrationError::PlanSchemaMismatch {
                        field: field.clone(),
                        reason: "plan produces duplicate target field",
                    });
                }
                let val = record
                    .get(field)
                    .ok_or_else(|| MigrationError::MissingRequiredField(field.clone()))?;
                if !val.matches_field(target_field) {
                    return Err(MigrationError::ValueTypeMismatch {
                        field: field.clone(),
                    });
                }
                out.insert(field.clone(), val.clone());
            }
            MigrationStep::Renamed { from, to, kind } => {
                let target_field = target_map.get(to.as_str()).copied().ok_or_else(|| {
                    MigrationError::PlanSchemaMismatch {
                        field: to.clone(),
                        reason: "plan references field missing from target schema",
                    }
                })?;
                if target_field.kind != *kind {
                    return Err(MigrationError::PlanSchemaMismatch {
                        field: to.clone(),
                        reason: "plan step scalar kind disagrees with target schema",
                    });
                }
                if !covered_targets.insert(target_field.name.as_str()) {
                    return Err(MigrationError::PlanSchemaMismatch {
                        field: to.clone(),
                        reason: "plan produces duplicate target field",
                    });
                }
                let val = record
                    .get(from)
                    .ok_or_else(|| MigrationError::MissingRequiredField(from.clone()))?;
                if !val.matches_field(target_field) {
                    return Err(MigrationError::ValueTypeMismatch { field: to.clone() });
                }
                out.insert(to.clone(), val.clone());
            }
            MigrationStep::Added {
                field,
                kind,
                optional,
            } => {
                let target_field = target_map.get(field.as_str()).copied().ok_or_else(|| {
                    MigrationError::PlanSchemaMismatch {
                        field: field.clone(),
                        reason: "plan references field missing from target schema",
                    }
                })?;
                if target_field.kind != *kind || target_field.optional != *optional {
                    return Err(MigrationError::PlanSchemaMismatch {
                        field: field.clone(),
                        reason: "plan added field disagrees with target schema",
                    });
                }
                if !covered_targets.insert(target_field.name.as_str()) {
                    return Err(MigrationError::PlanSchemaMismatch {
                        field: field.clone(),
                        reason: "plan produces duplicate target field",
                    });
                }
                if let Some(def_val) = defaults.get(field) {
                    if !def_val.matches_field(target_field) {
                        return Err(MigrationError::ValueTypeMismatch {
                            field: field.clone(),
                        });
                    }
                    out.insert(field.clone(), def_val.clone());
                } else if *optional {
                    out.insert(field.clone(), Value::Null);
                } else {
                    return Err(MigrationError::MissingRequiredField(field.clone()));
                }
            }
        }
    }

    for &target_name in target_map.keys() {
        if !covered_targets.contains(target_name) {
            return Err(MigrationError::PlanSchemaMismatch {
                field: target_name.to_string(),
                reason: "target schema field omitted from plan",
            });
        }
    }

    Ok(out)
}
