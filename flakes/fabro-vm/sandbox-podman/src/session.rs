//! In-memory session registry and admission control.
//!
//! A session pairs an opaque handle with one exact Podman container, the image
//! key and environment it was created with, its deadlines, and its single
//! operation slot. Nothing here touches Podman: capacity, slots, and deadlines
//! are decided before any I/O, so a refused request has started nothing and an
//! admitted one has already reserved its share.
//!
//! Admission is try-only. A queue in front of four containers only hides the
//! limit, so a caller that cannot be served now gets a typed refusal instead of
//! a wait.
//!
//! Retirement is single and try-only: one transition invalidates a handle, runs
//! bounded removal attempts for the exact owned container, and either reclaims
//! the record or quarantines it against capacity with admission closed.

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::wire::{SandboxErrorCode, SandboxSummary};

/// Milliseconds on the caller's monotonic clock. Injected rather than read so
/// deadline tests are exact and each adapter call owns the clock it reports.
pub type Millis = u64;

/// Stop/force-remove attempts one retirement makes before the record is
/// quarantined. Bounded, so a stuck store cannot retry forever inside a call.
pub const CLEANUP_ATTEMPTS: usize = 2;

/// Reclaimed handles remembered so a retried `stop` answers with the stopped
/// result. Bounded: past this an old handle reads as unknown, exactly as it does
/// after a restart.
pub const RECLAIMED_HISTORY: usize = 16;

/// Owned container names are `sandbox-podman-<instance>-<suffix>`, and the
/// driver assigns one before creating the container. Reconciliation matches
/// leftovers by this prefix together with the instance label.
pub const OWNED_NAME_PREFIX: &str = "sandbox-podman-";

/// Why a sandbox is being retired. Every reason takes the same transition; the
/// reason only names the stage a failure is reported against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetireReason {
    /// A caller's `stop`, with or without `wait`.
    Stop,
    /// The idle window closed with no operation in flight.
    IdleExpiry,
    /// The absolute container lifetime ran out, even during a call.
    LifetimeExpiry,
    /// Create, staging, or an execution transport failed.
    FailedCreation,
    /// A leftover this store owns, found during startup reconciliation.
    Restart,
}

impl RetireReason {
    /// The stage name a `S300` diagnostic may quote. Never submitted data.
    pub fn stage(self) -> &'static str {
        match self {
            Self::Stop => "stop",
            Self::IdleExpiry => "idle-expiry",
            Self::LifetimeExpiry => "lifetime-expiry",
            Self::FailedCreation => "create",
            Self::Restart => "restart",
        }
    }
}

/// What one bounded stop/force-remove attempt observed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Removal {
    /// The driver verified the container is gone.
    Confirmed,
    /// A bound expired or the driver could not prove absence.
    Unconfirmed,
}

/// The driver could not finish an attempt at all (transport, CLI, or setup
/// failure). It carries nothing: a CLI's stderr may quote submitted data, and
/// naming the failing stage is the session's job. A failed attempt is not a
/// cleanup: the record is quarantined, never reclaimed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemovalError;

/// What a retirement ended as. Only `Reclaimed` means the container is gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Retirement {
    /// Absence confirmed: the capacity is available again.
    Reclaimed,
    /// Another attempt owns this retirement right now; nothing was removed here.
    InProgress,
    /// Cleanup unconfirmed: the record keeps its container and admission stays
    /// closed until a later attempt confirms absence.
    Quarantined,
}

/// Operator limits. The disposable fixture lowers them; production uses
/// [`Limits::DEFAULT`].
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Containers this instance may own, counting a reservation that has not
    /// started and a container whose cleanup is still unconfirmed.
    pub sessions: usize,
    /// Concurrent data-handler and stream permits across all sessions.
    pub operations: usize,
    /// Idle window from the end of the last operation when a caller omits one.
    pub idle_timeout: Millis,
    /// Smallest idle window a caller may request.
    pub idle_min: Millis,
    /// Largest idle window a caller may request.
    pub idle_max: Millis,
    /// Absolute container lifetime, which conmon enforces independently.
    pub lifetime: Millis,
}

