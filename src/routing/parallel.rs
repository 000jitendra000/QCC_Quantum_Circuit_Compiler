//! Thread-pool execution helper for threshold-gated deterministic parallelism.
//!
//! When built with the default `parallel` feature (`rayon`), operations above
//! measured crossover thresholds execute in parallel while preserving exact
//! sequential tie-breaking and output identity. When `parallel` is disabled
//! (for example on `wasm32` targets), all work runs directly on the calling thread.

/// Executes `f` according to the requested thread count policy.
///
/// - When built without the `parallel` feature, `f` runs directly on the calling thread.
/// - When `threads == Some(1)`, `f` runs directly on the calling thread with zero pool overhead.
/// - When `threads == Some(n)` for `n > 1`, `f` runs inside a scoped Rayon thread pool of size `n`.
/// - When `threads == None`, `f` runs directly on the calling thread using Rayon's global pool.
pub fn run_in_thread_pool<T: Send>(threads: Option<usize>, f: impl FnOnce() -> T + Send) -> T {
    #[cfg(feature = "parallel")]
    {
        if let Some(n) = threads {
            if n > 1 {
                if let Ok(pool) = rayon::ThreadPoolBuilder::new().num_threads(n).build() {
                    return pool.install(f);
                }
            }
        }
    }
    #[cfg(not(feature = "parallel"))]
    let _ = threads;
    f()
}
