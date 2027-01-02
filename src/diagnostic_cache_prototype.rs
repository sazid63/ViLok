//! Isolated prototype for issue #424: incremental in-memory diagnostic
//! invalidation for edited programs.
//!
//! The cache is keyed by source revision and fixed analysis settings. Each
//! function/task unit is fingerprinted from its own content plus the
//! signatures of the units it depends on, so an edit invalidates the edited
//! unit and every transitive dependent, while unaffected units reuse their
//! diagnostics with spans rebased to the new snapshot. Results are required
//! to match a full check of the same snapshot; the integration tests assert
//! that equivalence after insertion, deletion, renames, argument-kind
//! changes, dependency changes, and invalid intermediate edits.
//!
//! Spans reuse [`SourceSpan`] from `src/source_span_prototype.rs` (#274):
//! half-open UTF-8 byte ranges in the original source. A unit carries the
//! span of its whole definition and diagnostics carry that unit span;
//! cached diagnostics store the span relative to the unit start so they can
//! be rebased when text is inserted or deleted above the unit. Spans are
//! excluded from fingerprints for exactly that reason.
//!
//! # Toy model limits, and what real integration still needs
//!
//! This is a cache-invalidation model, not the real diagnostic path:
//!
//! * Units are hand-built [`Unit`] values. Nothing parses ViLok source into
//!   units, and `body` is an opaque string used only for fingerprinting.
//!   Real integration needs a lowering from the parser's checked program
//!   (`vilok::engine::Program`, which is a different type from
//!   `vilok::checker::Program`) into per-task units with statement-level
//!   spans from the #274 source map, plus dependency edges from real call
//!   sites instead of the hand-listed [`Call`]s here.
//! * [`INVALID_MARKER`] fakes a parse failure. The real checker has no
//!   "invalid unit" input: a source that does not parse never reaches it,
//!   so editor integration must decide how to present the parse error for
//!   the broken unit alongside cached diagnostics for the rest.
//! * [`full_check`] is this prototype's own reference implementation, so
//!   incremental-versus-full equivalence only proves the cache is
//!   self-consistent. To anchor it to real checking, [`checker_program`]
//!   lowers a snapshot into `vilok::checker::Program` and [`real_check`]
//!   runs `vilok::checker::check` on it; the tests assert the toy codes
//!   `unknown-task`, `arg-kind-mismatch`, and `duplicate-task` line up
//!   with the real `UndefinedTask`, `ArgumentKind`, and `DuplicateTask`
//!   diagnostics. That lowering is still an adapter over the toy units,
//!   not parsed source.
//! * The real checker's diagnostics carry a code and message but no span,
//!   so span rebasing cannot be validated against it yet. Diagnostics here
//!   point at the whole unit, not the failing statement or call.
//! * `strict_arg_kinds` off and `warn_unused` are toy settings with no
//!   counterpart in `vilok::checker::CheckOptions`; `unused-task` and
//!   `dependency-invalid` have no real-checker equivalent.
//!
//! Bounds: unit count, name/body/call sizes, retained snapshots, and cached
//! entries are all capped, and stale revisions are rejected instead of
//! serving diagnostics computed for an older snapshot. No parser grammar,
//! interpreter semantics, dependencies, or host permissions are touched.

// Only `SourceSpan` is reused here; the rest of the #274 prototype is
// compiled but unused in this harness, as in other prototype includes.
#[allow(dead_code)]
#[path = "source_span_prototype.rs"]
pub mod source_span_prototype;

pub use source_span_prototype::SourceSpan;

use vilok::checker::{
    Argument, CheckOptions, CheckReport, Expression, Parameter, Program as CheckerProgram,
    Statement, Task, ValueKind,
};

use std::collections::{BTreeMap, BTreeSet};

pub const MAX_UNITS: usize = 64;
pub const MAX_NAME_BYTES: usize = 64;
pub const MAX_BODY_BYTES: usize = 4096;
pub const MAX_CALLS_PER_UNIT: usize = 32;
pub const MAX_RETAINED_SNAPSHOTS: usize = 4;
pub const MAX_CACHE_ENTRIES: usize = 256;

/// Marker an editor snapshot can carry for a syntactically invalid
/// intermediate edit. This fakes a parse failure: the prototype treats it
/// as a parse diagnostic rather than guessing at grammar. The real checker
/// never sees unparseable source, so this state has no real equivalent;
/// see the module docs.
pub const INVALID_MARKER: &str = "\u{1}invalid";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ArgKind {
    Number,
    Text,
    Flag,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    pub target: String,
    pub arg_kinds: Vec<ArgKind>,
}

