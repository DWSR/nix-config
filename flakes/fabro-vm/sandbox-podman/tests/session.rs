//! Session registry behaviour: owned identity, before-start and before-use
//! admission, injected deadlines, and the contract `list` projection. Nothing
//! here touches Podman, so these are the state guarantees the driver and the
//! adapter depend on: a refusal happens before any work is started, and an
//! admitted operation always has its capacity accounted for.

use sandbox_podman::session::{
    Limits, Millis, NewSession, Removal, RemovalError, RetireReason, SessionError, Sessions,
};
use sandbox_podman::wire::{SandboxErrorCode, SandboxSummary};

/// An arbitrary start point on the injected clock; no test sleeps.
const T0: Millis = 1_000;

fn spec(image: &str) -> NewSession {
    NewSession {
        image: image.into(),
        name: None,
        env: Vec::new(),
        idle_timeout: None,
    }
}

/// Reserve and activate one session, the two calls `create` makes.
fn active(sessions: &Sessions, request: NewSession, podman_id: &str) -> String {
    let reservation = sessions.reserve(T0, request).expect("capacity");
    let handle = reservation.handle().to_string();
    reservation.activate(podman_id).expect("activated");
    handle
}

fn refused<T>(result: Result<T, SessionError>) -> SandboxErrorCode {
    result.err().expect("admission should be refused").code
}

/// Retire a session through the shared transition, with a driver that confirms
/// absence — the shape `stop` and every expiry take.
fn retire(sessions: &Sessions, handle: &str) {
    let mut remove = |_: &str| Ok::<Removal, RemovalError>(Removal::Confirmed);
    sessions
        .retire(handle, RetireReason::Stop, &mut remove)
        .expect("retired");
}

fn summary_of(sessions: &Sessions, now: Millis, handle: &str) -> SandboxSummary {
    sessions
        .list(now)
        .into_iter()
        .find(|summary| summary.sandbox_id == handle)
        .expect("listed")
}

#[test]
fn every_session_gets_a_distinct_handle_paired_with_its_own_container() {
    let sessions = Sessions::new(Limits::DEFAULT);
    let mut handles = Vec::new();
    for index in 0..4 {
        let podman_id = format!("podman{index:02}");
        let handle = active(&sessions, spec("python"), &podman_id);
        assert_ne!(handle, podman_id, "the handle must not be the container id");
        assert_eq!(
            sessions.podman_id(&handle).unwrap().as_deref(),
            Some(podman_id.as_str()),
            "a handle names exactly one owned container"
        );
        handles.push(handle);
    }

    let distinct: std::collections::BTreeSet<&String> = handles.iter().collect();
    assert_eq!(distinct.len(), handles.len(), "handles are never reused");
}

#[test]
fn one_operation_per_session_and_the_slot_frees_when_it_ends() {
    let sessions = Sessions::new(Limits::DEFAULT);
    let handle = active(&sessions, spec("python"), "podman-1");
    assert_eq!(summary_of(&sessions, T0, &handle).exec_slots_free, 1);

    let operation = sessions.begin_operation(&handle).expect("free slot");
    let in_flight = summary_of(&sessions, T0, &handle);
    assert_eq!(in_flight.exec_slots_free, 0);
    assert_eq!(in_flight.exec_in_flight, 1);
    assert!(in_flight.exec_in_progress);

    assert_eq!(
        refused(sessions.begin_operation(&handle)),
        SandboxErrorCode::S003,
        "the session's single slot is already taken"
    );

    operation.finish(T0 + 500);
    let idle = summary_of(&sessions, T0 + 500, &handle);
    assert_eq!(idle.exec_slots_free, 1);
    assert_eq!(idle.exec_in_flight, 0);
    assert!(!idle.exec_in_progress);
}

#[test]
fn a_dropped_operation_guard_releases_the_slot_and_the_permit() {
    let sessions = Sessions::new(Limits {
        operations: 1,
        ..Limits::DEFAULT
    });
    let first = active(&sessions, spec("python"), "podman-a");
    let second = active(&sessions, spec("python"), "podman-b");

    drop(sessions.begin_operation(&first).expect("the only permit"));

    let released = summary_of(&sessions, T0, &first);
    assert_eq!(released.exec_slots_free, 1);
    assert_eq!(released.exec_in_flight, 0);
    // The permit is the proof: with one permit in total, another session can
    // only be admitted if the drop refunded it.
    drop(sessions.begin_operation(&second).expect("permit refunded"));
}

#[test]
fn the_permit_budget_refuses_an_extra_operation_across_sessions_and_recovers() {
    let sessions = Sessions::new(Limits {
        operations: 1,
        ..Limits::DEFAULT
    });
    let first = active(&sessions, spec("python"), "podman-a");
    let second = active(&sessions, spec("python"), "podman-b");

    let operation = sessions.begin_operation(&first).expect("the only permit");
    assert_eq!(
        refused(sessions.begin_operation(&second)),
        SandboxErrorCode::S400,
        "a different session still competes for the shared permit"
    );
    assert_eq!(
        refused(sessions.begin_operation(&first)),
        SandboxErrorCode::S003,
        "a busy slot is not a budget refusal"
    );

    operation.finish(T0 + 250);
    drop(sessions.begin_operation(&second).expect("permit returned"));
}

