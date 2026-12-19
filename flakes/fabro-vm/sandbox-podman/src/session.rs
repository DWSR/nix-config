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

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::wire::{SandboxErrorCode, SandboxSummary};

/// Milliseconds on the caller's monotonic clock. Injected rather than read so
/// deadline tests are exact and each adapter call owns the clock it reports.
pub type Millis = u64;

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
    Retired,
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
        if inner.sessions.len() >= self.limits.sessions {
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
        match session.state {
            State::Retired => {
                return Err(SessionError::new(
                    SandboxErrorCode::S004,
                    format!("sandbox {handle} has been retired"),
                ));
            }
            State::Pending => return Err(SessionError::unknown(handle)),
            State::Active => {}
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
                    stopped: session.state == State::Retired,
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

    /// Stops a handle from admitting work: the refusal half of retirement.
    /// Removal, confirmation, and the reclaimed-handle cache follow from the
    /// retirement path, so a retired record stays here for it to consume.
    pub fn retire(&self, handle: &str) -> Result<(), SessionError> {
        let mut inner = self.lock();
        Inner::find_mut(&mut inner, handle)?.state = State::Retired;
        Ok(())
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
