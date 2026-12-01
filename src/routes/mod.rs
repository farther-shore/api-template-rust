//! One module per resource. Each exposes a `router()`; protected ones are
//! merged inside the Farther Shore layer in [`crate::startup::router`].

pub mod example;
pub mod health;