#[test]
fn the_container_budget_refuses_an_extra_reservation_before_anything_starts() {
    let sessions = Sessions::new(Limits::DEFAULT);
    let mut held = Vec::new();
    for _ in 0..Limits::DEFAULT.sessions {
        held.push(sessions.reserve(T0, spec("python")).expect("capacity"));
    }
    // A reservation that has not started still holds a container.
    assert_eq!(sessions.list(T0).len(), Limits::DEFAULT.sessions);

    assert_eq!(
        refused(sessions.reserve(T0, spec("python"))),
        SandboxErrorCode::S400
    );
    assert_eq!(
        sessions.list(T0).len(),
        Limits::DEFAULT.sessions,
        "a refused reservation starts nothing and claims nothing"
    );

    held.pop();
    drop(sessions.reserve(T0, spec("python")).expect("capacity returned"));
}

#[test]
fn an_unknown_handle_is_s002_and_a_retired_one_is_s004() {
    let sessions = Sessions::new(Limits::DEFAULT);
    assert_eq!(
        refused(sessions.begin_operation("sbx-unknown")),
        SandboxErrorCode::S002
    );
    assert_eq!(
        refused(sessions.idle_expired(T0, "sbx-unknown")),
        SandboxErrorCode::S002
    );

    // A reservation nobody could hold yet is not in circulation.
    let pending = sessions.reserve(T0, spec("python")).expect("capacity");
    assert_eq!(
        refused(sessions.begin_operation(pending.handle())),
        SandboxErrorCode::S002
    );
    drop(pending);

    let handle = active(&sessions, spec("python"), "podman-1");
    retire(&sessions, &handle);
    assert_eq!(
        refused(sessions.begin_operation(&handle)),
        SandboxErrorCode::S004,
        "a retired handle is known, so it is never reported as unknown"
    );
    assert_eq!(
        refused(sessions.begin_operation("sbx-unknown")),
        SandboxErrorCode::S002
    );
    assert!(summary_of(&sessions, T0, &handle).stopped);
}

#[test]
fn idle_and_absolute_deadlines_are_queries_over_injected_time() {
    let sessions = Sessions::new(Limits::DEFAULT);
    let short = NewSession {
        idle_timeout: Some(30_000),
        ..spec("python")
    };
    let handle = active(&sessions, short, "podman-short");

    assert!(!sessions.idle_expired(T0 + 29_999, &handle).unwrap());
    assert!(sessions.idle_expired(T0 + 30_000, &handle).unwrap());

    // An omitted request takes the operator default.
    let defaulted = active(&sessions, spec("python"), "podman-default");
    assert!(!sessions
        .idle_expired(T0 + Limits::DEFAULT.idle_timeout - 1, &defaulted)
        .unwrap());
    assert!(sessions
        .idle_expired(T0 + Limits::DEFAULT.idle_timeout, &defaulted)
        .unwrap());

    // An operation in flight suspends the idle window; the absolute lifetime
    // still runs out during the call.
    let operation = sessions.begin_operation(&handle).expect("free slot");
    assert!(!sessions.idle_expired(T0 + 30_001, &handle).unwrap());
    assert!(!sessions.lifetime_expired(T0 + 599_999, &handle).unwrap());
    assert!(sessions.lifetime_expired(T0 + 600_000, &handle).unwrap());

    // The window restarts at the end of the last operation.
    operation.finish(T0 + 590_000);
    assert!(!sessions.idle_expired(T0 + 619_999, &handle).unwrap());
    assert!(sessions.idle_expired(T0 + 620_000, &handle).unwrap());
}

#[test]
fn list_reports_the_contract_fields_of_the_sessions_this_instance_owns() {
    let sessions = Sessions::new(Limits::DEFAULT);
    let named = NewSession {
        name: Some("build".into()),
        ..spec("python")
    };
    let named = active(&sessions, named, "podman-named");
    let plain = active(&sessions, spec("shell"), "podman-plain");
    let stopped = active(&sessions, spec("shell"), "podman-stopped");
    retire(&sessions, &stopped);

    let now = T0 + 4_500;
    let summary = summary_of(&sessions, now, &named);
    assert_eq!(summary.name.as_deref(), Some("build"));
    assert_eq!(summary.image, "python");
    assert_eq!(summary.age_secs, 4);
    assert!(!summary.stopped);
    assert_eq!(summary.exec_slots_free, 1);

    let plain_summary = summary_of(&sessions, now, &plain);
    assert_eq!(plain_summary.name, None);
    assert_eq!(plain_summary.image, "shell");

    let stopped_summary = summary_of(&sessions, now, &stopped);
    assert!(stopped_summary.stopped);
    assert_eq!(stopped_summary.exec_slots_free, 0);
    assert_eq!(
        refused(sessions.begin_operation(&stopped)),
        SandboxErrorCode::S004
    );

    assert_eq!(
        sessions.list(now).len(),
        3,
        "only this instance's sessions are listed"
    );
}

#[test]
fn two_sessions_share_no_handle_slot_environment_or_container() {
    let sessions = Sessions::new(Limits::DEFAULT);
    let first = NewSession {
        env: vec!["A=1".into()],
        ..spec("python")
    };
    let second = NewSession {
        env: vec!["B=2".into()],
        ..spec("python")
    };
    let first = active(&sessions, first, "podman-first");
    let second = active(&sessions, second, "podman-second");

    assert_ne!(first, second);
    assert_ne!(
        sessions.podman_id(&first).unwrap(),
        sessions.podman_id(&second).unwrap()
    );
    assert_eq!(sessions.env(&first).unwrap(), ["A=1"]);
    assert_eq!(sessions.env(&second).unwrap(), ["B=2"]);

    // An operation on one session is invisible in the other's summary.
    let operation = sessions.begin_operation(&first).expect("free slot");
    assert_eq!(summary_of(&sessions, T0, &first).exec_in_flight, 1);
    assert_eq!(summary_of(&sessions, T0, &second).exec_in_flight, 0);
    assert_eq!(summary_of(&sessions, T0, &second).exec_slots_free, 1);
    operation.finish(T0 + 100);
}
