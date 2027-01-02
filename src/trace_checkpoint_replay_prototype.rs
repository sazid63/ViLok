//! Isolated, dependency-free deterministic bounded replay prototype for
//! synthetic interpreter state checkpoints and typed state deltas.
//!
//! # Purpose & Relationship to Existing Prototypes
//! This proposal complements `src/trace_prototype.rs` (display-only formatted
//! execution trace events) and `src/redacted_trace_prototype.rs` (redacted trace
//! summaries). Those prototypes emit stringified lines for humans without typed
//! state reconstruction. Keeping this module separate avoids changing those
//! prototypes, adding external dependencies, touching live execution, or
//! introducing unapproved source syntax.
//!
//! # Model
//! - [`InterpreterState`] is a non-empty stack of deterministic `BTreeMap`
//!   variable scopes (`scopes[0]` is the root scope).
//! - [`StateValue`] supports `Int(i64)`, `Bool(bool)`, `Text(String)`, and
//!   nested `List(Vec<StateValue>)`.
//! - [`StateDelta`] models five typed transitions:
//!   - `Declare { name, value }`: binds a new variable in the top scope.
//!   - `Assign { name, value }`: updates an existing variable in the nearest
//!     enclosing scope, preserving its [`ValueType`].
//!   - `Remove { name }`: removes an existing binding from the top scope.
//!   - `PushScope`: pushes a new empty local scope.
//!   - `PopScope`: pops the top local scope (never the root scope).
//! - [`ReplayLog`] stores strictly monotonic [`StepRecord`] entries (`u64`) and
//!   a bounded `BTreeMap<u64, Checkpoint>` of retained immutable checkpoints.
//!
//! # Deterministic Behavior
//! All maps use `BTreeMap`, all step indices are strictly increasing `u64`, and
//! replay always selects the greatest retained checkpoint with
//! `checkpoint.step <= target_step`. Rewinding to an earlier step and replaying
//! forward to a later step produces a state strictly equal to direct execution.
//!
//! # Algorithmic Complexity
//! Let `N` be the number of recorded steps, `C` the number of retained
//! checkpoints, `K` the distance in steps from the selected base checkpoint to
//! `target_step`, `E` total bindings, and `D` maximum nesting depth:
//! - `append_step`: `O(log C + log E + D)` validation and state transition.
//! - `replay_to`: `O(log N + log C + K * (log E + D))` time, `O(E)` cloned state
//!   space (capped by `max_replay_work`).
//! - `compare_checkpoint`: same as `replay_to` plus `O(E)` structural equality.
//!
//! # Explicit Resource Limits ([`ReplayLimits`])
//! - `max_steps`: maximum recorded deltas (`DEFAULT_MAX_STEPS = 4_096`).
//! - `max_checkpoints`: maximum retained checkpoints
//!   (`DEFAULT_MAX_CHECKPOINTS = 64`).
//! - `max_scopes`: maximum active scope stack depth (`DEFAULT_MAX_SCOPES = 32`).
//! - `max_entries`: maximum total bindings across all scopes
//!   (`DEFAULT_MAX_ENTRIES = 1_024`).
//! - `max_depth`: maximum nesting depth of a [`StateValue`] (scalars have depth
//!   `1`, nested lists increment by `1`; `DEFAULT_MAX_DEPTH = 16`).
//! - `max_text_bytes`: maximum UTF-8 byte length of any `StateValue::Text`
//!   (`DEFAULT_MAX_TEXT_BYTES = 1_024`).
//! - `max_replay_work`: maximum deltas replayed during a single `replay_to` or
//!   `compare_checkpoint` call (`DEFAULT_MAX_REPLAY_WORK = 256`).
//!
//! # Failure Semantics
//! Every invalid operation returns a typed [`ReplayError`] without mutating
//! previously committed log state:
//! - Non-monotonic step numbers are rejected.
//! - Invalid identifiers, duplicate declarations, missing bindings, type
//!   mismatches, and popping the root scope fail explicitly.
//! - Missing base checkpoints or unknown target steps fail explicitly.
//! - Reaching `max_replay_work` succeeds when `deltas_replayed == max_replay_work`
//!   and fails with [`ReplayError::ReplayWorkExhausted`] on the next delta.
//! - [`ReplayLog::compare_checkpoint`] fails with
//!   [`ReplayError::CheckpointMismatch`] whenever reconstructed state differs
//!   from the supplied checkpoint.
//!
//! # Remaining Limitations
//! - Operates purely on synthetic in-memory deltas; no real runtime hook, no
//!   secret redaction pipeline, no persistent disk serialization, and no I/O.
//! - `Assign` preserves top-level [`ValueType`] only; list element homogeneity
//!   is intentionally not enforced.
//! - Checkpoint eviction under [`CheckpointRetention::EvictOldest`] drops the
//!   oldest retained checkpoint (which may make earlier steps un-replayable
//!   and return [`ReplayError::MissingCheckpoint`], as expected for bounded
//!   retention).

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;

