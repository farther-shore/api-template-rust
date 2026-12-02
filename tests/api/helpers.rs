use std::time::Duration;

use api::config::{Config, DatabaseUrls, LogFormat};
use api::startup::Application;
use farthershore_backend::testing::{Platform, SECRET_KEY};
use farthershore_backend::{Client, Method};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

pub struct TestApp {
    pub url: String,
    pub platform: Platform,
    pub fs: Client,
    pub http: reqwest::Client,
    stop: Option<oneshot::Sender<()>>,
    server: JoinHandle<std::io::Result<()>>,
}

/// Starts the application on a free port, against a fake platform.
pub async fn spawn_app() -> TestApp {
    let platform = Platform::new();
    let fs = platform.client();
    let config = Config {
        port: 0,
        secret_key: SECRET_KEY.to_owned(),
        api_url: None,
        instance_id: None,
        log_format: LogFormat::Pretty,
        log_filter: "info".to_owned(),
        shutdown_timeout: Duration::from_secs(5),
        database_urls: DatabaseUrls::None,
    };
    let application = Application::build(&config, fs.clone())
        .await
        .expect("the server binds a free port");
    let url = format!("http://127.0.0.1:{}", application.port());
    let (stop, stopped) = oneshot::channel();
    let server = tokio::spawn(application.run_until(async move {
        let _ = stopped.await;
    }));
    TestApp {
        url,
        platform,
        fs,
        http: reqwest::Client::new(),
        stop: Some(stop),
        server,
    }
}

impl TestApp {
    /// POSTs to a protected route with the headers the gateway would add.
    pub async fn post_signed(
        &self,
        path: &str,
        body: &str,
        sign: impl FnOnce(
            farthershore_backend::testing::SignedRequest,
        ) -> farthershore_backend::testing::SignedRequest,
    ) -> reqwest::Response {
        let signed = sign(
            self.platform
                .request(Method::POST, path)
                .body(body.as_bytes()),
        );
        let mut request = self
            .http
            .post(format!("{}{path}", self.url))
            .headers(signed.sign());
        if !body.is_empty() {
            request = request
                .header("content-type", "application/json")
                .body(body.to_owned());
        }
        request.send().await.expect("the server answers")
    }

    /// Stops the server the way a SIGTERM does and waits for it to exit.
    pub async fn stop(mut self) -> std::io::Result<()> {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        self.server.await.expect("the server task finishes")
    }
}

pub async fn json(response: reqwest::Response) -> serde_json::Value {
    let bytes = response.bytes().await.expect("a response body");
    serde_json::from_slice(&bytes).expect("a JSON response body")
}
