#![forbid(unsafe_code)]
//! Proposal only: deterministic logical-tick event scheduler for headless GUI scenes.
//! Driven strictly by explicitly supplied logical ticks; no real timers, OS threads,
//! async runtime, or coupling to modal/keyboard routing.

use std::collections::BTreeMap;

pub const MAX_QUEUED_EVENTS: usize = 64;
pub const MAX_CONTROLS: usize = 64;
pub const MAX_DISPATCH_PER_STEP: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ControlId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EventId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SchedulerLimits {
    pub max_queue_len: usize,
    pub max_dispatch_per_step: usize,
}

impl Default for SchedulerLimits {
    fn default() -> Self {
        Self {
            max_queue_len: MAX_QUEUED_EVENTS,
            max_dispatch_per_step: MAX_DISPATCH_PER_STEP,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SchedulerError {
    InvalidLimits,
    TooManyControls,
    DuplicateControl(ControlId),
    UnknownControl(ControlId),
    QueueExhausted { capacity: usize },
    TickOverflow,
    BackwardTick { current: u64, target: u64 },
    SequenceOverflow,
    DispatchBudgetExceeded { due: usize, limit: usize },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DispatchedEvent<T> {
    pub id: EventId,
    pub due_tick: u64,
    pub control_id: Option<ControlId>,
    pub payload: T,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DispatchOutcome<T> {
    pub current_tick: u64,
    pub dispatched: Vec<DispatchedEvent<T>>,
    pub dropped_stale: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ScheduledEntry<T> {
    id: EventId,
    due_tick: u64,
    seq: u64,
    control: Option<(ControlId, u64)>,
    payload: T,
}

#[derive(Clone, Debug)]
pub struct TickScheduler<T> {
    current_tick: u64,
    next_seq: u64,
    next_control_gen: u64,
    limits: SchedulerLimits,
    controls: BTreeMap<ControlId, u64>,
    queue: Vec<ScheduledEntry<T>>,
}

impl<T> TickScheduler<T> {
    pub fn new(limits: SchedulerLimits) -> Result<Self, SchedulerError> {
        if limits.max_queue_len == 0
            || limits.max_queue_len > MAX_QUEUED_EVENTS
            || limits.max_dispatch_per_step == 0
            || limits.max_dispatch_per_step > MAX_DISPATCH_PER_STEP
        {
            return Err(SchedulerError::InvalidLimits);
        }
        Ok(Self {
            current_tick: 0,
            next_seq: 1,
            next_control_gen: 1,
            limits,
            controls: BTreeMap::new(),
            queue: Vec::new(),
        })
    }

    pub fn current_tick(&self) -> u64 {
        self.current_tick
    }

    pub fn pending_len(&self) -> usize {
        self.queue.len()
    }

    pub fn control_count(&self) -> usize {
        self.controls.len()
    }

    pub fn register_control(&mut self, id: ControlId) -> Result<(), SchedulerError> {
        if self.controls.contains_key(&id) {
            return Err(SchedulerError::DuplicateControl(id));
        }
        if self.controls.len() >= MAX_CONTROLS {
            return Err(SchedulerError::TooManyControls);
        }
        let next_gen = self
            .next_control_gen
            .checked_add(1)
            .ok_or(SchedulerError::SequenceOverflow)?;
        let gen_id = self.next_control_gen;
        self.next_control_gen = next_gen;
        self.controls.insert(id, gen_id);
        Ok(())
    }

    pub fn remove_control(&mut self, id: ControlId) -> bool {
        self.controls.remove(&id).is_some()
    }

    pub fn schedule_after(
        &mut self,
        delay: u64,
        control_id: Option<ControlId>,
        payload: T,
    ) -> Result<EventId, SchedulerError> {
        let due_tick = self
            .current_tick
            .checked_add(delay)
            .ok_or(SchedulerError::TickOverflow)?;
        self.schedule_at(due_tick, control_id, payload)
    }

    pub fn schedule_at(
        &mut self,
        due_tick: u64,
        control_id: Option<ControlId>,
        payload: T,
    ) -> Result<EventId, SchedulerError> {
        if due_tick < self.current_tick {
            return Err(SchedulerError::BackwardTick {
                current: self.current_tick,
                target: due_tick,
            });
        }
        if self.queue.len() >= self.limits.max_queue_len {
            return Err(SchedulerError::QueueExhausted {
                capacity: self.limits.max_queue_len,
            });
        }
        let control = match control_id {
            Some(cid) => {
                let Some(&gen_id) = self.controls.get(&cid) else {
                    return Err(SchedulerError::UnknownControl(cid));
                };
                Some((cid, gen_id))
            }
            None => None,
        };
        let next_seq = self
            .next_seq
            .checked_add(1)
            .ok_or(SchedulerError::SequenceOverflow)?;
        let seq = self.next_seq;
        let id = EventId(seq);
        self.next_seq = next_seq;

        self.queue.push(ScheduledEntry {
            id,
            due_tick,
            seq,
            control,
            payload,
        });
        Ok(id)
    }

    /// Atomically schedules a batch of `(delay, control_id, payload)` events.
    /// If any item fails validation or would exhaust capacity, no events are enqueued.
    pub fn schedule_batch<I>(&mut self, items: I) -> Result<Vec<EventId>, SchedulerError>
    where
        I: IntoIterator<Item = (u64, Option<ControlId>, T)>,
    {
        let items: Vec<(u64, Option<ControlId>, T)> = items.into_iter().collect();
        let new_len =
            self.queue
                .len()
                .checked_add(items.len())
                .ok_or(SchedulerError::QueueExhausted {
                    capacity: self.limits.max_queue_len,
                })?;
        if new_len > self.limits.max_queue_len {
            return Err(SchedulerError::QueueExhausted {
                capacity: self.limits.max_queue_len,
            });
        }

        let mut next_seq = self.next_seq;
        let mut prepared = Vec::with_capacity(items.len());
        let mut ids = Vec::with_capacity(items.len());

        for (delay, control_id, payload) in items {
            let due_tick = self
                .current_tick
                .checked_add(delay)
                .ok_or(SchedulerError::TickOverflow)?;
            let control = match control_id {
                Some(cid) => {
                    let Some(&gen_id) = self.controls.get(&cid) else {
                        return Err(SchedulerError::UnknownControl(cid));
                    };
                    Some((cid, gen_id))
                }
                None => None,
            };
            let advanced_seq = next_seq
                .checked_add(1)
                .ok_or(SchedulerError::SequenceOverflow)?;
            let id = EventId(next_seq);
            prepared.push(ScheduledEntry {
                id,
                due_tick,
                seq: next_seq,
                control,
                payload,
            });
            ids.push(id);
            next_seq = advanced_seq;
        }

        self.next_seq = next_seq;
        self.queue.extend(prepared);
        Ok(ids)
    }

    pub fn cancel(&mut self, id: EventId) -> bool {
        if let Some(pos) = self.queue.iter().position(|entry| entry.id == id) {
            self.queue.swap_remove(pos);
            true
        } else {
            false
        }
    }

    pub fn advance_by(&mut self, delta: u64) -> Result<DispatchOutcome<T>, SchedulerError> {
        let target = self
            .current_tick
            .checked_add(delta)
            .ok_or(SchedulerError::TickOverflow)?;
        self.advance_to(target)
    }

    /// Atomically advances the logical clock to `target_tick` and returns all due
    /// non-stale events ordered by `(due_tick ASC, insertion_seq ASC)`.
    /// If `target_tick < current_tick` or due live events exceed `max_dispatch_per_step`,
    /// returns an error without mutating the clock or queue.
    pub fn advance_to(&mut self, target_tick: u64) -> Result<DispatchOutcome<T>, SchedulerError> {
        if target_tick < self.current_tick {
            return Err(SchedulerError::BackwardTick {
                current: self.current_tick,
                target: target_tick,
            });
        }

        let due_live_count = self
            .queue
            .iter()
            .filter(|entry| entry.due_tick <= target_tick && is_entry_live(&self.controls, entry))
            .count();

        if due_live_count > self.limits.max_dispatch_per_step {
            return Err(SchedulerError::DispatchBudgetExceeded {
                due: due_live_count,
                limit: self.limits.max_dispatch_per_step,
            });
        }

        let mut remaining = Vec::with_capacity(self.queue.len());
        let mut due = Vec::with_capacity(due_live_count);
        let mut dropped_stale = 0usize;

        for entry in self.queue.drain(..) {
            if entry.due_tick <= target_tick {
                if is_entry_live(&self.controls, &entry) {
                    due.push(entry);
                } else {
                    dropped_stale += 1;
                }
            } else {
                remaining.push(entry);
            }
        }

        self.queue = remaining;
        self.current_tick = target_tick;

        due.sort_by(|a, b| a.due_tick.cmp(&b.due_tick).then_with(|| a.seq.cmp(&b.seq)));
        let dispatched = due
            .into_iter()
            .map(|entry| DispatchedEvent {
                id: entry.id,
                due_tick: entry.due_tick,
                control_id: entry.control.map(|(cid, _)| cid),
                payload: entry.payload,
            })
            .collect();

        Ok(DispatchOutcome {
            current_tick: target_tick,
            dispatched,
            dropped_stale,
        })
    }
}

fn is_entry_live<T>(controls: &BTreeMap<ControlId, u64>, entry: &ScheduledEntry<T>) -> bool {
    match entry.control {
        Some((cid, gen_id)) => controls.get(&cid) == Some(&gen_id),
        None => true,
    }
}
