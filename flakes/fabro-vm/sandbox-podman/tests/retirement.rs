//! Retirement lifecycle: the exclusive store lock, the one transition every
//! stop and expiry reason routes through, bounded removal attempts with
//! quarantine, and startup reconciliation.
//!
//! The removal callable is the only Podman-shaped thing here. A fake closure
//! records the exact ids it was asked to remove and how often, so these tests
//! prove which container cleanup may select, that one retirement means one
//! removal, and how much capacity an unconfirmed attempt keeps.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;

use sandbox_podman::session::{
    CLEANUP_ATTEMPTS, Limits, LockError, Millis, NewSession, RECLAIMED_HISTORY, Removal,
    RemovalError, RetireReason, Retirement, SessionError, Sessions, StoreContainer, StoreLock,
};
use sandbox_podman::wire::SandboxErrorCode;

/// An arbitrary start point on the injected clock; no test sleeps.
const T0: Millis = 1_000;

fn spec() -> NewSession {
    NewSession {
        image: "python".into(),
        name: None,
        env: Vec::new(),
        idle_timeout: None,
    }
}

/// Reserve and activate one session, the two calls `create` makes.
fn active(sessions: &Sessions, podman_id: &str) -> String {
    let reservation = sessions.reserve(T0, spec()).expect("capacity");
    let handle = reservation.handle().to_string();
    reservation.activate(podman_id).expect("activated");
    handle
}

fn refused<T>(result: Result<T, SessionError>) -> SandboxErrorCode {
    result.err().expect("the call should be refused").code
}

/// A lock path unique per test, removed by the test that made it.
fn lock_path(label: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "sandbox-podman-{label}-{}.lock",
        std::process::id()
    ))
}

fn leftover(id: &str, instance: &str) -> StoreContainer {
    StoreContainer {
        id: id.into(),
        name: format!("sandbox-podman-{instance}-sbx-0000000000000001"),
        instance: instance.into(),
    }
}

#[test]
fn the_store_lock_is_exclusive_per_path_and_released_on_drop() {
    let (first, second) = (lock_path("first"), lock_path("second"));

    let held = StoreLock::acquire(&first, "store-a").expect("the store is free");
    assert_eq!(held.instance(), "store-a");
    assert!(
        matches!(StoreLock::acquire(&first, "store-a"), Err(LockError::Busy)),
        "a second claim on the same store must fail instead of waiting"
    );
    let other = StoreLock::acquire(&second, "store-b").expect("a different store");
    assert_eq!(other.instance(), "store-b");

    drop(held);
    let reclaimed = StoreLock::acquire(&first, "store-a").expect("the lock was released");
    drop(reclaimed);
    drop(other);
    for path in [first, second] {
        let _ = std::fs::remove_file(path);
    }
}

#[test]
fn every_retirement_reason_reclaims_through_the_same_transition() {
    let sessions = Sessions::new(Limits::DEFAULT);
    let calls = Cell::new(0usize);
    let mut remove = |_: &str| {
        calls.set(calls.get() + 1);
        Ok::<Removal, RemovalError>(Removal::Confirmed)
    };

    let reasons = [
        RetireReason::Stop,
        RetireReason::IdleExpiry,
        RetireReason::LifetimeExpiry,
        RetireReason::FailedCreation,
    ];
    for reason in reasons {
        let handle = active(&sessions, &format!("podman-{}", reason.stage()));
        // The reason is honest: an expiry reason really is due on that clock.
        if reason == RetireReason::IdleExpiry {
            assert!(
                sessions
                    .idle_expired(T0 + Limits::DEFAULT.idle_timeout, &handle)
                    .expect("known handle")
            );
        }
        if reason == RetireReason::LifetimeExpiry {
            assert!(
                sessions
                    .lifetime_expired(T0 + Limits::DEFAULT.lifetime, &handle)
                    .expect("known handle")
            );
        }

        let before = calls.get();
        assert_eq!(
            sessions
                .retire(&handle, reason, &mut remove)
                .expect("known handle"),
            Retirement::Reclaimed,
            "{reason:?} must end in a confirmed reclamation"
        );
        assert_eq!(
            calls.get(),
            before + 1,
            "one retirement is one removal, never one per reason"
        );
    }

    // A reservation whose container was never created is already absent, so it
    // reclaims through the same transition without a driver call.
    let before = calls.get();
    let reservation = sessions.reserve(T0, spec()).expect("capacity");
    let never_created = reservation.handle().to_string();
    assert_eq!(
        sessions
            .retire(&never_created, RetireReason::FailedCreation, &mut remove)
            .expect("known handle"),
        Retirement::Reclaimed
    );
    assert_eq!(calls.get(), before, "nothing was created, nothing to remove");
    drop(reservation);
}

