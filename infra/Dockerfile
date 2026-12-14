FROM rust:1-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates crates
COPY apps apps
RUN cargo build --locked --release -j 8 -p api-rs

FROM debian:bookworm-slim
COPY --from=build /src/target/release/api-rs /usr/local/bin/
USER 65534:65534
ENTRYPOINT ["api-rs"]