pub const DEFAULT_MAX_STEPS: usize = 4_096;
pub const DEFAULT_MAX_CHECKPOINTS: usize = 64;
pub const DEFAULT_MAX_SCOPES: usize = 32;
pub const DEFAULT_MAX_ENTRIES: usize = 1_024;
pub const DEFAULT_MAX_DEPTH: usize = 16;
pub const DEFAULT_MAX_TEXT_BYTES: usize = 1_024;
pub const DEFAULT_MAX_REPLAY_WORK: usize = 256;

/// Coarse type tag used to validate typed `Assign` deltas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueType {
    Int,
    Bool,
    Text,
    List,
}

/// Immutable typed value stored inside a synthetic interpreter scope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StateValue {
    Int(i64),
    Bool(bool),
    Text(String),
    List(Vec<StateValue>),
}

impl StateValue {
    pub fn value_type(&self) -> ValueType {
        match self {
            Self::Int(_) => ValueType::Int,
            Self::Bool(_) => ValueType::Bool,
            Self::Text(_) => ValueType::Text,
            Self::List(_) => ValueType::List,
        }
    }

    /// Validates value nesting depth and text byte size iteratively without
    /// risking stack overflow on deeply nested caller inputs.
    pub fn validate(&self, limits: &ReplayLimits) -> Result<(), ReplayError> {
        let mut stack = vec![(self, 1usize)];
        while let Some((value, depth)) = stack.pop() {
            if depth > limits.max_depth {
                return Err(ReplayError::DepthLimitExceeded {
                    limit: limits.max_depth,
                    actual: depth,
                });
            }
            match value {
                Self::Text(text) => {
                    if text.len() > limits.max_text_bytes {
                        return Err(ReplayError::TextLimitExceeded {
                            limit: limits.max_text_bytes,
                            actual: text.len(),
                        });
                    }
                }
                Self::List(items) => {
                    for item in items {
                        stack.push((item, depth + 1));
                    }
                }
                Self::Int(_) | Self::Bool(_) => {}
            }
        }
        Ok(())
    }
}

/// Single lexical scope mapping identifier -> immutable value.
pub type StateScope = BTreeMap<String, StateValue>;

/// Immutable stack of scopes representing interpreter local state.
///
/// Invariant: `scopes` is always non-empty (`scopes[0]` is the root scope).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterpreterState {
    pub scopes: Vec<StateScope>,
}

impl InterpreterState {
    pub fn empty() -> Self {
        Self {
            scopes: vec![StateScope::new()],
        }
    }

    pub fn from_root(root: StateScope) -> Self {
        Self { scopes: vec![root] }
    }

    pub fn total_entries(&self) -> usize {
        self.scopes.iter().map(BTreeMap::len).sum()
    }

    /// Looks up a binding from the innermost scope outward.
    pub fn get(&self, name: &str) -> Option<&StateValue> {
        self.scopes.iter().rev().find_map(|scope| scope.get(name))
    }