#[test]
fn an_unconfirmed_removal_quarantines_and_closes_admission() {
    let sessions = Sessions::new(Limits::DEFAULT);
    let failed = active(&sessions, "podman-1");
    let present = active(&sessions, "podman-2");
    let retired = active(&sessions, "podman-3");
    let live = active(&sessions, "podman-4");
    let calls = Cell::new(0usize);
    let mut remove = |_: &str| {
        calls.set(calls.get() + 1);
        Err(RemovalError)
    };

    assert_eq!(
        sessions
            .retire(&failed, RetireReason::Stop, &mut remove)
            .expect("known handle"),
        Retirement::Quarantined
    );
    assert_eq!(
        calls.get(),
        CLEANUP_ATTEMPTS,
        "attempts are bounded, not retried forever"
    );

    let summary = sessions
        .list(T0)
        .into_iter()
        .find(|summary| summary.sandbox_id == failed)
        .expect("the quarantined record is still listed");
    assert!(summary.stopped);
    assert_eq!(summary.exec_slots_free, 0);

    let refusal = sessions
        .reserve(T0, spec())
        .err()
        .expect("admission is closed while cleanup is unconfirmed");
    assert_eq!(refusal.code, SandboxErrorCode::S300);
    assert!(
        refusal.message.contains(RetireReason::Stop.stage()),
        "the refusal names the failing stage, not the caller's request: {}",
        refusal.message
    );

    // A container that is still there is the same unknown status as a failed
    // attempt: the record keeps its capacity either way.
    let mut present_remove = |_: &str| {
        calls.set(calls.get() + 1);
        Ok::<Removal, RemovalError>(Removal::Unconfirmed)
    };
    assert_eq!(
        sessions
            .retire(&present, RetireReason::IdleExpiry, &mut present_remove)
            .expect("known handle"),
        Retirement::Quarantined
    );

    // A retired handle keeps its own answer, `S004`, even while the store-wide
    // admission gate is shut; only a live session reports the closed store.
    let mut confirming = |_: &str| Ok::<Removal, RemovalError>(Removal::Confirmed);
    assert_eq!(
        sessions
            .retire(&retired, RetireReason::FailedCreation, &mut confirming)
            .expect("known handle"),
        Retirement::Reclaimed
    );
    for handle in [&retired, &failed, &present] {
        assert_eq!(
            refused(sessions.begin_operation(handle)),
            SandboxErrorCode::S004,
            "{handle} is a retired handle"
        );
    }
    assert_eq!(
        refused(sessions.begin_operation(&live)),
        SandboxErrorCode::S300,
        "a live session is refused because cleanup is unconfirmed"
    );
}

#[test]
fn a_quarantined_record_returns_its_capacity_only_once_absence_is_confirmed() {
    let sessions = Sessions::new(Limits {
        sessions: 1,
        ..Limits::DEFAULT
    });
    let handle = active(&sessions, "podman-1");
    let calls = Cell::new(0usize);
    let mut remove = |_: &str| {
        calls.set(calls.get() + 1);
        if calls.get() <= CLEANUP_ATTEMPTS {
            Ok(Removal::Unconfirmed)
        } else {
            Ok(Removal::Confirmed)
        }
    };

    assert_eq!(
        sessions
            .retire(&handle, RetireReason::FailedCreation, &mut remove)
            .expect("known handle"),
        Retirement::Quarantined
    );
    assert_eq!(
        refused(sessions.reserve(T0, spec())),
        SandboxErrorCode::S300,
        "an unconfirmed record keeps its container and closes admission"
    );

    // A later reconciliation or expiry tick retries the same record.
    assert_eq!(
        sessions
            .retire(&handle, RetireReason::Restart, &mut remove)
            .expect("known handle"),
        Retirement::Reclaimed
    );
    assert_eq!(calls.get(), CLEANUP_ATTEMPTS + 1, "the retry removed once");
    drop(
        sessions
            .reserve(T0, spec())
            .expect("capacity and admission returned"),
    );
}

