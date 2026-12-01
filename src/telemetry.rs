//! Structured logs.

use tracing_subscriber::EnvFilter;

use crate::config::LogFormat;

/// Starts structured logging to standard error. `filter` uses the `RUST_LOG`
/// syntax, such as `info` or `info,api=debug`; one that does not parse falls
/// back to `info`.
pub fn init(format: LogFormat, filter: &str) {
    let filter = EnvFilter::try_new(filter).unwrap_or_else(|_| EnvFilter::new("info"));
    let logs = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr);
    // A second call, as happens across tests, keeps the first logger.
    let _ = match format {
        LogFormat::Json => logs.json().flatten_event(true).try_init(),
        LogFormat::Pretty => logs.try_init(),
    };
}
