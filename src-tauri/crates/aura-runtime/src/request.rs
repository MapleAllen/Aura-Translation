use std::collections::{hash_map::Entry, HashMap};
use std::sync::Mutex;
use tokio::sync::oneshot;

/// Request IDs increase within one translation WebView. Keep cancellation and registration
/// under the same lock so async IPC arriving out of order cannot restart a canceled request.
#[derive(Default, Clone)]
pub struct CancellationRegistry {
    state: std::sync::Arc<Mutex<RequestCancellations>>,
}

#[derive(Default)]
struct RequestCancellations {
    cancelled_through: Option<u64>,
    active: HashMap<u64, oneshot::Sender<()>>,
    closed: bool,
    completed: Option<u64>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum RegistrationError {
    Cancelled,
    AlreadyActive,
}

pub struct RegisteredTranslation {
    registry: CancellationRegistry,
    pub request_id: u64,
}

impl CancellationRegistry {
    pub fn register(
        &self,
        request_id: u64,
    ) -> Result<(RegisteredTranslation, CancelSignal), RegistrationError> {
        let mut state = self.state.lock().unwrap();
        if state.closed
            || state.completed.is_some_and(|id| request_id <= id)
            || state.cancelled_through.is_some_and(|id| request_id <= id)
        {
            return Err(RegistrationError::Cancelled);
        }
        let Entry::Vacant(slot) = state.active.entry(request_id) else {
            return Err(RegistrationError::AlreadyActive);
        };
        let (sender, receiver) = oneshot::channel();
        slot.insert(sender);
        Ok((
            RegisteredTranslation {
                registry: self.clone(),
                request_id,
            },
            CancelSignal {
                request_id,
                receiver,
            },
        ))
    }

    pub fn cancel(&self, request_id: u64) {
        let mut state = self.state.lock().unwrap();
        let cutoff = state
            .cancelled_through
            .map_or(request_id, |id| id.max(request_id));
        state.cancelled_through = Some(cutoff);
        // Dropping a sender wakes the same cancellation branch as sending a value.
        state.active.retain(|id, _| *id > cutoff);
    }

    pub fn is_active(&self, request_id: u64) -> bool {
        self.state.lock().unwrap().active.contains_key(&request_id)
    }

    pub fn close(&self) {
        let mut state = self.state.lock().unwrap();
        state.closed = true;
        state.active.clear();
    }
}

impl RegisteredTranslation {
    pub fn while_active<T>(&self, f: impl FnOnce() -> T) -> Option<T> {
        let state = self.registry.state.lock().unwrap();
        state.active.contains_key(&self.request_id).then(f)
    }
}

impl Drop for RegisteredTranslation {
    fn drop(&mut self) {
        let mut state = self.registry.state.lock().unwrap();
        state.active.remove(&self.request_id);
        state.completed = Some(state.completed.unwrap_or(0).max(self.request_id));
    }
}

pub struct CancelSignal {
    pub(crate) request_id: u64,
    pub(crate) receiver: oneshot::Receiver<()>,
}
impl CancelSignal {
    pub fn cancelled(&mut self) -> bool {
        !matches!(
            self.receiver.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        )
    }
}
impl RegisteredTranslation {
    pub fn claim_history(&self) -> bool {
        let mut state = self.registry.state.lock().unwrap();
        if state.active.remove(&self.request_id).is_none() {
            return false;
        }
        state.completed = Some(state.completed.unwrap_or(0).max(self.request_id));
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancelling_before_start_rejects_late_ids_through_the_cutoff() {
        let requests = CancellationRegistry::default();
        requests.cancel(10);
        requests.cancel(3);
        for id in [1, 9, 10] {
            assert!(matches!(
                requests.register(id),
                Err(RegistrationError::Cancelled)
            ));
        }

        let (next, mut receiver) = requests.register(11).unwrap();
        assert_eq!(next.while_active(|| "accepted"), Some("accepted"));
        assert_eq!(
            receiver.receiver.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        );
    }

    #[test]
    fn cancelling_an_active_request_also_stops_older_requests() {
        let requests = CancellationRegistry::default();
        let (older, mut older_receiver) = requests.register(8).unwrap();
        let (current, mut current_receiver) = requests.register(9).unwrap();
        let (newer, mut newer_receiver) = requests.register(10).unwrap();

        requests.cancel(9);

        let closed = Err(oneshot::error::TryRecvError::Closed);
        assert_eq!(older_receiver.receiver.try_recv(), closed);
        assert_eq!(current_receiver.receiver.try_recv(), closed);
        assert!(older.while_active(|| ()).is_none());
        assert!(current.while_active(|| ()).is_none());
        assert_eq!(
            newer_receiver.receiver.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        );
        assert!(newer.while_active(|| ()).is_some());
    }
    #[test]
    fn duplicate_registration_leaves_the_active_sender_intact() {
        let requests = CancellationRegistry::default();
        let (first, mut receiver) = requests.register(7).unwrap();
        assert!(matches!(
            requests.register(7),
            Err(RegistrationError::AlreadyActive)
        ));
        assert!(first.while_active(|| ()).is_some());
        assert_eq!(
            receiver.receiver.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        );
        requests.cancel(7);
        drop(first);
        assert!(matches!(
            requests.register(7),
            Err(RegistrationError::Cancelled)
        ));
        assert!(requests.register(8).is_ok());
    }

    #[test]
    fn completed_id_cannot_be_charged_again() {
        let window = CancellationRegistry::default();
        let (r, _) = window.register(1).unwrap();
        assert!(r.claim_history());
        assert!(!r.claim_history());
        drop(r);
        assert!(window.register(1).is_err());
    }
}
