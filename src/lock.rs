//! Locking what several threads share.
use std::sync::{Mutex, MutexGuard};

/// Goes on after a panic in another thread, because the data is still good enough to use.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}
