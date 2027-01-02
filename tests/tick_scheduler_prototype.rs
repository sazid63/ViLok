#![forbid(unsafe_code)]

#[path = "../src/tick_scheduler_prototype.rs"]
mod tick_scheduler_prototype;

use tick_scheduler_prototype::{
    ControlId, EventId, MAX_CONTROLS, MAX_DISPATCH_PER_STEP, MAX_QUEUED_EVENTS, SchedulerError,
    SchedulerLimits, TickScheduler,
};

#[test]
fn dispatches_same_tick_events_in_fifo_order() {
    let mut sched = TickScheduler::new(SchedulerLimits::default()).unwrap();
    let btn = ControlId(1);
    sched.register_control(btn).unwrap();

    // Schedule out-of-order ticks, with three events sharing tick 5.
    let e_late = sched.schedule_after(10, None, "t10").unwrap();
    let e_5a = sched.schedule_after(5, Some(btn), "t5-a").unwrap();
    let e_5b = sched.schedule_after(5, Some(btn), "t5-b").unwrap();
    let e_2 = sched.schedule_after(2, None, "t2").unwrap();
    let e_5c = sched.schedule_after(5, None, "t5-c").unwrap();

    let out = sched.advance_to(5).unwrap();
    assert_eq!(out.current_tick, 5);
    assert_eq!(out.dropped_stale, 0);
    let ids_and_payloads: Vec<(EventId, &str)> =
        out.dispatched.iter().map(|d| (d.id, d.payload)).collect();
    assert_eq!(
        ids_and_payloads,
        vec![(e_2, "t2"), (e_5a, "t5-a"), (e_5b, "t5-b"), (e_5c, "t5-c"),]
    );
    assert_eq!(sched.pending_len(), 1);

    let out2 = sched.advance_by(5).unwrap();
    assert_eq!(out2.current_tick, 10);
    assert_eq!(out2.dispatched.len(), 1);
    assert_eq!(out2.dispatched[0].id, e_late);
    assert_eq!(out2.dispatched[0].payload, "t10");
    assert_eq!(sched.pending_len(), 0);
}

#[test]
fn cancellation_before_dispatch_prevents_execution() {
    let mut sched = TickScheduler::new(SchedulerLimits::default()).unwrap();
    let e1 = sched.schedule_after(3, None, "keep-1").unwrap();
    let e2 = sched.schedule_after(3, None, "drop-me").unwrap();
    let e3 = sched.schedule_after(3, None, "keep-2").unwrap();

    assert!(sched.cancel(e2));
    // Cancelling the same event again or an unknown id returns false.
    assert!(!sched.cancel(e2));
    assert!(!sched.cancel(EventId(9999)));

    let out = sched.advance_to(3).unwrap();
    let payloads: Vec<&str> = out.dispatched.iter().map(|d| d.payload).collect();
    assert_eq!(payloads, vec!["keep-1", "keep-2"]);
    assert_eq!(out.dispatched[0].id, e1);
    assert_eq!(out.dispatched[1].id, e3);
    // Already dispatched event cannot be cancelled after dispatch.
    assert!(!sched.cancel(e1));
}

#[test]
fn drops_stale_events_after_control_removal_even_if_id_reused() {
    let mut sched = TickScheduler::new(SchedulerLimits::default()).unwrap();
    let c1 = ControlId(42);
    let c2 = ControlId(7);
    sched.register_control(c1).unwrap();
    sched.register_control(c2).unwrap();

    let _stale_1 = sched.schedule_after(4, Some(c1), "old-c1").unwrap();
    let live_c2 = sched.schedule_after(4, Some(c2), "live-c2").unwrap();

    // Remove c1, then re-register the same ControlId(42) and schedule a new event.
    assert!(sched.remove_control(c1));
    assert!(!sched.remove_control(c1));
    assert_eq!(
        sched.schedule_after(2, Some(c1), "nope").unwrap_err(),
        SchedulerError::UnknownControl(c1)
    );

    sched.register_control(c1).unwrap();
    let new_c1 = sched.schedule_after(4, Some(c1), "new-c1").unwrap();

    let out = sched.advance_to(4).unwrap();
    assert_eq!(out.dropped_stale, 1);
    assert_eq!(out.dispatched.len(), 2);
    assert_eq!(out.dispatched[0].id, live_c2);
    assert_eq!(out.dispatched[0].payload, "live-c2");
    assert_eq!(out.dispatched[1].id, new_c1);
    assert_eq!(out.dispatched[1].payload, "new-c1");
}

