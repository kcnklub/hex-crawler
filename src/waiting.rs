//! How tests wait for another thread or a socket. `clippy.toml` bans the clock and sleeping
//! everywhere else, so no test can pick a wait of its own that is too short for a busy machine.

use std::time::{Duration, Instant};

/// Only a failing test waits this long.
pub const MAX_WAIT: Duration = Duration::from_secs(30);

pub struct Wait(Instant);

#[expect(clippy::disallowed_methods, reason = "tests never run in a browser")]
impl Wait {
    pub fn start() -> Wait {
        Wait(Instant::now())
    }

    /// Lets the other threads run for a moment. Fails the test once `MAX_WAIT` has passed.
    pub fn a_moment(&self, what: &str) {
        assert!(self.0.elapsed() < MAX_WAIT, "never happened: {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}
