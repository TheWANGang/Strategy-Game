FROM rust:1.97-bookworm AS builder

WORKDIR /workspace
COPY . .
RUN cargo build --locked --release --package signaling-server

FROM debian:bookworm-slim

COPY --from=builder /workspace/target/release/signaling-server /usr/local/bin/signaling-server
USER 10001:10001
EXPOSE 9000 9001
ENTRYPOINT ["/usr/local/bin/signaling-server"]
CMD ["--bind", "0.0.0.0:9000", "--metrics-bind", "0.0.0.0:9001"]
