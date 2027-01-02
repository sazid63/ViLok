#![forbid(unsafe_code)]

#[path = "../src/diagnostic_cache_prototype.rs"]
mod diagnostic_cache_prototype;

use diagnostic_cache_prototype::{
    ArgKind, Call, DiagnosticCache, Error, INVALID_MARKER, MAX_RETAINED_SNAPSHOTS, MAX_UNITS,
    Settings, Snapshot, SourceSpan, Unit, full_check, real_check,
};
use vilok::checker::DiagnosticCode;

fn unit(name: &str, span_start: usize, body: &str, calls: Vec<Call>) -> Unit {
    Unit {
        name: name.to_string(),
        params: vec![ArgKind::Number],
        body: body.to_string(),
        calls,
        // #274 SourceSpan: half-open UTF-8 byte range of the whole unit.
        span: SourceSpan {
            start: span_start,
            end: span_start + 20,
        },
    }
}

fn call(target: &str, kinds: Vec<ArgKind>) -> Call {
    Call {
        target: target.to_string(),
        arg_kinds: kinds,
    }
}

fn base(revision: u64) -> Snapshot {
    let mut other = unit("other", 80, "idle", vec![]);
    other.params = vec![ArgKind::Flag];
    Snapshot {
        revision,
        units: vec![
            unit("main", 0, "run", vec![call("greet", vec![ArgKind::Number])]),
            unit("greet", 40, "show", vec![]),
            other,
        ],
    }
}

fn assert_equivalent(cache: &mut DiagnosticCache, snapshot: &Snapshot) {
    let settings = Settings::default();
    let incremental = cache.check(snapshot).unwrap();
    let full = full_check(snapshot, settings).unwrap();
    assert_eq!(incremental, full, "revision {}", snapshot.revision);
}

#[test]
fn insertion_and_deletion_reuse_unaffected_units() {
    let mut cache = DiagnosticCache::new(Settings::default());
    assert_equivalent(&mut cache, &base(1));

    // Insert a new unit above the others: spans shift, content does not.
    let mut inserted = base(2);
    inserted.units.insert(0, unit("header", 0, "note", vec![]));
    for unit in inserted.units.iter_mut().skip(1) {
        unit.span.start += 30;
        unit.span.end += 30;
    }
    assert_equivalent(&mut cache, &inserted);
    assert_eq!(cache.stats().reused_units, 3);
    assert_eq!(cache.stats().recomputed_units, 1);

    // Delete it again; the rest still reuse.
    assert_equivalent(&mut cache, &base(3));
    assert_eq!(cache.stats().reused_units, 3);
}

#[test]
fn renamed_task_invalidates_dependents() {
    let mut cache = DiagnosticCache::new(Settings::default());
    assert_equivalent(&mut cache, &base(1));
    let mut renamed = base(2);
    renamed.units[1].name = "welcome".to_string();
    assert_equivalent(&mut cache, &renamed);
    // main now calls an unknown task, so it must have recomputed.
    assert!(cache.stats().recomputed_units >= 2);
    let diagnostics = full_check(&renamed, Settings::default()).unwrap();
    assert!(diagnostics.iter().any(|d| d.code == "unknown-task"));
}

#[test]
fn changed_argument_kind_invalidates_callers() {
    let mut cache = DiagnosticCache::new(Settings::default());
    assert_equivalent(&mut cache, &base(1));
    let mut changed = base(2);
    changed.units[1].params = vec![ArgKind::Text];
    assert_equivalent(&mut cache, &changed);
    let diagnostics = full_check(&changed, Settings::default()).unwrap();
    assert!(diagnostics.iter().any(|d| d.code == "arg-kind-mismatch"));
    assert!(cache.stats().reused_units < 3);
}

#[test]
fn changed_dependency_is_rechecked() {
    let mut cache = DiagnosticCache::new(Settings::default());
    assert_equivalent(&mut cache, &base(1));
    let mut changed = base(2);
    changed.units[0].calls = vec![call("other", vec![ArgKind::Text])];
    assert_equivalent(&mut cache, &changed);
    assert_eq!(cache.stats().recomputed_units, 1);
}