#[test]
fn stop_requires_confirmed_reclamation_only_when_the_caller_waits() {
    let sessions = Sessions::new(Limits::DEFAULT);
    let waiting = active(&sessions, "podman-wait");
    let acknowledging = active(&sessions, "podman-ack");
    let mut remove = |_: &str| Ok::<Removal, RemovalError>(Removal::Unconfirmed);

    assert_eq!(
        refused(sessions.stop(&waiting, true, &mut remove)),
        SandboxErrorCode::S300,
        "wait:true must not claim a reclamation it could not confirm"
    );
    assert_eq!(
        sessions
            .stop(&acknowledging, false, &mut remove)
            .expect("wait:false acknowledges an unconfirmed retirement"),
        Retirement::Quarantined,
        "the acknowledgment is not a reclamation claim"
    );

    // The retry confirms absence, and the remembered handle reports stopped.
    let calls = Cell::new(0usize);
    let mut confirm = |_: &str| {
        calls.set(calls.get() + 1);
        Ok::<Removal, RemovalError>(Removal::Confirmed)
    };
    for _ in 0..2 {
        assert_eq!(
            sessions
                .stop(&waiting, true, &mut confirm)
                .expect("cleanup confirmed"),
            Retirement::Reclaimed
        );
    }
    assert_eq!(
        calls.get(),
        1,
        "a remembered reclaimed handle is answered from memory, not removed twice"
    );
    assert_eq!(
        refused(sessions.stop("sbx-unknown", false, &mut confirm)),
        SandboxErrorCode::S002,
        "a handle this instance never issued is unknown"
    );
}

#[test]
fn reconciliation_selects_only_owned_leftovers_and_keeps_unknown_status_closed() {
    let path = lock_path("reconcile");
    let store = StoreLock::acquire(&path, "store-a").expect("the store is free");
    let sessions = Sessions::new(Limits {
        sessions: 1,
        ..Limits::DEFAULT
    });

    let found = [
        leftover("owned", "store-a"),
        // An unrelated container in the same store: right instance, not our name.
        StoreContainer {
            id: "sentinel".into(),
            name: "fabro-unrelated".into(),
            instance: "store-a".into(),
        },
        // Our name pattern, but another instance's store.
        leftover("foreign", "store-b"),
    ];
    let seen = RefCell::new(Vec::new());
    let mut remove = |id: &str| {
        seen.borrow_mut().push(id.to_string());
        Ok::<Removal, RemovalError>(Removal::Confirmed)
    };
    let reclaimed = sessions.reconcile(&store, T0, &found, &mut remove);
    assert_eq!(reclaimed.len(), 1);
    assert_eq!(reclaimed[0].1, Retirement::Reclaimed);
    assert_eq!(
        seen.borrow().as_slice(),
        ["owned"],
        "cleanup may only select the exact ids this store owns"
    );
    // The leftover held the only container slot: admission only opens because
    // reconciliation reclaimed it first.
    drop(sessions.reserve(T0, spec()).expect("capacity reclaimed"));

    // A leftover whose cleanup cannot be confirmed keeps admission closed, and
    // its returned handle is the way back: retiring it later retries the same
    // container instead of adopting a second record for it.
    let mut failing = |_: &str| Err(RemovalError);
    let quarantined = sessions.reconcile(&store, T0, &[leftover("leftover", "store-a")], &mut failing);
    assert_eq!(quarantined.len(), 1);
    let (leftover_handle, retirement) = &quarantined[0];
    assert_eq!(*retirement, Retirement::Quarantined);
    assert!(
        sessions
            .reconcile(&store, T0, &[leftover("leftover", "store-a")], &mut failing)
            .is_empty(),
        "an already-tracked container must not be adopted twice"
    );
    assert_eq!(
        refused(sessions.reserve(T0, spec())),
        SandboxErrorCode::S300,
        "an unknown leftover status keeps new work out"
    );

    let mut confirming = |_: &str| Ok::<Removal, RemovalError>(Removal::Confirmed);
    assert_eq!(
        sessions
            .retire(leftover_handle, RetireReason::Restart, &mut confirming)
            .expect("the leftover handle is addressable"),
        Retirement::Reclaimed
    );
    drop(sessions.reserve(T0, spec()).expect("capacity returned"));

    drop(store);
    let _ = std::fs::remove_file(path);
}

#[test]
fn a_concurrent_retirement_removes_once_and_the_loser_is_refused() {
    let sessions = Sessions::new(Limits::DEFAULT);
    let handle = active(&sessions, "podman-1");
    let calls = AtomicUsize::new(0);
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();

    std::thread::scope(|scope| {
        let winner = {
            let (sessions, handle, calls) = (&sessions, &handle, &calls);
            let entered_tx = entered_tx.clone();
            scope.spawn(move || {
                let mut remove = |_: &str| {
                    calls.fetch_add(1, Ordering::SeqCst);
                    entered_tx.send(()).expect("signalled the attempt");
                    release_rx.recv().expect("released by the test");
                    Ok::<Removal, RemovalError>(Removal::Confirmed)
                };
                sessions.retire(handle, RetireReason::Stop, &mut remove)
            })
        };

        entered_rx.recv().expect("the removal attempt started");
        // The handle is already invalid while the attempt is in flight: no
        // caller can start or keep work on a session being removed.
        assert_eq!(
            refused(sessions.begin_operation(&handle)),
            SandboxErrorCode::S004
        );

        let loser_calls = Cell::new(0usize);
        let mut loser_remove = |_: &str| {
            loser_calls.set(loser_calls.get() + 1);
            Ok::<Removal, RemovalError>(Removal::Confirmed)
        };
        assert_eq!(
            sessions
                .retire(&handle, RetireReason::Stop, &mut loser_remove)
                .expect("known handle"),
            Retirement::InProgress,
            "the loser observes the in-flight retirement instead of removing"
        );
        assert_eq!(
            refused(sessions.stop(&handle, true, &mut loser_remove)),
            SandboxErrorCode::S300,
            "an in-flight cleanup is not a confirmed reclamation"
        );
        assert_eq!(loser_calls.get(), 0, "the loser must not remove anything");

        release_tx.send(()).expect("released the attempt");
        assert_eq!(
            winner.join().expect("the attempt finished").expect("known"),
            Retirement::Reclaimed
        );
    });

    assert_eq!(calls.load(Ordering::SeqCst), 1, "one removal per handle");
}

