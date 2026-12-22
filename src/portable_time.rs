//! Portable monotonic timer that avoids `std::time::Instant::now()` panics on
//! bare `wasm32-unknown-unknown` targets (where no OS clock is available).
//!
//! On native targets, [`MonotonicInstant`] is a zero-overhead wrapper around
//! [`std::time::Instant`]. On `wasm32`, [`MonotonicInstant::elapsed`] returns
//! [`Duration::ZERO`] so deterministic compilation succeeds without panicking.

use std::time::Duration;

/// Zero-overhead native / no-op `wasm32` monotonic instant.
#[derive(Debug, Clone, Copy)]
pub(crate) struct MonotonicInstant {
    #[cfg(not(target_arch = "wasm32"))]
    inner: std::time::Instant,
}

impl MonotonicInstant {
    /// Captures the current monotonic timestamp (no-op on `wasm32`).
    #[inline]
    pub(crate) fn now() -> Self {
        Self {
            #[cfg(not(target_arch = "wasm32"))]
            inner: std::time::Instant::now(),
        }
    }

    /// Returns elapsed duration since capture (`Duration::ZERO` on `wasm32`).
    #[inline]
    pub(crate) fn elapsed(&self) -> Duration {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.inner.elapsed()
        }
        #[cfg(target_arch = "wasm32")]
        {
            Duration::ZERO
        }
    }
}
