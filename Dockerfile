# The build image carries cargo-chef, which builds the dependencies in their
# own layer: a change to your code does not rebuild them.
FROM lukemathwalker/cargo-chef:0.1.78-rust-1.100.0-slim-trixie AS chef
WORKDIR /app
# The TLS library compiles C sources.
RUN apt-get update \
    && apt-get install -y --no-install-recommends cmake \
    && rm -rf /var/lib/apt/lists/*

FROM chef AS planner
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS builder
COPY --from=planner /app/recipe.json recipe.json
RUN cargo chef cook --release --recipe-path recipe.json
COPY . .
RUN cargo build --release --locked --bin api

# No shell, no package manager, and a non-root user (uid 65532).
FROM gcr.io/distroless/cc-debian13:nonroot
COPY --from=builder /app/target/release/api /app/server
EXPOSE 3000
ENTRYPOINT ["/app/server"]