#[test]
fn a_reclaimed_handle_is_forgotten_beyond_the_cache_bound() {
    let sessions = Sessions::new(Limits {
        sessions: 1,
        ..Limits::DEFAULT
    });
    let mut remove = |_: &str| Ok::<Removal, RemovalError>(Removal::Confirmed);

    let mut handles = Vec::new();
    for index in 0..=RECLAIMED_HISTORY {
        let handle = active(&sessions, &format!("podman-{index}"));
        sessions
            .retire(&handle, RetireReason::Stop, &mut remove)
            .expect("known handle");
        handles.push(handle);
    }

    assert_eq!(
        refused(sessions.stop(&handles[0], true, &mut remove)),
        SandboxErrorCode::S002,
        "the bounded cache forgets the oldest reclaimed handle"
    );
    assert_eq!(
        sessions
            .stop(handles.last().expect("a retirement"), true, &mut remove)
            .expect("still remembered"),
        Retirement::Reclaimed
    );
}

#[test]
fn a_retiring_session_keeps_its_permit_until_the_operation_drains() {
    let sessions = Sessions::new(Limits {
        operations: 1,
        ..Limits::DEFAULT
    });
    let retiring = active(&sessions, "podman-retiring");
    let next = active(&sessions, "podman-next");
    let operation = sessions.begin_operation(&retiring).expect("the only permit");
    let mut remove = |_: &str| Ok::<Removal, RemovalError>(Removal::Confirmed);

    // Requirement 3.5 retires a session while its operation is still draining.
    assert_eq!(
        sessions
            .retire(&retiring, RetireReason::LifetimeExpiry, &mut remove)
            .expect("known handle"),
        Retirement::Reclaimed
    );
    assert_eq!(
        refused(sessions.begin_operation(&next)),
        SandboxErrorCode::S400,
        "a draining operation still holds the permit it was admitted with"
    );

    operation.finish(T0 + 1);
    drop(sessions.begin_operation(&next).expect("the permit returned"));
}

#[test]
fn expiry_sweeps_idle_and_lifetime_deadlines_through_retirement() {
    let sessions = Sessions::new(Limits::DEFAULT);
    let idle = active(&sessions, "podman-idle");
    let busy = active(&sessions, "podman-busy");
    let operation = sessions.begin_operation(&busy).expect("a permit");
    // Longer than the default idle window, so the idle tick leaves it alone.
    let reservation = sessions
        .reserve(
            T0,
            NewSession {
                idle_timeout: Some(Limits::DEFAULT.idle_max),
                ..spec()
            },
        )
        .expect("capacity");
    let lifetime = reservation.handle().to_string();
    reservation.activate("podman-lifetime").expect("activated");
    let mut remove = |_: &str| Ok::<Removal, RemovalError>(Removal::Confirmed);

    assert!(
        sessions
            .expire(T0 + Limits::DEFAULT.idle_timeout - 1, &mut remove)
            .is_empty(),
        "nothing is due before the idle window closes"
    );

    let swept = |swept: &[(String, Retirement)]| -> Vec<String> {
        swept.iter().map(|(handle, _)| handle.clone()).collect()
    };
    assert_eq!(
        swept(&sessions.expire(T0 + Limits::DEFAULT.idle_timeout, &mut remove)),
        [idle.clone()],
        "an idle session is reclaimed; neither the busy nor the long-idle one is"
    );
    assert_eq!(
        refused(sessions.begin_operation(&idle)),
        SandboxErrorCode::S004
    );

    assert_eq!(
        swept(&sessions.expire(T0 + Limits::DEFAULT.lifetime, &mut remove)),
        [busy, lifetime],
        "the absolute lifetime applies even while an operation is in flight"
    );
    operation.finish(T0 + Limits::DEFAULT.lifetime);
}