impl Limits {
    /// 4 containers, 4 permits, a 120 s idle window requestable up to 300 s, and
    /// a 600 s absolute lifetime.
    pub const DEFAULT: Self = Self {
        sessions: 4,
        operations: 4,
        idle_timeout: 120_000,
        idle_min: 1_000,
        idle_max: 300_000,
        lifetime: 600_000,
    };
}

/// What a caller asked for, resolved from `create` or `run`.
#[derive(Debug, Clone)]
pub struct NewSession {
    /// Catalog key, not an OCI reference.
    pub image: String,
    /// Display-only label.
    pub name: Option<String>,
    /// `K=V` entries workloads in this sandbox inherit.
    pub env: Vec<String>,
    /// Requested idle window, clamped to the operator's range.
    pub idle_timeout: Option<Millis>,
}

/// A refusal carrying the contract code the adapter returns: `S002` unknown
/// handle, `S003` operation already in flight, `S004` retired handle, `S400`
/// container or operation budget.
#[derive(Debug, Clone)]
pub struct SessionError {
    pub code: SandboxErrorCode,
    pub message: String,
}

impl SessionError {
    fn new(code: SandboxErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    /// An unknown handle. A pending reservation is not in circulation yet, so it
    /// reads as unknown too rather than as a second kind of refusal.
    fn unknown(handle: &str) -> Self {
        Self::new(
            SandboxErrorCode::S002,
            format!("unknown sandbox id {handle}"),
        )
    }
}

impl fmt::Display for SessionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code.as_str(), self.message)
    }
}

impl std::error::Error for SessionError {}

/// The exclusive claim on one private store, together with the instance identity
/// its containers carry. The claim lasts as long as this value: dropping it
/// releases the store for the next instance.
pub struct StoreLock {
    /// Held open only for the lock; this descriptor *is* the claim.
    _file: File,
    instance: String,
}

/// Why a store claim failed. Acquisition is try-only, so a held store fails
/// immediately instead of waiting for the other instance to finish.
#[derive(Debug)]
pub enum LockError {
    /// Another instance holds this store.
    Busy,
    /// The lock could not be opened or locked.
    Io(io::Error),
}

impl fmt::Display for LockError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Busy => write!(formatter, "the private sandbox store is held by another instance"),
            Self::Io(error) => write!(formatter, "cannot claim the private sandbox store: {error}"),
        }
    }
}

impl std::error::Error for LockError {}

impl StoreLock {
    /// Claims `path` for `instance`, or fails instead of waiting. The path is the
    /// caller's private store lock file; the instance ID is stable for that
    /// store, so reconciliation can match what a previous run left behind.
    pub fn acquire(path: impl AsRef<Path>, instance: &str) -> Result<Self, LockError> {
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path)
            .map_err(LockError::Io)?;
        match file.try_lock() {
            Ok(()) => Ok(Self {
                _file: file,
                instance: instance.to_string(),
            }),
            Err(TryLockError::WouldBlock) => Err(LockError::Busy),
            Err(TryLockError::Error(error)) => Err(LockError::Io(error)),
        }
    }

    /// The instance ID this store's containers are labelled with.
    pub fn instance(&self) -> &str {
        &self.instance
    }

    /// Whether the driver reports this container as one this store owns: the
    /// instance label must match and the pre-creation name must carry this
    /// store's prefix. Anything else is unrelated and is never selected.
    fn owns(&self, container: &StoreContainer) -> bool {
        container.instance == self.instance && container.name.starts_with(&self.owned_prefix())
    }

    fn owned_prefix(&self) -> String {
        format!("{OWNED_NAME_PREFIX}{}-", self.instance)
    }
}