#[test]
fn enforces_queue_exhaustion_and_control_limits() {
    assert_eq!(
        TickScheduler::<&str>::new(SchedulerLimits {
            max_queue_len: 0,
            max_dispatch_per_step: 4,
        })
        .unwrap_err(),
        SchedulerError::InvalidLimits
    );
    assert_eq!(
        TickScheduler::<&str>::new(SchedulerLimits {
            max_queue_len: MAX_QUEUED_EVENTS + 1,
            max_dispatch_per_step: 4,
        })
        .unwrap_err(),
        SchedulerError::InvalidLimits
    );
    assert_eq!(
        TickScheduler::<&str>::new(SchedulerLimits {
            max_queue_len: 4,
            max_dispatch_per_step: MAX_DISPATCH_PER_STEP + 1,
        })
        .unwrap_err(),
        SchedulerError::InvalidLimits
    );

    let mut sched = TickScheduler::new(SchedulerLimits {
        max_queue_len: 2,
        max_dispatch_per_step: 2,
    })
    .unwrap();
    sched.schedule_after(1, None, "a").unwrap();
    sched.schedule_after(1, None, "b").unwrap();
    assert_eq!(
        sched.schedule_after(1, None, "c").unwrap_err(),
        SchedulerError::QueueExhausted { capacity: 2 }
    );
    assert_eq!(sched.pending_len(), 2);

    // Control registration bounds and duplicate rejection.
    let mut many = TickScheduler::<()>::new(SchedulerLimits::default()).unwrap();
    for i in 0..MAX_CONTROLS {
        many.register_control(ControlId(i as u32)).unwrap();
    }
    assert_eq!(
        many.register_control(ControlId(0)).unwrap_err(),
        SchedulerError::DuplicateControl(ControlId(0))
    );
    assert_eq!(
        many.register_control(ControlId(999)).unwrap_err(),
        SchedulerError::TooManyControls
    );
    assert_eq!(many.control_count(), MAX_CONTROLS);
}

#[test]
fn detects_tick_overflow_and_backward_ticks() {
    let mut sched = TickScheduler::new(SchedulerLimits::default()).unwrap();
    sched.advance_to(u64::MAX - 5).unwrap();

    assert_eq!(
        sched.schedule_after(6, None, "overflow").unwrap_err(),
        SchedulerError::TickOverflow
    );
    assert_eq!(
        sched.advance_by(6).unwrap_err(),
        SchedulerError::TickOverflow
    );
    assert_eq!(sched.current_tick(), u64::MAX - 5);

    assert_eq!(
        sched.advance_to(u64::MAX - 6).unwrap_err(),
        SchedulerError::BackwardTick {
            current: u64::MAX - 5,
            target: u64::MAX - 6,
        }
    );
    assert_eq!(
        sched.schedule_at(u64::MAX - 6, None, "past").unwrap_err(),
        SchedulerError::BackwardTick {
            current: u64::MAX - 5,
            target: u64::MAX - 6,
        }
    );

    // Exact u64::MAX boundary succeeds.
    let id = sched.schedule_after(5, None, "max-tick").unwrap();
    let out = sched.advance_by(5).unwrap();
    assert_eq!(out.current_tick, u64::MAX);
    assert_eq!(out.dispatched[0].id, id);
}

#[test]
fn preserves_atomicity_on_batch_and_dispatch_failures() {
    let mut sched = TickScheduler::new(SchedulerLimits {
        max_queue_len: 4,
        max_dispatch_per_step: 2,
    })
    .unwrap();
    let c1 = ControlId(1);
    sched.register_control(c1).unwrap();

    // Pre-existing event at tick 1.
    let existing = sched.schedule_after(1, Some(c1), "existing").unwrap();

    // Batch with an unknown control fails atomically without adding the valid first item.
    assert_eq!(
        sched
            .schedule_batch([
                (1, Some(c1), "batch-ok"),
                (1, Some(ControlId(999)), "batch-bad"),
            ])
            .unwrap_err(),
        SchedulerError::UnknownControl(ControlId(999))
    );
    assert_eq!(sched.pending_len(), 1);

    // Batch exceeding remaining capacity fails atomically.
    assert_eq!(
        sched
            .schedule_batch([
                (1, None, "1"),
                (1, None, "2"),
                (1, None, "3"),
                (1, None, "4"),
            ])
            .unwrap_err(),
        SchedulerError::QueueExhausted { capacity: 4 }
    );
    assert_eq!(sched.pending_len(), 1);

    // Valid batch of 2 succeeds, bringing due events at tick 1 to 3 (> max_dispatch_per_step = 2).
    let ids = sched
        .schedule_batch([(1, Some(c1), "b1"), (1, Some(c1), "b2")])
        .unwrap();
    assert_eq!(ids.len(), 2);
    assert_eq!(sched.pending_len(), 3);

    // Advancing to tick 1 fails atomically without advancing clock or draining any events.
    assert_eq!(
        sched.advance_to(1).unwrap_err(),
        SchedulerError::DispatchBudgetExceeded { due: 3, limit: 2 }
    );
    assert_eq!(sched.current_tick(), 0);
    assert_eq!(sched.pending_len(), 3);

    // Cancelling one event brings due count within budget and dispatch succeeds cleanly.
    assert!(sched.cancel(ids[0]));
    let out = sched.advance_to(1).unwrap();
    assert_eq!(out.current_tick, 1);
    assert_eq!(out.dispatched.len(), 2);
    assert_eq!(out.dispatched[0].id, existing);
    assert_eq!(out.dispatched[1].id, ids[1]);
}
