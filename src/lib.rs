//! A starter backend for a Farther Shore business.
//!
//! The library holds the application so the tests can start it exactly as
//! `main` does. Read it in this order:
//!
//! - [`config`]: settings, read once from the environment.
//! - [`startup`]: builds the router and runs the server.
//! - [`routes`]: one module per resource; HTTP in, HTTP out.
//! - [`domain`]: the rules of the business, with no HTTP in them.
//! - [`database`]: one database pool per environment.
//! - [`state`]: what handlers share, and the `Database` extractor.
//! - [`error`]: the one error type handlers return.
//! - [`telemetry`]: structured logs.

pub mod config;
pub mod database;
pub mod domain;
pub mod error;
pub mod routes;
pub mod startup;
pub mod state;
pub mod telemetry;