#[test]
fn invalid_intermediate_edit_then_fix() {
    let mut cache = DiagnosticCache::new(Settings::default());
    assert_equivalent(&mut cache, &base(1));
    let mut invalid = base(2);
    invalid.units[1].body = format!("show {INVALID_MARKER}");
    assert_equivalent(&mut cache, &invalid);
    let diagnostics = full_check(&invalid, Settings::default()).unwrap();
    assert!(diagnostics.iter().any(|d| d.code == "invalid-edit"));
    assert!(diagnostics.iter().any(|d| d.code == "dependency-invalid"));
    // Fixing the edit must not serve the poisoned cached diagnostics.
    assert_equivalent(&mut cache, &base(3));
    assert!(
        full_check(&base(3), Settings::default())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn stale_revisions_are_rejected() {
    let mut cache = DiagnosticCache::new(Settings::default());
    assert_equivalent(&mut cache, &base(5));
    assert_eq!(
        cache.check(&base(5)),
        Err(Error::StaleRevision {
            offered: 5,
            current: 5
        })
    );
    assert!(matches!(
        cache.check(&base(4)),
        Err(Error::StaleRevision { .. })
    ));
}

#[test]
fn bounds_and_retention_are_enforced() {
    let mut cache = DiagnosticCache::new(Settings::default());
    for revision in 1..=10 {
        assert_equivalent(&mut cache, &base(revision));
    }
    assert_eq!(cache.stats().retained_snapshots, MAX_RETAINED_SNAPSHOTS);
    assert!(cache.stats().cache_entries <= 3);

    let too_many = Snapshot {
        revision: 11,
        units: (0..=MAX_UNITS)
            .map(|i| unit(&format!("u{i}"), i * 10, "x", vec![]))
            .collect(),
    };
    assert_eq!(cache.check(&too_many), Err(Error::TooManyUnits));
}

#[test]
fn settings_change_clears_cache() {
    let mut cache = DiagnosticCache::new(Settings::default());
    assert_equivalent(&mut cache, &base(1));
    cache.set_settings(Settings {
        strict_arg_kinds: false,
        warn_unused: true,
    });
    let snapshot = base(2);
    let incremental = cache.check(&snapshot).unwrap();
    assert_eq!(cache.stats().reused_units, 0);
    assert_eq!(
        incremental,
        full_check(
            &snapshot,
            Settings {
                strict_arg_kinds: false,
                warn_unused: true,
            },
        )
        .unwrap()
    );
    assert!(incremental.iter().any(|d| d.code == "unused-task"));
}

/// Toy codes that have a real-checker equivalent, mapped to the real code.
/// `invalid-edit`, `dependency-invalid`, and `unused-task` are toy-only
/// and deliberately absent; see the module docs in the prototype.
fn real_code(toy_code: &str) -> Option<DiagnosticCode> {
    match toy_code {
        "unknown-task" => Some(DiagnosticCode::UndefinedTask),
        "arg-kind-mismatch" => Some(DiagnosticCode::ArgumentKind),
        "duplicate-task" => Some(DiagnosticCode::DuplicateTask),
        _ => None,
    }
}

/// The toy full check and the real `vilok::checker::check` must agree on
/// the diagnostics they share for the same snapshot. Only valid for
/// snapshots without `INVALID_MARKER` and with default settings, because
/// the real checker has no invalid-unit input and no unused-task warning.
fn assert_matches_real_checker(snapshot: &Snapshot) {
    let toy: Vec<DiagnosticCode> = full_check(snapshot, Settings::default())
        .unwrap()
        .iter()
        .filter_map(|diag| real_code(diag.code))
        .collect();
    let real: Vec<DiagnosticCode> = real_check(snapshot)
        .diagnostics
        .iter()
        .map(|diag| diag.code)
        .collect();
    assert_eq!(toy, real, "revision {}", snapshot.revision);
}

#[test]
fn toy_diagnostics_match_real_checker() {
    // Clean snapshot: both checkers report nothing.
    assert_matches_real_checker(&base(1));
    assert!(real_check(&base(1)).is_valid());

    // Renamed task: caller now names a task that does not exist.
    let mut renamed = base(2);
    renamed.units[1].name = "welcome".to_string();
    assert_matches_real_checker(&renamed);

    // Changed argument kind: caller passes the wrong kind.
    let mut changed = base(3);
    changed.units[1].params = vec![ArgKind::Text];
    assert_matches_real_checker(&changed);

    // Duplicate task definition.
    let mut duplicated = base(4);
    duplicated
        .units
        .push(unit("greet", 120, "show again", vec![]));
    assert_matches_real_checker(&duplicated);

    // Insertion above every unit shifts spans but changes no diagnostics
    // in either checker.
    let mut inserted = base(5);
    for unit in inserted.units.iter_mut() {
        unit.span.start += 30;
        unit.span.end += 30;
    }
    assert_matches_real_checker(&inserted);
}

#[test]
fn reversed_span_is_rejected() {
    let mut cache = DiagnosticCache::new(Settings::default());
    let mut snapshot = base(1);
    snapshot.units[0].span = SourceSpan { start: 10, end: 5 };
    assert_eq!(cache.check(&snapshot), Err(Error::InvalidSpan));
    assert_eq!(
        full_check(&snapshot, Settings::default()),
        Err(Error::InvalidSpan)
    );
}

#[test]
fn rebased_diagnostics_carry_shifted_source_span() {
    let mut cache = DiagnosticCache::new(Settings::default());
    let mut broken = base(1);
    broken.units[1].name = "welcome".to_string();
    let before = cache.check(&broken).unwrap();
    assert_eq!(before.len(), 1);
    assert_eq!(before[0].span, SourceSpan { start: 0, end: 20 });

    // Insert text above main without changing any unit content: the
    // cached diagnostic is reused with its span rebased by the shift.
    let mut shifted = broken.clone();
    shifted.revision = 2;
    for unit in shifted.units.iter_mut() {
        unit.span.start += 30;
        unit.span.end += 30;
    }
    let after = cache.check(&shifted).unwrap();
    assert_eq!(cache.stats().reused_units, 3);
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].span, SourceSpan { start: 30, end: 50 });
}