    pub fn validate(&self, limits: &ReplayLimits) -> Result<(), ReplayError> {
        if self.scopes.is_empty() {
            return Err(ReplayError::EmptyScopeStack);
        }
        if self.scopes.len() > limits.max_scopes {
            return Err(ReplayError::ScopeLimitExceeded {
                limit: limits.max_scopes,
                actual: self.scopes.len(),
            });
        }
        let entries = self.total_entries();
        if entries > limits.max_entries {
            return Err(ReplayError::EntryLimitExceeded {
                limit: limits.max_entries,
                actual: entries,
            });
        }
        for scope in &self.scopes {
            for (name, value) in scope {
                validate_identifier(name)?;
                value.validate(limits)?;
            }
        }
        Ok(())
    }
}

/// Typed, validated transition from one logical step to the next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StateDelta {
    Declare { name: String, value: StateValue },
    Assign { name: String, value: StateValue },
    Remove { name: String },
    PushScope,
    PopScope,
}

/// One recorded delta attached to its logical step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepRecord {
    pub step: u64,
    pub delta: StateDelta,
}

/// Immutable state snapshot captured at a logical step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkpoint {
    pub step: u64,
    pub state: InterpreterState,
}

/// Explicit policy when checkpoint storage reaches `limits.max_checkpoints`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckpointRetention {
    /// Reject storing a new checkpoint once `max_checkpoints` is reached.
    RejectWhenFull,
    /// Evict the oldest retained checkpoint to keep memory strictly bounded.
    EvictOldest,
}

/// Explicit resource bounds enforced across recording and replay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplayLimits {
    pub max_steps: usize,
    pub max_checkpoints: usize,
    pub max_scopes: usize,
    pub max_entries: usize,
    pub max_depth: usize,
    pub max_text_bytes: usize,
    pub max_replay_work: usize,
}

impl Default for ReplayLimits {
    fn default() -> Self {
        Self {
            max_steps: DEFAULT_MAX_STEPS,
            max_checkpoints: DEFAULT_MAX_CHECKPOINTS,
            max_scopes: DEFAULT_MAX_SCOPES,
            max_entries: DEFAULT_MAX_ENTRIES,
            max_depth: DEFAULT_MAX_DEPTH,
            max_text_bytes: DEFAULT_MAX_TEXT_BYTES,
            max_replay_work: DEFAULT_MAX_REPLAY_WORK,
        }
    }
}

/// Output returned by [`ReplayLog::replay_to`] and [`ReplayLog::compare_checkpoint`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayResult {
    pub target_step: u64,
    pub base_checkpoint_step: u64,
    pub deltas_replayed: usize,
    pub state: InterpreterState,
}

/// Typed failure modes returned by the replay engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplayError {
    EmptyScopeStack,
    NonMonotonicStep {
        previous: u64,
        got: u64,
    },
    EmptyIdentifier,
    InvalidIdentifier {
        name: String,
    },
    DuplicateBinding {
        name: String,
    },
    MissingBinding {
        name: String,
    },
    TypeMismatch {
        name: String,
        expected: ValueType,
        got: ValueType,
    },
    CannotPopRootScope,
    StepLimitExceeded {
        limit: usize,
    },
    CheckpointLimitExceeded {
        limit: usize,
    },
    ScopeLimitExceeded {
        limit: usize,
        actual: usize,
    },
    EntryLimitExceeded {
        limit: usize,
        actual: usize,
    },
    DepthLimitExceeded {
        limit: usize,
        actual: usize,
    },
    TextLimitExceeded {
        limit: usize,
        actual: usize,
    },
    MissingCheckpoint {
        target_step: u64,
    },
    TargetStepOutOfRange {
        target_step: u64,
    },
    ReplayWorkExhausted {
        limit: usize,
        failed_at_step: u64,
    },
    CheckpointMismatch {
        step: u64,
        expected: Box<InterpreterState>,
        actual: Box<InterpreterState>,
    },
}

