//! The answers to recent sends, by the id their sender gave each, so a send tried again after a
//! dropped connection is answered as the first was instead of being posted twice.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::Value;

use crate::platform::{Error, Locked};

/// How many sends are remembered: far more than every sender has unanswered at once.
const KEPT: usize = 256;

/// The longest id a sender may give a send.
pub(crate) const MAX_ID: usize = 64;

/// One send's answer, once it has one.
type Answer = Arc<OnceLock<Result<Value, Error>>>;

/// The recent sends, by id, and the order they came in, so the oldest is forgotten first.
#[derive(Debug, Default)]
pub(crate) struct Sends {
    kept: Mutex<(HashMap<String, Answer>, VecDeque<String>)>,
}

impl Sends {
    /// Answers the send `key` with what `send` answers, running it once however often `key`
    /// comes while it is remembered. A send that failed is forgotten, so trying it again sends it.
    pub(crate) fn once(
        &self,
        key: &str,
        send: impl FnOnce() -> Result<Value, Error>,
    ) -> Result<Value, Error> {
        let answer = {
            let mut kept = self.kept.locked();
            let (by_key, order) = &mut *kept;
            if let Some(answer) = by_key.get(key) {
                Arc::clone(answer)
            } else {
                if order.len() >= KEPT
                    && let Some(oldest) = order.pop_front()
                {
                    by_key.remove(&oldest);
                }
                order.push_back(key.to_owned());
                Arc::clone(by_key.entry(key.to_owned()).or_default())
            }
        };
        let result = answer.get_or_init(send).clone();
        if result.is_err() {
            let mut kept = self.kept.locked();
            let (by_key, order) = &mut *kept;
            if by_key
                .get(key)
                .is_some_and(|known| Arc::ptr_eq(known, &answer))
            {
                by_key.remove(key);
                order.retain(|known| known != key);
            }
        }
        result
    }
}
