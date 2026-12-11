# Farther Shore API template for Rust

> **⚠️ Currently broken — not suitable for production use yet.**

A starter backend for a [Farther Shore](https://farthershore.com) business,
written in Rust with [axum](https://docs.rs/axum) and the
[Farther Shore backend SDK](https://github.com/farther-shore/backend-rust).

It runs on your own host. Farther Shore's gateway sits in front of it: the
gateway authenticates your customers, enforces their plans, and forwards each
request to this service with a signature. This service verifies the signature,
does the work, and reports what the request used.

## What is in the box

| Path                 | What it does                                                                |
| -------------------- | --------------------------------------------------------------------------- |
| `src/main.rs`        | Reads the configuration, starts logging, builds the app and runs it.        |
| `src/config.rs`      | Every setting, read once from the environment and validated together.       |
| `src/startup.rs`     | The SDK client, the router and its layers, the server, graceful shutdown.   |
| `src/state.rs`       | What handlers share. Add your database pool here.                           |
| `src/routes/`        | One module per resource: `health.rs` (probes) and `example.rs` (protected). |
| `src/domain.rs`      | Business rules with no HTTP in them.                                        |
| `src/error.rs`       | The one error type handlers return, and how it becomes a response.          |
| `src/telemetry.rs`   | Structured logs to standard error.                                          |
| `tests/api/`         | Tests that start the real server on a free port, with no network.           |
| `Dockerfile`         | A small, non-root production image with cached dependency builds.           |
| `deny.toml`          | The licences and advisory checks CI runs on your dependencies.              |
| `.github/workflows/` | CI: format, lint, test, dependency checks, and a run of the built image.    |

The crate is a library plus a thin binary, so tests start the application
exactly as `main` does. Requests flow one way: a route module turns HTTP into
a call on the domain, and the domain knows nothing about HTTP.

## Requirements

- Rust 1.89 or later
- A Farther Shore business and its secret key

## Run it locally

```sh
export FS_SECRET_KEY=fsrt_test_...
cargo run
```

The server listens on `PORT`, which defaults to `3000`.

```sh
curl localhost:3000/healthz
# {"ok":true}

curl -X POST localhost:3000/v1/example
# {"error":"missing_signature"}
```

The second request is refused on purpose. Every route except the two probes
(`/healthz` and `/readyz`) only accepts requests the gateway signed; there is no setting that turns this off.
Use the tests to exercise protected routes locally.

## Test it

```sh
cargo test
```

The tests in `tests/api/` start the server on a free port and call it over
HTTP. The SDK's `testing` module stands in for Farther Shore, in process: it
signs requests the way the gateway does and shows you the usage your handler
reported.

```rust
let app = spawn_app().await;
let response = app
    .post_signed("/v1/example", r#"{"message":"Hi"}"#, |request| {
        request.member("org_1", "mem_1", &[])
    })
    .await;

assert_eq!(response.status(), 200);
let usage = header_usage(response.headers());
```

## Add a route

Create `src/routes/reports.rs` with a `router()`, list it in
`src/routes/mod.rs`, and merge it inside the Farther Shore layer in
`src/startup.rs`. Take a `Caller`: the handler then runs only for a verified
request that carries one, and an error you return with `?` becomes the right
response.

```rust
pub fn router() -> Router<AppState> {
    Router::new().route("/v1/reports", post(create))
}

#[derive(Deserialize)]
struct NewReport {
    rows: u64,
}

// `Json` is the one in src/error.rs: a bad body is answered in this API's
// error shape.
async fn create(fs: Caller, Json(input): Json<NewReport>) -> Result<StatusCode, ApiError> {
    fs.require_permission("reports:write")?;
    // ... call into src/domain.rs to do the work ...
    fs.report(Usage::meter("report_rows").value("rows", input.rows)).await?;
    Ok(StatusCode::CREATED)
}
```

Declare the route and its meter in your business's `business/` folder as well.
The gateway only forwards routes the business declares.

## Deploy

Build and run the image on any container host:

```sh
docker build -t my-business-api .
docker run -p 3000:3000 --env FS_SECRET_KEY my-business-api
```

`--env FS_SECRET_KEY` with no value passes the variable through from your
shell, so the key never appears in the command line or your shell history. On a
managed host, set it in the host's secret store instead. Never commit the key
or keep it in a file in the repository.

Then point your business at the service:

```sh
farthershore backends list <business>
farthershore backends bind <business> <backend> --for all --origin https://<your-host>
```

The service behaves the same on one large server and as many small replicas.

**Probes.** `GET /healthz` answers 200 whenever the process is running; use it
for liveness. `GET /readyz` answers 200 once the service has loaded its
configuration from Farther Shore and 503 until then; use it for readiness. On
startup the port opens first and the configuration loads in the background,
retrying until it succeeds, so a key the platform rejects shows up as "not
ready" with the reason in the logs, not as a crash loop. A key that is missing
or does not start with `fsrt_live_` or `fsrt_test_` stops the process at once.

**One server.** Run one process. It uses every core, and nothing needs to be
shared.

**Many replicas.** Any replica can serve any request, and replicas can be
added or stopped at any time. Two things are per-process unless you give them
a shared store: replay protection and webhook de-duplication. The
[SDK README](https://github.com/farther-shore/backend-rust#running-several-replicas)
shows both.

**Stopping.** On SIGTERM the service stops accepting connections, finishes the
requests in flight, then waits for usage that is still being delivered.
`SHUTDOWN_TIMEOUT_SECONDS` bounds all of that together: requests get all of it
but the last two seconds, then the process waits out the rest for usage and
exits. A request still running at that point is cut off, and the log says the
shutdown ran out of time. Keep the timeout below your host's grace period: on
Kubernetes the default `terminationGracePeriodSeconds` is 30 and the default
here is 25.

```yaml
containers:
  - name: api
    image: my-business-api
    ports: [{ containerPort: 3000 }]
    env:
      - name: FS_SECRET_KEY
        valueFrom: { secretKeyRef: { name: farther-shore, key: secret-key } }
    livenessProbe: { httpGet: { path: /healthz, port: 3000 } }
    readinessProbe: { httpGet: { path: /readyz, port: 3000 } }
```

Logs are one JSON object per line on standard error.

## Configuration

| Variable                   | Required | Default | Purpose                                                     |
| -------------------------- | -------- | ------- | ----------------------------------------------------------- |
| `FS_SECRET_KEY`            | Yes      |         | Your business's secret key: `fsrt_live_…` or `fsrt_test_…`. |
| `PORT`                     | No       | `3000`  | The port to listen on.                                      |
| `LOG_FORMAT`               | No       | `json`  | `json`, or `pretty` for a terminal.                         |
| `RUST_LOG`                 | No       | `info`  | Log level and per-module filters.                           |
| `SHUTDOWN_TIMEOUT_SECONDS` | No       | `25`    | How long shutdown may take, from the stop signal to exit.   |
| `HOSTNAME`                 | No       |         | Names this process in the health it reports. Hosts set it.  |
| `FS_CORE_URL`              | No       |         | Set only when targeting a non-production Farther Shore API. |
| `DATABASE_URLS_JSON`       | No       |         | Connection strings by environment slug. See below.          |
| `NEON_BRANCH_URLS_JSON`    | No       |         | Connection strings by branch name. See below.               |

Copy `.env.example` for local development. The service reads its environment
only; load the file with your shell or your process manager.

`src/config.rs` is the one module that reads these variables. It passes the
SDK's options in code, in `farther_shore` in `src/startup.rs`: the SDK
itself reads nothing from the environment when it is given the secret key,
so `FS_CORE_URL` reaches it only as `ClientBuilder::api_url`.

## One database per environment

One process with one secret key whose scope is `all` serves production and
every preview environment. Each verified request says which environment it is
for, and the template gives each environment its own Postgres pool. Take
`Database` in a handler:

```rust
use api::error::ApiError;
use api::state::Database;
use farthershore_backend::Caller;

async fn list_projects(fs: Caller, Database(db): Database) -> Result<String, ApiError> {
    let names: Vec<String> = sqlx::query_scalar("SELECT name FROM projects WHERE org_id = $1")
        .bind(fs.org_id())
        .fetch_all(&db)
        .await?;
    Ok(names.join("\n"))
}
```

The environment comes from the signed request, never from a header a caller
can set. Keep your organization filter in every query as well: a database per
environment does not replace it.

If you run a deployment per environment instead, limit each one in code
where the client is built, in `farther_shore` in `src/startup.rs`:

```rust,ignore
use farthershore_backend::EnvironmentSelector::{AllPreviews, Preview, Production};

// Only production.
builder = builder.environments([Production]);
// Or only these previews, by slug or id.
builder = builder.environments([Preview("pr-42".into()), Preview("pr-43".into())]);
// Or every preview, and not production.
builder = builder.environments([AllPreviews]);
```

A request or webhook for any other environment is then refused with
`environment_mismatch`, and the limit never admits an environment the secret
key does not serve. Leave it out for one deployment that serves everything.

Tell the service where each environment's database is with one of two
variables, kept in your host's secrets. Farther Shore does not deliver them.

- **Supabase branches:** `DATABASE_URLS_JSON` maps each environment's slug to
  its connection string, with production under `production`.
  ```json
  { "production": "postgres://…", "pr-42": "postgres://…" }
  ```
- **Neon branches:** `NEON_BRANCH_URLS_JSON` maps each branch name to its
  connection string. Production is always the entry named `production`; a
  preview uses the entry for its branch.
  ```json
  { "production": "postgres://…", "feature/login": "postgres://…" }
  ```

How it behaves (`src/database.rs`):

- A pool is created the first time its environment is used, kept for the life
  of the process, and closed at shutdown. Each holds at most five connections;
  change `MAX_CONNECTIONS_PER_ENVIRONMENT` for your database's limit and your
  replica count.
- Nothing falls back. An environment with no entry, or a preview with no
  branch under the Neon map, is answered with `500 internal_error` and logged.
  It never reaches production's database, and production never reaches a
  preview's.
- The `production` entry is production's alone. A preview whose slug or
  branch is named `production` gets no database.
- Restart the service after changing a connection string.

Farther Shore does not create, copy or delete databases or branches. Create
the branch and add its entry before sending traffic to a new preview, and
delete both when the preview ends.

`tests/api/database.rs` is the isolation test to keep as you add storage:
production and several previews, the same organization and path, each seeing
only its own database.

For a webhook handler, call `Databases::for_environment` with the event's
`environment`.

## Using actix-web or another framework

This template uses axum. The SDK also has middleware for actix-web and a plain
`tower` layer for hyper and other servers; see the
[backend SDK README](https://github.com/farther-shore/backend-rust#frameworks).

## Learn more

- [Backend SDK reference](https://docs.rs/farthershore-backend)
- [Farther Shore documentation](https://docs.farthershore.com)