impl fmt::Display for ReplayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyScopeStack => write!(f, "interpreter state must contain at least one scope"),
            Self::NonMonotonicStep { previous, got } => {
                write!(f, "step {got} must be strictly greater than {previous}")
            }
            Self::EmptyIdentifier => write!(f, "binding identifier cannot be empty"),
            Self::InvalidIdentifier { name } => write!(f, "invalid binding identifier '{name}'"),
            Self::DuplicateBinding { name } => {
                write!(f, "binding '{name}' already exists in current scope")
            }
            Self::MissingBinding { name } => write!(f, "binding '{name}' does not exist"),
            Self::TypeMismatch {
                name,
                expected,
                got,
            } => write!(
                f,
                "type mismatch for '{name}': expected {expected:?}, got {got:?}"
            ),
            Self::CannotPopRootScope => write!(f, "cannot pop the root scope"),
            Self::StepLimitExceeded { limit } => {
                write!(f, "step limit exceeded ({limit})")
            }
            Self::CheckpointLimitExceeded { limit } => {
                write!(f, "checkpoint limit exceeded ({limit})")
            }
            Self::ScopeLimitExceeded { limit, actual } => {
                write!(f, "scope limit exceeded ({actual} > {limit})")
            }
            Self::EntryLimitExceeded { limit, actual } => {
                write!(f, "entry limit exceeded ({actual} > {limit})")
            }
            Self::DepthLimitExceeded { limit, actual } => {
                write!(f, "state nesting depth limit exceeded ({actual} > {limit})")
            }
            Self::TextLimitExceeded { limit, actual } => {
                write!(f, "text length limit exceeded ({actual} > {limit})")
            }
            Self::MissingCheckpoint { target_step } => {
                write!(f, "no retained checkpoint at or before step {target_step}")
            }
            Self::TargetStepOutOfRange { target_step } => {
                write!(f, "step {target_step} is not present in the replay log")
            }
            Self::ReplayWorkExhausted {
                limit,
                failed_at_step,
            } => write!(
                f,
                "replay work budget exhausted (limit {limit}) before step {failed_at_step}"
            ),
            Self::CheckpointMismatch { step, .. } => {
                write!(f, "replayed state does not match checkpoint at step {step}")
            }
        }
    }
}

impl Error for ReplayError {}

