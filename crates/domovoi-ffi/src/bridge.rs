//! FFI surface for native shells (boltffi), as in Crux's examples.
//!
//! A panic must not cross into Swift or Kotlin: boltffi's exports are plain
//! `extern "C"` functions, where an unwinding panic aborts the whole app.
//! [`GuardedBridge`] catches one in each call; the core it happened in is
//! replaced by a new one (crux's locks are poisoned by then) and the shell,
//! told by [`CoreFfi::take_reset`], starts it again as at launch.

use domovoi_core::delta::FfiApp;
use mev_crux::bridge::GuardedBridge;
use std::sync::Arc;
#[cfg(feature = "remote")]
use std::sync::Mutex;

/// The fingerprint of the Swift types this library was built beside, set by the
/// `just` recipes that pack it; empty in any other build.
const SCHEMA_FINGERPRINT: &str = match option_env!("DOMOVOI_SCHEMA_FINGERPRINT") {
    Some(fingerprint) => fingerprint,
    None => "",
};

/// What the Apple shells compare with their generated `AppSchema.fingerprint`
/// before the first call: a stale library and new types decode as garbage.
#[boltffi::export]
#[must_use]
pub fn schema_fingerprint() -> String {
    SCHEMA_FINGERPRINT.to_owned()
}

#[boltffi::export]
pub struct CoreFfi {
    core: Arc<GuardedBridge<FfiApp>>,
    #[cfg(feature = "remote")]
    pump: Mutex<Option<crate::remote::DirectPump>>,
}

impl Default for CoreFfi {
    fn default() -> Self {
        Self::new()
    }
}

#[boltffi::export]
impl CoreFfi {
    #[must_use]
    pub fn new() -> Self {
        Self {
            core: Arc::new(
                GuardedBridge::new()
                    .with_error_logger(|message| eprintln!("domovoi core: {message}")),
            ),
            #[cfg(feature = "remote")]
            pump: Mutex::new(None),
        }
    }

    #[cfg(feature = "remote")]
    pub(crate) fn core_handle(&self) -> Arc<GuardedBridge<FfiApp>> {
        self.core.clone()
    }

    #[cfg(feature = "remote")]
    #[must_use]
    pub(crate) fn pump_slot(&self) -> &Mutex<Option<crate::remote::DirectPump>> {
        &self.pump
    }

    /// Sends a bincode-serialized `Event`; returns serialized effect requests.
    #[must_use]
    pub fn update(&self, data: &[u8]) -> Vec<u8> {
        self.core.update(data)
    }

    /// Resolves effect `id` with a serialized output; returns new effect
    /// requests. An answer the core no longer waits for asks for nothing.
    #[must_use]
    pub fn resolve(&self, id: u32, data: &[u8]) -> Vec<u8> {
        self.core.resolve(id, data)
    }

    /// Resolves a `SocketEvent::Message { text }` directly from raw UTF-8 bytes
    /// without Swift bincode-serializing the frame into a temporary byte array.
    #[must_use]
    pub fn resolve_socket_message(&self, id: u32, utf8: &[u8]) -> Vec<u8> {
        let mut data = Vec::with_capacity(12 + utf8.len());
        data.extend_from_slice(&1u32.to_le_bytes());
        data.extend_from_slice(&(utf8.len() as u64).to_le_bytes());
        data.extend_from_slice(utf8);
        self.resolve(id, &data)
    }

    /// The serialized `ViewDelta`: what changed since the last call (the
    /// first call: everything). Apply every one, in order.
    ///
    /// After a reset the delta is the new core's whole view: the shell drops
    /// what it built from earlier deltas first (see [`Self::take_reset`]).
    #[must_use]
    pub fn view(&self) -> Vec<u8> {
        self.core.view()
    }

    /// Whether the core was replaced (after a panic) since the last call.
    /// The shell then forgets the view it built, reads the new one whole,
    /// and sends the launch event again.
    #[must_use]
    pub fn take_reset(&self) -> bool {
        self.core.take_reset()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crux_core::bridge::{BincodeFfiFormat, FfiFormat};
    use domovoi_core::delta::PANIC_IN_NEXT_UPDATE;
    use domovoi_core::socket::SocketEvent;
    use std::sync::atomic::Ordering;

    #[test]
    fn an_answer_nobody_waits_for_asks_for_nothing() {
        let core = CoreFfi::new();
        let mut event = Vec::new();
        BincodeFfiFormat::serialize(&mut event, &SocketEvent::Opened).unwrap();
        // No request has this id; a shell's late answer must not bring the app down.
        let effects = core.resolve(4242, &event);
        // What the shells decode as a list of no requests.
        let requests: Vec<u64> = BincodeFfiFormat::deserialize(&effects).unwrap();
        assert!(
            requests.is_empty() && !effects.is_empty(),
            "an encoded empty list, not no bytes at all"
        );
    }

    #[test]
    fn a_panic_in_the_core_starts_a_new_one_instead_of_aborting() {
        let core = CoreFfi::new();
        let _ = core.view();
        let mut event = Vec::new();
        BincodeFfiFormat::serialize(&mut event, &domovoi_core::Event::AppFocus { focused: true })
            .unwrap();
        PANIC_IN_NEXT_UPDATE.store(true, Ordering::SeqCst);
        let effects = core.update(&event);
        let requests: Vec<u64> = BincodeFfiFormat::deserialize(&effects).unwrap();
        assert!(requests.is_empty(), "a failed event asks for nothing");
        assert!(
            core.take_reset(),
            "the shell is told to start the core again"
        );
        assert!(!core.take_reset(), "and told once");
        // The new core works: it takes events and gives its whole view.
        let _ = core.update(&event);
        assert!(!core.view().is_empty());
        assert!(!core.take_reset());
    }

    #[test]
    fn a_view_without_a_notice_card_round_trips() {
        use domovoi_core::delta::{ThreadChange, ThreadPatch, ViewDelta};
        use domovoi_core::view::ItemView;
        use std::sync::Arc;

        let delta = ViewDelta {
            thread: Some(ThreadChange::Page(Box::new(ThreadPatch {
                rows: vec![Arc::new(ItemView::default())],
                ..ThreadPatch::default()
            }))),
            ..ViewDelta::default()
        };
        let mut bytes = Vec::new();
        BincodeFfiFormat::serialize(&mut bytes, &delta).expect("a view serializes");
        let decoded: ViewDelta =
            BincodeFfiFormat::deserialize(&bytes).expect("a view deserializes");
        assert_eq!(decoded, delta);
    }

    #[test]
    fn resolve_socket_message_matches_bincode_encoding() {
        let text = r#"{"_tag":"Push","data":"hello 🌍"}"#;
        let utf8 = text.as_bytes();
        let mut fast = Vec::with_capacity(12 + utf8.len());
        fast.extend_from_slice(&1u32.to_le_bytes());
        fast.extend_from_slice(&(utf8.len() as u64).to_le_bytes());
        fast.extend_from_slice(utf8);

        let mut encoded = Vec::new();
        BincodeFfiFormat::serialize(
            &mut encoded,
            &SocketEvent::Message {
                text: text.to_owned(),
            },
        )
        .unwrap();
        assert_eq!(fast, encoded);
    }

    #[test]
    fn an_event_that_does_not_decode_asks_for_nothing() {
        let core = CoreFfi::new();
        let effects = core.update(&[0xff, 0xff, 0xff, 0xff, 0xff]);
        let requests: Vec<u64> = BincodeFfiFormat::deserialize(&effects).unwrap();
        assert!(requests.is_empty());
        assert!(!core.take_reset(), "nothing panicked: the core is kept");
    }
}