/// One container the driver found in the private store, with the name and
/// labels it was given before creation. Nothing here is trusted until both the
/// instance label and the owned name match this store.
pub struct StoreContainer {
    /// Exact container ID.
    pub id: String,
    /// The owned name assigned before creation.
    pub name: String,
    /// The instance label the container carries.
    pub instance: String,
}

/// Every session this instance tracks and the permits it has handed out.
pub struct Sessions {
    limits: Limits,
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    /// Ordered by handle, and handles are zero-padded counters, so `list` follows
    /// creation order without keeping a second index.
    sessions: BTreeMap<String, Session>,
    /// Ids holding a data permit. A set, so a repeated release is a no-op instead
    /// of a double refund.
    permits: HashSet<u64>,
    next_id: u64,
}

struct Session {
    /// `None` until the container exists. Never projected onto the wire.
    podman_id: Option<String>,
    image: String,
    name: Option<String>,
    env: Vec<String>,
    created: Millis,
    idle_timeout: Millis,
    idle_deadline: Millis,
    lifetime_deadline: Millis,
    state: State,
    operation: Option<u64>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    /// Reserved capacity for a container that does not exist yet.
    Pending,
    Active,
    /// Removal is running: the handle is already invalid, so no new operation is
    /// admitted, while a draining one keeps its permit until it ends.
    Retiring,
    /// Cleanup was not confirmed. The record keeps its container against
    /// capacity and closes admission until a later attempt confirms absence.
    Quarantined(RetireReason),
    /// Absence confirmed. Keeps no capacity, only the stopped result `stop`
    /// answers from, bounded by [`RECLAIMED_HISTORY`].
    Reclaimed,
}

impl Inner {
    fn find<'a>(&'a self, handle: &str) -> Result<&'a Session, SessionError> {
        self.sessions
            .get(handle)
            .ok_or_else(|| SessionError::unknown(handle))
    }

    fn find_mut<'a>(&'a mut self, handle: &str) -> Result<&'a mut Session, SessionError> {
        self.sessions
            .get_mut(handle)
            .ok_or_else(|| SessionError::unknown(handle))
    }

    fn mint(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// Records holding a container: everything but a reclaimed one, which has
    /// confirmed absence. A quarantined record keeps its reservation.
    fn holders(&self) -> usize {
        self.sessions
            .values()
            .filter(|session| session.state != State::Reclaimed)
            .count()
    }

    /// The stage of the first record whose cleanup is unconfirmed, if any.
    fn unconfirmed(&self) -> Option<&'static str> {
        self.sessions.values().find_map(|session| match session.state {
            State::Quarantined(reason) => Some(reason.stage()),
            _ => None,
        })
    }

    /// `S300` while any cleanup is unconfirmed: the store state is unknown, so
    /// no new sandbox or operation is admitted until absence is confirmed.
    fn admission_closed(&self) -> Option<SessionError> {
        self.unconfirmed().map(|stage| {
            SessionError::new(
                SandboxErrorCode::S300,
                format!(
                    "sandbox cleanup was not confirmed in the {stage} stage; refusing new work until it is"
                ),
            )
        })
    }

    /// Keeps the reclaimed-handle cache bounded: past [`RECLAIMED_HISTORY`] the
    /// oldest stopped result is forgotten and its handle reads as unknown, as it
    /// does after a restart. Handles are zero-padded counters, so map order is
    /// retirement order.
    fn prune_reclaimed(sessions: &mut BTreeMap<String, Session>) {
        let reclaimed: Vec<String> = sessions
            .iter()
            .filter(|(_, session)| session.state == State::Reclaimed)
            .map(|(handle, _)| handle.clone())
            .collect();
        for handle in reclaimed.iter().take(reclaimed.len().saturating_sub(RECLAIMED_HISTORY)) {
            sessions.remove(handle);
        }
    }
}

impl Sessions {
    pub fn new(limits: Limits) -> Self {
        Self {
            limits,
            inner: Mutex::new(Inner::default()),
        }
    }

