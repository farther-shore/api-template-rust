//! Black-box tests: each starts the real server on a free port and talks to
//! it over HTTP, with the SDK's in-process test platform standing in for
//! Farther Shore.

// Test helpers should fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod database;
mod example;
mod health;
mod helpers;
