//! kaseifu — Semantic file organizer for macOS.
//!
//! The pipeline is:
//!
//! ```text
//! Observe (context)
//!   -> Normalize (normalize)
//!   -> Discover (discovery)
//!   -> Decide (classifier)
//! ```

/// Debug macro — only prints when `KASEIFU_DEBUG=1` is set.
#[macro_export]
macro_rules! debug {
    ($($arg:tt)*) => {
        if std::env::var("KASEIFU_DEBUG").unwrap_or_default() == "1" {
            eprintln!("[debug] {}", format!($($arg)*));
        }
    };
}

pub mod auth;
pub mod benchmark;
pub mod classifier;
pub mod cluster;
pub mod completion;
pub mod config;
pub mod context;
pub mod discovery;
pub mod doctor;
pub mod models;
pub mod normalize;
pub mod operations;
pub mod platform;
pub mod policy;
pub mod presentation;
pub mod rename;
pub mod repo_policy;
pub mod semantic;
pub mod skill;
pub mod storage;
pub mod uninstall;
pub mod upload;
pub mod watch;