/// One function/task in a program snapshot. `span` is the #274
/// [`SourceSpan`] of the whole unit definition in the edited source; it is
/// deliberately excluded from the fingerprint so pure insertions above a
/// unit reuse its diagnostics with rebased spans.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unit {
    pub name: String,
    pub params: Vec<ArgKind>,
    pub body: String,
    pub calls: Vec<Call>,
    pub span: SourceSpan,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub revision: u64,
    pub units: Vec<Unit>,
}

/// Fixed analysis settings. Changing them clears the cache because cached
/// diagnostics were computed under different rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Settings {
    pub strict_arg_kinds: bool,
    pub warn_unused: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            strict_arg_kinds: true,
            warn_unused: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub unit: String,
    pub severity: Severity,
    pub code: &'static str,
    pub message: String,
    /// Span of the unit the diagnostic belongs to. The real checker does
    /// not attach spans to its diagnostics yet, so this is unit-level only.
    pub span: SourceSpan,
}

// `SourceSpan` does not implement `Ord`, so ordering is manual: unit,
// severity, code, message, then span start and end, as before.
impl PartialOrd for Diagnostic {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Diagnostic {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.unit
            .cmp(&other.unit)
            .then(self.severity.cmp(&other.severity))
            .then(self.code.cmp(other.code))
            .then(self.message.cmp(&other.message))
            .then(self.span.start.cmp(&other.span.start))
            .then(self.span.end.cmp(&other.span.end))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// Revision is not newer than the last accepted snapshot.
    StaleRevision {
        offered: u64,
        current: u64,
    },
    TooManyUnits,
    NameTooLong,
    BodyTooLong,
    TooManyCalls,
    EmptyName,
    /// A unit span with `start > end` is not a valid #274 `SourceSpan`.
    InvalidSpan,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub reused_units: usize,
    pub recomputed_units: usize,
    pub retained_snapshots: usize,
    pub cache_entries: usize,
}

fn fingerprint(parts: &[&[u8]]) -> u64 {
    // FNV-1a; deterministic across runs, no dependency needed.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        for byte in part.iter().chain(std::iter::once(&0xff)) {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    hash
}

fn kinds_bytes(kinds: &[ArgKind]) -> Vec<u8> {
    kinds
        .iter()
        .map(|kind| match kind {
            ArgKind::Number => b'n',
            ArgKind::Text => b't',
            ArgKind::Flag => b'f',
        })
        .collect()
}

fn validate(snapshot: &Snapshot) -> Result<(), Error> {
    if snapshot.units.len() > MAX_UNITS {
        return Err(Error::TooManyUnits);
    }
    for unit in &snapshot.units {
        if unit.name.is_empty() {
            return Err(Error::EmptyName);
        }
        if unit.name.len() > MAX_NAME_BYTES {
            return Err(Error::NameTooLong);
        }
        if unit.body.len() > MAX_BODY_BYTES {
            return Err(Error::BodyTooLong);
        }
        if unit.calls.len() > MAX_CALLS_PER_UNIT {
            return Err(Error::TooManyCalls);
        }
        if unit.span.start > unit.span.end {
            return Err(Error::InvalidSpan);
        }
    }
    Ok(())
}

/// Diagnostics for one unit, given the signature table of the snapshot.
/// Span offsets are stored relative to the unit start so cached entries can
/// be rebased after insertions or deletions elsewhere in the source.
fn check_unit(
    unit: &Unit,
    signatures: &BTreeMap<&str, &[ArgKind]>,
    invalid_units: &BTreeSet<&str>,
    settings: Settings,
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let mut push = |severity, code, message: String| {
        out.push(Diagnostic {
            unit: unit.name.clone(),
            severity,
            code,
            message,
            span: unit.span,
        });
    };
    if invalid_units.contains(unit.name.as_str()) {
        push(
            Severity::Error,
            "invalid-edit",
            format!("{} does not parse yet", unit.name),
        );
        return out;
    }
    for call in &unit.calls {
        match signatures.get(call.target.as_str()) {
            None => push(
                Severity::Error,
                "unknown-task",
                format!("{} calls unknown task {}", unit.name, call.target),
            ),
            Some(expected) => {
                if invalid_units.contains(call.target.as_str()) {
                    push(
                        Severity::Error,
                        "dependency-invalid",
                        format!("{} depends on invalid task {}", unit.name, call.target),
                    );
                } else if settings.strict_arg_kinds && *expected != call.arg_kinds.as_slice() {
                    push(
                        Severity::Error,
                        "arg-kind-mismatch",
                        format!(
                            "{} passes wrong argument kinds to {}",
                            unit.name, call.target
                        ),
                    );
                }
            }
        }
    }
    out
}

fn signature_table(snapshot: &Snapshot) -> BTreeMap<&str, &[ArgKind]> {
    snapshot
        .units
        .iter()
        .map(|unit| (unit.name.as_str(), unit.params.as_slice()))
        .collect()
}

fn invalid_set(snapshot: &Snapshot) -> BTreeSet<&str> {
    snapshot
        .units
        .iter()
        .filter(|unit| unit.body.contains(INVALID_MARKER))
        .map(|unit| unit.name.as_str())
        .collect()
}

fn duplicate_diagnostics(snapshot: &Snapshot) -> Vec<Diagnostic> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for unit in &snapshot.units {
        if !seen.insert(unit.name.as_str()) {
            out.push(Diagnostic {
                unit: unit.name.clone(),
                severity: Severity::Error,
                code: "duplicate-task",
                message: format!("task {} is defined more than once", unit.name),
                span: unit.span,
            });
        }
    }
    out
}