    /// Before-start admission: takes one container from the budget, or refuses
    /// before the caller starts anything. Turn the reservation into a session
    /// with [`Reservation::activate`] once the container exists, or drop it to
    /// return the capacity.
    pub fn reserve(
        &self,
        now: Millis,
        request: NewSession,
    ) -> Result<Reservation<'_>, SessionError> {
        let mut inner = self.lock();
        if let Some(closed) = inner.admission_closed() {
            return Err(closed);
        }
        if inner.holders() >= self.limits.sessions {
            return Err(SessionError::new(
                SandboxErrorCode::S400,
                format!(
                    "all {} sandbox slots are in use; stop a sandbox before creating another",
                    self.limits.sessions
                ),
            ));
        }
        let id = inner.mint();
        let handle = format!("sbx-{id:016x}");
        // The caller's window is clamped instead of rejected: a policy that
        // already validated it is unaffected, and a bad caller cannot widen it.
        let idle_timeout = request
            .idle_timeout
            .unwrap_or(self.limits.idle_timeout)
            .clamp(self.limits.idle_min, self.limits.idle_max);
        inner.sessions.insert(
            handle.clone(),
            Session {
                podman_id: None,
                image: request.image,
                name: request.name,
                env: request.env,
                created: now,
                idle_timeout,
                idle_deadline: now + idle_timeout,
                lifetime_deadline: now + self.limits.lifetime,
                state: State::Pending,
                operation: None,
            },
        );
        Ok(Reservation {
            sessions: self,
            handle,
            claimed: false,
        })
    }

    /// Before-use admission: takes this session's single operation slot and one
    /// global permit, or refuses. The guard releases both when it is dropped, so
    /// a caller that unwinds mid-operation cannot strand capacity.
    pub fn begin_operation(&self, handle: &str) -> Result<Operation<'_>, SessionError> {
        let mut inner = self.lock();
        let session = Inner::find(&inner, handle)?;
        let busy = session.operation.is_some();
        // The handle's own state answers first: a retired handle is `S004` even
        // while some other record's unconfirmed cleanup holds admission shut.
        match session.state {
            State::Retiring | State::Quarantined(_) | State::Reclaimed => {
                return Err(SessionError::new(
                    SandboxErrorCode::S004,
                    format!("sandbox {handle} has been retired"),
                ));
            }
            State::Pending => return Err(SessionError::unknown(handle)),
            State::Active => {}
        }
        if let Some(closed) = inner.admission_closed() {
            return Err(closed);
        }
        if busy {
            return Err(SessionError::new(
                SandboxErrorCode::S003,
                format!("sandbox {handle} is already running an operation"),
            ));
        }
        if inner.permits.len() >= self.limits.operations {
            return Err(SessionError::new(
                SandboxErrorCode::S400,
                format!(
                    "all {} data-operation permits are in use; retry when one finishes",
                    self.limits.operations
                ),
            ));
        }
        let id = inner.mint();
        inner.permits.insert(id);
        if let Some(session) = inner.sessions.get_mut(handle) {
            session.operation = Some(id);
        }
        Ok(Operation {
            sessions: self,
            handle: handle.to_string(),
            id,
            finished: false,
        })
    }

    /// The contract `list` projection: only the sessions this instance tracks,
    /// never a Podman ID. Age is whole seconds since the reservation; a sandbox
    /// that cannot take work advertises no free slot.
    pub fn list(&self, now: Millis) -> Vec<SandboxSummary> {
        let inner = self.lock();
        inner
            .sessions
            .iter()
            .map(|(handle, session)| {
                let in_flight = session.operation.is_some();
                SandboxSummary {
                    sandbox_id: handle.clone(),
                    name: session.name.clone(),
                    image: session.image.clone(),
                    age_secs: now.saturating_sub(session.created) / 1_000,
                    exec_in_progress: in_flight,
                    exec_in_flight: u32::from(in_flight),
                    exec_slots_free: u32::from(session.state == State::Active && !in_flight),
                    stopped: !matches!(session.state, State::Pending | State::Active),
                }
            })
            .collect()
    }

    /// Whether the idle window has closed. An operation in flight suspends it;
    /// the window restarts at the end of the last operation. Acting on expiry is
    /// the retirement path's job, so this is only a query.
    pub fn idle_expired(&self, now: Millis, handle: &str) -> Result<bool, SessionError> {
        let inner = self.lock();
        let session = Inner::find(&inner, handle)?;
        Ok(session.operation.is_none() && now >= session.idle_deadline)
    }

    /// Whether the absolute lifetime has run out. Unlike the idle window this
    /// applies even while an operation is in flight.
    pub fn lifetime_expired(&self, now: Millis, handle: &str) -> Result<bool, SessionError> {
        let inner = self.lock();
        let session = Inner::find(&inner, handle)?;
        Ok(now >= session.lifetime_deadline)
    }

    /// The expiry sweep: retires every session whose idle window or absolute
    /// lifetime has passed, so a deadline does not depend on a caller happening
    /// to call `stop`. Idle expiry skips a session with an operation in flight;
    /// the absolute deadline applies even then. `Retiring`, `Quarantined`, and
    /// `Reclaimed` records are left alone: the first two are already being
    /// handled, and a reclaimed one holds no container.
    pub fn expire<F>(&self, now: Millis, remove: &mut F) -> Vec<(String, Retirement)>
    where
        F: FnMut(&str) -> Result<Removal, RemovalError>,
    {
        let due: Vec<(String, RetireReason)> = {
            let inner = self.lock();
            inner
                .sessions
                .iter()
                .filter_map(|(handle, session)| match session.state {
                    State::Reclaimed | State::Retiring | State::Quarantined(_) => None,
                    State::Pending | State::Active => {
                        if now >= session.lifetime_deadline {
                            Some((handle.clone(), RetireReason::LifetimeExpiry))
                        } else if session.operation.is_none() && now >= session.idle_deadline {
                            Some((handle.clone(), RetireReason::IdleExpiry))
                        } else {
                            None
                        }
                    }
                })
                .collect()
        };
        due.into_iter()
            .map(|(handle, reason)| {
                let retirement = self
                    .retire(&handle, reason, remove)
                    .unwrap_or(Retirement::Quarantined);
                (handle, retirement)
            })
            .collect()
    }

    /// The one retirement transition. Every reason — a caller's `stop`, idle or
    /// absolute expiry, a failed create/stage/exec, a startup leftover — comes
    /// through here: invalidate the handle, take the operation slot back, run
    /// bounded removal attempts for the exact owned container, then either
    /// reclaim it (absence confirmed) or quarantine the record (unconfirmed, so
    /// it keeps its container and admission stays closed).
    pub fn retire<F>(
        &self,
        handle: &str,
        reason: RetireReason,
        remove: &mut F,
    ) -> Result<Retirement, SessionError>
    where
        F: FnMut(&str) -> Result<Removal, RemovalError>,
    {
        let owned = {
            let mut inner = self.lock();
            let session = Inner::find_mut(&mut inner, handle)?;
            match session.state {
                // Answered from memory: no second removal for a reclaimed handle,
                // and no competing removal while another attempt is in flight.
                State::Reclaimed => return Ok(Retirement::Reclaimed),
                State::Retiring => return Ok(Retirement::InProgress),
                State::Pending | State::Active | State::Quarantined(_) => {}
            }
            // Invalidate the handle before any I/O so no caller can start work on
            // a session being removed. The operation slot is *not* taken back: an
            // operation that is draining is still running, and its permit must
            // stay counted until the guard releases it, or the concurrent budget
            // would admit one more operation than the limit allows.
            session.state = State::Retiring;
            session.podman_id.clone()
        };

        // A reservation whose container was never created is already absent.
        let reclaimed = match owned {
            None => true,
            Some(podman_id) => attempts(remove, &podman_id),
        };

        let mut inner = self.lock();
        if let Some(session) = inner.sessions.get_mut(handle) {
            session.state = if reclaimed {
                State::Reclaimed
            } else {
                State::Quarantined(reason)
            };
        }
        if reclaimed {
            Inner::prune_reclaimed(&mut inner.sessions);
        }
        Ok(if reclaimed {
            Retirement::Reclaimed
        } else {
            Retirement::Quarantined
        })
    }

    /// The contract `stop` path over [`Sessions::retire`]. `wait: true` may only
    /// report success when absence was confirmed; `wait: false` acknowledges the
    /// retirement without claiming it. Reclamation runs either way, so a caller
    /// that stops waiting does not cancel it.
    pub fn stop<F>(
        &self,
        handle: &str,
        wait: bool,
        remove: &mut F,
    ) -> Result<Retirement, SessionError>
    where
        F: FnMut(&str) -> Result<Removal, RemovalError>,
    {
        let retirement = self.retire(handle, RetireReason::Stop, remove)?;
        if wait && retirement != Retirement::Reclaimed {
            return Err(SessionError::new(
                SandboxErrorCode::S300,
                format!(
                    "cleanup of sandbox {handle} was not confirmed in the {} stage; retry stop or wait for reconciliation",
                    RetireReason::Stop.stage()
                ),
            ));
        }
        Ok(retirement)
    }

    /// Startup reconciliation: reclaim the leftovers this store owns before any
    /// new work is admitted. Only a container carrying this store's instance
    /// label *and* an owned name is adopted, so an unrelated container in the
    /// same store, or another instance's container, is never selected.
    ///
    /// Each outcome carries the handle the leftover was adopted under, so a
    /// leftover whose cleanup could not be confirmed stays addressable: retiring
    /// that handle retries the same container instead of tracking a second one.
    pub fn reconcile<F>(
        &self,
        store: &StoreLock,
        now: Millis,
        found: &[StoreContainer],
        remove: &mut F,
    ) -> Vec<(String, Retirement)>
    where
        F: FnMut(&str) -> Result<Removal, RemovalError>,
    {
        found
            .iter()
            .filter(|container| store.owns(container))
            .filter_map(|container| {
                // Already tracked, so it is already addressable: adopting it
                // again would pair one container with two records.
                let handle = self.adopt(now, &container.id)?;
                // The handle was minted here a moment ago, so a lookup failure is
                // impossible; reading it as unconfirmed keeps admission shut
                // rather than admitting work beside an unknown container.
                let retirement = self
                    .retire(&handle, RetireReason::Restart, remove)
                    .unwrap_or(Retirement::Quarantined);
                Some((handle, retirement))
            })
            .collect()
    }

    /// Tracks one leftover this store owns under a fresh handle, so it retires
    /// through the same transition. Its catalog key and display name are unknown
    /// to this run and are not invented: the record is listed as stopped and is
    /// reclaimed immediately. `None` when a record already tracks this container.
    fn adopt(&self, now: Millis, podman_id: &str) -> Option<String> {
        let mut inner = self.lock();
        if inner
            .sessions
            .values()
            .any(|session| session.podman_id.as_deref() == Some(podman_id))
        {
            return None;
        }
        let id = inner.mint();
        let handle = format!("sbx-{id:016x}");
        inner.sessions.insert(
            handle.clone(),
            Session {
                podman_id: Some(podman_id.to_string()),
                image: String::new(),
                name: None,
                env: Vec::new(),
                created: now,
                idle_timeout: self.limits.idle_timeout,
                idle_deadline: now,
                lifetime_deadline: now,
                state: State::Active,
                operation: None,
            },
        );
        Some(handle)
    }

    /// The exact owned container for a handle, for the driver. No contract field
    /// ever carries a Podman ID.
    pub fn podman_id(&self, handle: &str) -> Result<Option<String>, SessionError> {
        let inner = self.lock();
        let session = Inner::find(&inner, handle)?;
        Ok(session.podman_id.clone())
    }

    /// The `K=V` entries workloads in this sandbox inherit.
    pub fn env(&self, handle: &str) -> Result<Vec<String>, SessionError> {
        let inner = self.lock();
        let session = Inner::find(&inner, handle)?;
        Ok(session.env.clone())
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        // A caller that panicked while holding the lock must not make the
        // registry permanently unusable.
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn activate(&self, handle: &str, podman_id: &str) -> Result<(), SessionError> {
        let mut inner = self.lock();
        let session = Inner::find_mut(&mut inner, handle)?;
        if session.state != State::Pending {
            return Err(SessionError::unknown(handle));
        }
        session.podman_id = Some(podman_id.to_string());
        session.state = State::Active;
        Ok(())
    }

    fn release_reservation(&self, handle: &str) {
        let mut inner = self.lock();
        if inner
            .sessions
            .get(handle)
            .is_some_and(|session| session.state == State::Pending)
        {
            inner.sessions.remove(handle);
        }
    }

    fn release_operation(&self, handle: &str, id: u64, now: Option<Millis>) {
        let mut inner = self.lock();
        inner.permits.remove(&id);
        match inner.sessions.get_mut(handle) {
            Some(session) if session.operation == Some(id) => {
                session.operation = None;
                if let Some(now) = now {
                    session.idle_deadline = now + session.idle_timeout;
                }
            }
            // The record is gone or its slot was reassigned: the permit is the
            // only thing this release still owns.
            _ => {}
        }
    }
}

