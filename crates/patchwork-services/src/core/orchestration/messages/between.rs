//! Changing a chat between its turns.

use crate::core::Error;
use crate::core::orchestration::Runner;
use crate::core::orchestration::turn::start::Starting;

impl Runner {
    /// Runs `change` with no turn of chat `chat_id` running, and none starting meanwhile.
    ///
    /// # Errors
    ///
    /// Returns an error when a turn is running or starting, or that of `change`.
    pub(crate) fn between_turns<T>(
        &self,
        chat_id: &str,
        change: impl FnOnce() -> Result<T, Error>,
    ) -> Result<T, Error> {
        let _starting = Starting::claim(self, chat_id)?;
        if self.is_running(chat_id) {
            return Err("A member is replying in this chat. Wait for it to finish.".into());
        }
        change()
    }
}
