pub mod capture;
pub mod cidr;
pub mod config;
pub mod encoding;
pub mod file_share_store;
pub mod hotkeys;
pub mod instance;
pub mod jobs;
pub mod locale;
pub mod log;
pub mod markdown;
pub mod path_service;
pub mod search;

use std::sync::{Mutex, MutexGuard};

pub fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