fn unused_diagnostics(snapshot: &Snapshot, settings: Settings) -> Vec<Diagnostic> {
    if !settings.warn_unused {
        return Vec::new();
    }
    let called: BTreeSet<&str> = snapshot
        .units
        .iter()
        .flat_map(|unit| unit.calls.iter().map(|call| call.target.as_str()))
        .collect();
    snapshot
        .units
        .iter()
        .filter(|unit| !called.contains(unit.name.as_str()))
        .map(|unit| Diagnostic {
            unit: unit.name.clone(),
            severity: Severity::Warning,
            code: "unused-task",
            message: format!("task {} is never called", unit.name),
            span: unit.span,
        })
        .collect()
}

/// Reference implementation: check every unit from scratch. Incremental
/// results must equal this for the same snapshot and settings. This is the
/// prototype's own checker, so the equivalence is self-consistency only;
/// [`real_check`] anchors the same snapshots to `vilok::checker::check`.
pub fn full_check(snapshot: &Snapshot, settings: Settings) -> Result<Vec<Diagnostic>, Error> {
    validate(snapshot)?;
    let signatures = signature_table(snapshot);
    let invalid = invalid_set(snapshot);
    let mut out = duplicate_diagnostics(snapshot);
    for unit in &snapshot.units {
        out.extend(check_unit(unit, &signatures, &invalid, settings));
    }
    out.extend(unused_diagnostics(snapshot, settings));
    out.sort();
    Ok(out)
}

struct CachedUnit {
    fingerprint: u64,
    /// Diagnostics with spans relative to the unit start at cache time.
    relative: Vec<Diagnostic>,
    cached_at_revision: u64,
}

pub struct DiagnosticCache {
    settings: Settings,
    current_revision: Option<u64>,
    entries: BTreeMap<String, CachedUnit>,
    retained: Vec<u64>,
    last_stats: Stats,
}

impl DiagnosticCache {
    pub fn new(settings: Settings) -> Self {
        Self {
            settings,
            current_revision: None,
            entries: BTreeMap::new(),
            retained: Vec::new(),
            last_stats: Stats::default(),
        }
    }

    pub fn set_settings(&mut self, settings: Settings) {
        if settings != self.settings {
            self.settings = settings;
            self.entries.clear();
        }
    }

    pub fn stats(&self) -> Stats {
        self.last_stats.clone()
    }

    /// Fingerprint covers the unit's own content plus each dependency's
    /// existence, signature, and invalid state, so renames, argument-kind
    /// changes, and dependency edits all change dependents' fingerprints.
    fn unit_fingerprint(&self, unit: &Unit, snapshot: &Snapshot) -> u64 {
        let signatures = signature_table(snapshot);
        let invalid = invalid_set(snapshot);
        let mut parts: Vec<Vec<u8>> = vec![
            unit.name.as_bytes().to_vec(),
            kinds_bytes(&unit.params),
            unit.body.as_bytes().to_vec(),
            vec![u8::from(self.settings.strict_arg_kinds)],
        ];
        for call in &unit.calls {
            parts.push(call.target.as_bytes().to_vec());
            parts.push(kinds_bytes(&call.arg_kinds));
            match signatures.get(call.target.as_str()) {
                Some(expected) => parts.push(kinds_bytes(expected)),
                None => parts.push(b"missing".to_vec()),
            }
            parts.push(vec![u8::from(invalid.contains(call.target.as_str()))]);
        }
        let refs: Vec<&[u8]> = parts.iter().map(Vec::as_slice).collect();
        fingerprint(&refs)
    }