fn validate_identifier(name: &str) -> Result<(), ReplayError> {
    if name.is_empty() {
        return Err(ReplayError::EmptyIdentifier);
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
    {
        return Err(ReplayError::InvalidIdentifier {
            name: name.to_owned(),
        });
    }
    Ok(())
}

/// Applies a single validated [`StateDelta`] to a cloned state, returning the
/// next immutable state without mutating `state` on error.
pub fn apply_delta(
    state: &InterpreterState,
    delta: &StateDelta,
    limits: &ReplayLimits,
) -> Result<InterpreterState, ReplayError> {
    let mut next = state.clone();
    match delta {
        StateDelta::Declare { name, value } => {
            validate_identifier(name)?;
            value.validate(limits)?;
            let Some(top) = next.scopes.last_mut() else {
                return Err(ReplayError::EmptyScopeStack);
            };
            if top.contains_key(name) {
                return Err(ReplayError::DuplicateBinding { name: name.clone() });
            }
            let total = state.total_entries() + 1;
            if total > limits.max_entries {
                return Err(ReplayError::EntryLimitExceeded {
                    limit: limits.max_entries,
                    actual: total,
                });
            }
            top.insert(name.clone(), value.clone());
        }
        StateDelta::Assign { name, value } => {
            validate_identifier(name)?;
            value.validate(limits)?;
            let target = next
                .scopes
                .iter_mut()
                .rev()
                .find_map(|scope| scope.get_mut(name))
                .ok_or_else(|| ReplayError::MissingBinding { name: name.clone() })?;
            let expected = target.value_type();
            let got = value.value_type();
            if expected != got {
                return Err(ReplayError::TypeMismatch {
                    name: name.clone(),
                    expected,
                    got,
                });
            }
            *target = value.clone();
        }
        StateDelta::Remove { name } => {
            validate_identifier(name)?;
            let Some(top) = next.scopes.last_mut() else {
                return Err(ReplayError::EmptyScopeStack);
            };
            if top.remove(name).is_none() {
                return Err(ReplayError::MissingBinding { name: name.clone() });
            }
        }
        StateDelta::PushScope => {
            if next.scopes.len() >= limits.max_scopes {
                return Err(ReplayError::ScopeLimitExceeded {
                    limit: limits.max_scopes,
                    actual: next.scopes.len() + 1,
                });
            }
            next.scopes.push(StateScope::new());
        }
        StateDelta::PopScope => {
            if next.scopes.len() <= 1 {
                return Err(ReplayError::CannotPopRootScope);
            }
            next.scopes.pop();
        }
    }
    Ok(next)
}

/// Bounded append-only log of typed deltas and retained immutable checkpoints.
#[derive(Debug, Clone)]
pub struct ReplayLog {
    limits: ReplayLimits,
    retention: CheckpointRetention,
    steps: Vec<StepRecord>,
    checkpoints: BTreeMap<u64, Checkpoint>,
    last_step: u64,
    latest_state: InterpreterState,
}

impl ReplayLog {
    /// Creates a log anchored at `initial_step` with a validated root checkpoint.
    pub fn new(
        initial_step: u64,
        initial_state: InterpreterState,
        limits: ReplayLimits,
        retention: CheckpointRetention,
    ) -> Result<Self, ReplayError> {
        initial_state.validate(&limits)?;
        let mut checkpoints = BTreeMap::new();
        if limits.max_checkpoints == 0 {
            return Err(ReplayError::CheckpointLimitExceeded { limit: 0 });
        }
        checkpoints.insert(
            initial_step,
            Checkpoint {
                step: initial_step,
                state: initial_state.clone(),
            },
        );
        Ok(Self {
            limits,
            retention,
            steps: Vec::new(),
            checkpoints,
            last_step: initial_step,
            latest_state: initial_state,
        })
    }

    /// Constructs a log from explicit sparse records and retained checkpoints
    /// for testing missing-checkpoint or sparse-step recovery paths.
    pub fn from_parts(
        steps: Vec<StepRecord>,
        checkpoints: BTreeMap<u64, Checkpoint>,
        limits: ReplayLimits,
        retention: CheckpointRetention,
    ) -> Result<Self, ReplayError> {
        if steps.len() > limits.max_steps {
            return Err(ReplayError::StepLimitExceeded {
                limit: limits.max_steps,
            });
        }
        if checkpoints.len() > limits.max_checkpoints {
            return Err(ReplayError::CheckpointLimitExceeded {
                limit: limits.max_checkpoints,
            });
        }
        for pair in steps.windows(2) {
            if pair[1].step <= pair[0].step {
                return Err(ReplayError::NonMonotonicStep {
                    previous: pair[0].step,
                    got: pair[1].step,
                });
            }
        }
        for (key, cp) in &checkpoints {
            if *key != cp.step {
                return Err(ReplayError::MissingCheckpoint { target_step: *key });
            }
            cp.state.validate(&limits)?;
        }
        let last_step = steps
            .last()
            .map(|r| r.step)
            .or_else(|| checkpoints.keys().next_back().copied())
            .unwrap_or(0);
        let latest_state = checkpoints
            .values()
            .next_back()
            .map(|cp| cp.state.clone())
            .unwrap_or_else(InterpreterState::empty);
        Ok(Self {
            limits,
            retention,
            steps,
            checkpoints,
            last_step,
            latest_state,
        })
    }

    pub fn step_count(&self) -> usize {
        self.steps.len()
    }

    pub fn checkpoint_count(&self) -> usize {
        self.checkpoints.len()
    }

    pub fn checkpoint_steps(&self) -> Vec<u64> {
        self.checkpoints.keys().copied().collect()
    }

    pub fn current_state(&self) -> &InterpreterState {
        &self.latest_state
    }

    pub fn remove_checkpoint(&mut self, step: u64) -> Option<Checkpoint> {
        self.checkpoints.remove(&step)
    }

    /// Appends a strictly monotonic step and optionally retains a checkpoint.
    pub fn append_step(
        &mut self,
        step: u64,
        delta: StateDelta,
        retain_checkpoint: bool,
    ) -> Result<InterpreterState, ReplayError> {
        if step <= self.last_step {
            return Err(ReplayError::NonMonotonicStep {
                previous: self.last_step,
                got: step,
            });
        }
        if self.steps.len() >= self.limits.max_steps {
            return Err(ReplayError::StepLimitExceeded {
                limit: self.limits.max_steps,
            });
        }
        let next_state = apply_delta(&self.latest_state, &delta, &self.limits)?;
        if retain_checkpoint && !self.checkpoints.contains_key(&step) {
            if self.checkpoints.len() >= self.limits.max_checkpoints {
                match self.retention {
                    CheckpointRetention::RejectWhenFull => {
                        return Err(ReplayError::CheckpointLimitExceeded {
                            limit: self.limits.max_checkpoints,
                        });
                    }
                    CheckpointRetention::EvictOldest => {
                        if let Some(&oldest) = self.checkpoints.keys().next() {
                            self.checkpoints.remove(&oldest);
                        }
                    }
                }
            }
            self.checkpoints.insert(
                step,
                Checkpoint {
                    step,
                    state: next_state.clone(),
                },
            );
        }
        self.steps.push(StepRecord { step, delta });
        self.last_step = step;
        self.latest_state = next_state.clone();
        Ok(next_state)
    }

    /// Deterministically replays to `target_step` from the nearest retained
    /// checkpoint at or before `target_step`, charging 1 work unit per delta.
    pub fn replay_to(&self, target_step: u64) -> Result<ReplayResult, ReplayError> {
        let Some((&base_step, base_cp)) = self.checkpoints.range(..=target_step).next_back() else {
            return Err(ReplayError::MissingCheckpoint { target_step });
        };

        if target_step == base_step {
            return Ok(ReplayResult {
                target_step,
                base_checkpoint_step: base_step,
                deltas_replayed: 0,
                state: base_cp.state.clone(),
            });
        }

        let target_idx = self
            .steps
            .binary_search_by_key(&target_step, |record| record.step)
            .map_err(|_| ReplayError::TargetStepOutOfRange { target_step })?;

        let start_idx = self
            .steps
            .partition_point(|record| record.step <= base_step);

        let mut state = base_cp.state.clone();
        let mut replayed = 0usize;
        for record in &self.steps[start_idx..=target_idx] {
            if replayed >= self.limits.max_replay_work {
                return Err(ReplayError::ReplayWorkExhausted {
                    limit: self.limits.max_replay_work,
                    failed_at_step: record.step,
                });
            }
            state = apply_delta(&state, &record.delta, &self.limits)?;
            replayed += 1;
        }

        Ok(ReplayResult {
            target_step,
            base_checkpoint_step: base_step,
            deltas_replayed: replayed,
            state,
        })
    }

    /// Replays to `expected.step` and verifies exact structural state equality.
    pub fn compare_checkpoint(&self, expected: &Checkpoint) -> Result<ReplayResult, ReplayError> {
        let result = self.replay_to(expected.step)?;
        if result.state != expected.state {
            return Err(ReplayError::CheckpointMismatch {
                step: expected.step,
                expected: Box::new(expected.state.clone()),
                actual: Box::new(result.state),
            });
        }
        Ok(result)
    }
}