/// Runs at most [`CLEANUP_ATTEMPTS`] bounded stop/force-remove attempts for one
/// exact owned id and reports whether one of them confirmed absence. A transport
/// failure and a container that is still there are both unconfirmed.
fn attempts<F>(remove: &mut F, podman_id: &str) -> bool
where
    F: FnMut(&str) -> Result<Removal, RemovalError>,
{
    (0..CLEANUP_ATTEMPTS).any(|_| matches!(remove(podman_id), Ok(Removal::Confirmed)))
}

/// Capacity held for a container that does not exist yet.
pub struct Reservation<'a> {
    sessions: &'a Sessions,
    handle: String,
    claimed: bool,
}

impl Reservation<'_> {
    pub fn handle(&self) -> &str {
        &self.handle
    }

    /// Claims the pending entry for the container that now exists.
    pub fn activate(mut self, podman_id: &str) -> Result<(), SessionError> {
        self.sessions.activate(&self.handle, podman_id)?;
        self.claimed = true;
        Ok(())
    }
}

impl Drop for Reservation<'_> {
    /// A reservation dropped without activation returns its capacity: the caller
    /// may not have started a container, and one whose cleanup is unconfirmed is
    /// a retirement concern rather than a reservation one.
    fn drop(&mut self) {
        if !self.claimed {
            self.sessions.release_reservation(&self.handle);
        }
    }
}

/// An admitted operation: one session slot and one global permit.
pub struct Operation<'a> {
    sessions: &'a Sessions,
    handle: String,
    id: u64,
    finished: bool,
}

impl Operation<'_> {
    /// Ends the operation and restarts the idle window at `now`.
    pub fn finish(mut self, now: Millis) {
        self.sessions
            .release_operation(&self.handle, self.id, Some(now));
        self.finished = true;
    }
}

impl Drop for Operation<'_> {
    /// Releases the slot and the permit without a timestamp, so a caller that
    /// unwinds mid-operation still returns its capacity. The idle deadline keeps
    /// the value it had, so a dropped operation can only expire sooner than a
    /// finished one, never later.
    fn drop(&mut self) {
        if !self.finished {
            self.sessions.release_operation(&self.handle, self.id, None);
        }
    }
}