    pub fn check(&mut self, snapshot: &Snapshot) -> Result<Vec<Diagnostic>, Error> {
        validate(snapshot)?;
        if let Some(current) = self.current_revision
            && snapshot.revision <= current
        {
            return Err(Error::StaleRevision {
                offered: snapshot.revision,
                current,
            });
        }
        let signatures = signature_table(snapshot);
        let invalid = invalid_set(snapshot);
        let mut out = duplicate_diagnostics(snapshot);
        let mut reused = 0usize;
        let mut recomputed = 0usize;
        let present: BTreeSet<&str> = snapshot
            .units
            .iter()
            .map(|unit| unit.name.as_str())
            .collect();
        // Drop entries for renamed or deleted units so stale diagnostics
        // can never resurface under an old name.
        self.entries
            .retain(|name, _| present.contains(name.as_str()));
        for unit in &snapshot.units {
            let print = self.unit_fingerprint(unit, snapshot);
            match self.entries.get(&unit.name) {
                Some(cached) if cached.fingerprint == print => {
                    reused += 1;
                    for diag in &cached.relative {
                        let mut rebased = diag.clone();
                        rebased.span = SourceSpan {
                            start: unit.span.start + diag.span.start,
                            end: unit.span.start + diag.span.end,
                        };
                        out.push(rebased);
                    }
                }
                _ => {
                    recomputed += 1;
                    let fresh = check_unit(unit, &signatures, &invalid, self.settings);
                    let relative = fresh
                        .iter()
                        .map(|diag| {
                            let mut rel = diag.clone();
                            rel.span = SourceSpan {
                                start: diag.span.start - unit.span.start,
                                end: diag.span.end - unit.span.start,
                            };
                            rel
                        })
                        .collect();
                    self.entries.insert(
                        unit.name.clone(),
                        CachedUnit {
                            fingerprint: print,
                            relative,
                            cached_at_revision: snapshot.revision,
                        },
                    );
                    out.extend(fresh);
                }
            }
        }
        // Bound cache work: evict oldest entries beyond the cap.
        while self.entries.len() > MAX_CACHE_ENTRIES {
            let oldest = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.cached_at_revision)
                .map(|(name, _)| name.clone());
            match oldest {
                Some(name) => {
                    self.entries.remove(&name);
                }
                None => break,
            }
        }
        out.extend(unused_diagnostics(snapshot, self.settings));
        out.sort();
        self.current_revision = Some(snapshot.revision);
        self.retained.push(snapshot.revision);
        if self.retained.len() > MAX_RETAINED_SNAPSHOTS {
            let excess = self.retained.len() - MAX_RETAINED_SNAPSHOTS;
            self.retained.drain(..excess);
        }
        self.last_stats = Stats {
            reused_units: reused,
            recomputed_units: recomputed,
            retained_snapshots: self.retained.len(),
            cache_entries: self.entries.len(),
        };
        Ok(out)
    }
}

fn value_kind(kind: ArgKind) -> ValueKind {
    match kind {
        ArgKind::Number => ValueKind::Number,
        ArgKind::Text => ValueKind::Text,
        ArgKind::Flag => ValueKind::YesNo,
    }
}

/// Lower a toy snapshot into the real checker's in-memory program: each
/// unit becomes a no-result task whose body evaluates its hand-listed
/// calls with literal arguments of the stated kinds. Parameter names are
/// synthesised (`arg0`, `arg1`, ...) because toy units do not name them.
///
/// This is an adapter over the toy model, not parsed source. Units carrying
/// [`INVALID_MARKER`] are lowered like any other unit, because the real
/// checker has no invalid-unit input; callers comparing against
/// [`full_check`] should only do so for snapshots without the marker.
#[must_use]
pub fn checker_program(snapshot: &Snapshot) -> CheckerProgram {
    let tasks = snapshot
        .units
        .iter()
        .map(|unit| {
            let parameters = unit
                .params
                .iter()
                .enumerate()
                .map(|(index, kind)| Parameter::new(format!("arg{index}"), value_kind(*kind)))
                .collect();
            let body = unit
                .calls
                .iter()
                .map(|call| {
                    Statement::Evaluate(Expression::call(
                        call.target.clone(),
                        call.arg_kinds
                            .iter()
                            .map(|kind| Argument::literal(value_kind(*kind)))
                            .collect(),
                    ))
                })
                .collect();
            Task::without_result(unit.name.clone(), parameters, body)
        })
        .collect();
    CheckerProgram::new(Vec::new(), tasks)
}

/// Run the real `vilok::checker::check` on the lowered snapshot, so tests
/// can compare toy diagnostic codes against real checker diagnostics for
/// the same units. Real diagnostics have no spans, so this validates codes
/// and counts, never span rebasing.
#[must_use]
pub fn real_check(snapshot: &Snapshot) -> CheckReport {
    vilok::checker::check(&checker_program(snapshot), CheckOptions::default())
}
