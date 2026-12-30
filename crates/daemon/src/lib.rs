pub mod admin;
#[cfg(not(windows))]
pub mod instance;
#[cfg(windows)]
#[path = "instance_windows.rs"]
pub mod instance;
pub mod jobs;
pub mod paging;
pub mod protocol;
pub mod publication;
pub mod selection_binding;
pub mod scheduler;
pub mod transport;
#[cfg(target_os="linux")]
pub mod tui;

pub mod review;

pub mod compare;
pub mod overview;

pub mod entities;

pub mod access;
pub mod connections;
pub mod execution;
pub mod reader;
pub mod retention;
pub mod retrieval;
pub mod coverage;
#[cfg(all(windows, target_arch = "x86_64"))]
pub mod windows_policy;
#[cfg(all(feature = "native", any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64"),
    all(target_os = "macos", any(target_arch = "x86_64", target_arch = "aarch64"))
)))]
pub mod service;

pub mod repository_sync;
#[cfg(test)]
mod consumer_contracts;
pub mod clause_mailbox;
