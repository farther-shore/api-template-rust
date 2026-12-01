//! Starts the service. Everything it runs lives in the library.

use api::config::Config;
use api::startup::{self, Application};
use api::telemetry;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::from_env()?;
    telemetry::init(config.log_format, &config.log_filter);

    let fs = startup::farther_shore(&config)?;
    let application = Application::build(&config, fs.clone()).await?;
    tracing::info!(port = application.port(), "listening");

    // The port is open before the SDK loads its configuration, so the host
    // can tell a process that is starting from one that has crashed.
    tokio::spawn(startup::load_configuration(fs));

    application.run_until(startup::stop_signal()).await?;
    tracing::info!("stopped");
    Ok(())
}
