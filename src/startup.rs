//! Builds the SDK client, the router and the server, and runs it until it is
//! told to stop.

use std::future::{Future, IntoFuture};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use axum::Router;
use farthershore_backend::axum::FartherShoreLayer;
use farthershore_backend::Client;
use tokio::net::TcpListener;
use tokio::sync::Notify;
use tower_http::trace::{DefaultOnResponse, TraceLayer};
use tracing::Level;

use crate::config::Config;
use crate::database::Databases;
use crate::routes;
use crate::state::AppState;

/// Creates the one SDK client the process shares.
pub fn farther_shore(config: &Config) -> Result<Client, farthershore_backend::Error> {
    let mut builder = Client::builder()
        .secret_key(config.secret_key.clone())
        .on_warning(|message| tracing::warn!(target: "farthershore", "{message}"));
    // Serves every environment the secret key serves. For a deployment that
    // serves only some of them, select them here; anything else is refused
    // with `environment_mismatch`:
    //
    //     use farthershore_backend::EnvironmentSelector::{AllPreviews, Preview, Production};
    //     builder = builder.environments([Production]);
    //     builder = builder.environments([Preview("pr-42".into()), Preview("pr-43".into())]);
    //     builder = builder.environments([AllPreviews]);
    if let Some(api_url) = &config.api_url {
        builder = builder.api_url(api_url.clone());
    }
    if let Some(instance_id) = &config.instance_id {
        builder = builder.instance_id(instance_id.clone());
    }
    builder.build()
}

/// Builds the API. Everything except the health probes is behind the Farther
/// Shore layer, so a handler only ever sees requests the gateway signed. The
/// probes are also outside request logging: a host calls them every few
/// seconds.
pub fn router(state: AppState) -> Router {
    let api = Router::new()
        .merge(routes::example::router())
        .layer(FartherShoreLayer::new(state.fs.clone()))
        .layer(
            // One line per request at `info`, with its method, path, status
            // and latency. The query string is left out: it can hold
            // customer data.
            TraceLayer::new_for_http()
                .make_span_with(|request: &axum::http::Request<_>| {
                    tracing::info_span!(
                        "request",
                        method = %request.method(),
                        path = request.uri().path(),
                    )
                })
                .on_response(DefaultOnResponse::new().level(Level::INFO)),
        );

    Router::new()
        .merge(routes::health::router())
        .merge(api)
        .with_state(state)
}

/// The server, bound to its port and ready to run.
#[derive(Debug)]
pub struct Application {
    listener: TcpListener,
    state: AppState,
    shutdown_timeout: Duration,
}

impl Application {
    /// Binds the listening socket. Port 0 picks a free port, which the tests
    /// use.
    pub async fn build(config: &Config, fs: Client) -> std::io::Result<Self> {
        let listener = TcpListener::bind(("0.0.0.0", config.port)).await?;
        Ok(Self {
            listener,
            state: AppState {
                fs,
                databases: Arc::new(Databases::new(config.database_urls.clone())),
            },
            shutdown_timeout: config.shutdown_timeout,
        })
    }

    /// The port the server is listening on.
    pub fn port(&self) -> u16 {
        self.listener
            .local_addr()
            .map_or(0, |address| address.port())
    }

    /// Serves until `stop` resolves, then finishes requests in flight and
    /// waits for usage that is still being delivered and closes the database
    /// pools. The shutdown timeout
    /// covers both: requests get all of it but the last two seconds, which
    /// are kept for the usage.
    pub async fn run_until(
        self,
        stop: impl Future<Output = ()> + Send + 'static,
    ) -> std::io::Result<()> {
        let fs = self.state.fs.clone();
        let databases = Arc::clone(&self.state.databases);
        let budget = self.shutdown_timeout;
        let for_usage = Duration::from_secs(2).min(budget / 2);
        let stopping = Arc::new((OnceLock::new(), Notify::new()));
        let signalled = Arc::clone(&stopping);
        let serve = axum::serve(self.listener, router(self.state))
            .with_graceful_shutdown(async move {
                stop.await;
                let _ = signalled.0.set(Instant::now());
                signalled.1.notify_one();
            })
            .into_future();
        let out_of_time = async {
            stopping.1.notified().await;
            tokio::time::sleep(budget - for_usage).await;
        };
        tokio::select! {
            served = serve => served?,
            () = out_of_time => tracing::warn!("requests were still in flight when the shutdown timeout ran out"),
        }

        let spent = stopping.0.get().map_or(Duration::ZERO, Instant::elapsed);
        let remaining = budget.saturating_sub(spent).max(for_usage);
        let finish = async {
            fs.shutdown().await;
            databases.close().await;
        };
        if tokio::time::timeout(remaining, finish).await.is_err() {
            tracing::warn!("the shutdown timeout ran out with requests or usage still in flight");
        }
        Ok(())
    }
}

/// Loads the SDK's configuration, retrying until it succeeds. `/readyz`
/// answers 503 until then, and every protected route refuses requests.
pub async fn load_configuration(fs: Client) {
    let mut delay = Duration::from_secs(1);
    loop {
        match fs.ready().await {
            Ok(()) => {
                tracing::info!("Farther Shore configuration loaded");
                return;
            }
            Err(error) => tracing::error!(%error, "Farther Shore is not ready"),
        }
        tokio::time::sleep(delay).await;
        delay = (delay * 2).min(Duration::from_secs(30));
    }
}

/// Resolves on Ctrl-C or SIGTERM, the signal container hosts send before
/// stopping a process.
pub async fn stop_signal() {
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        () = terminated() => {}
    }
}

#[cfg(unix)]
async fn terminated() {
    use tokio::signal::unix::{signal, SignalKind};
    match signal(SignalKind::terminate()) {
        Ok(mut terminate) => {
            terminate.recv().await;
        }
        Err(_) => std::future::pending().await,
    }
}

#[cfg(not(unix))]
async fn terminated() {
    std::future::pending().await
}
