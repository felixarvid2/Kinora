# Run from the repository root with -f packaging/server/Dockerfile.
FROM debian:trixie-slim AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl ffmpeg libdbus-1-3 libssl3t64 \
    && apt-get clean && rm -rf /var/lib/apt/lists/* \
    && install -d -o 10001 -g 10001 -m 0700 /data /backups
ENV KINORA_DATA_DIR=/data HOME=/data
USER 10001:10001
VOLUME ["/data","/backups"]
EXPOSE 8686
HEALTHCHECK --interval=30s --timeout=5s --start-period=25s --retries=3 \
  CMD ["curl","-fsS","--max-time","4","http://127.0.0.1:8686/api/health"]
ENTRYPOINT ["/usr/local/bin/kinora-server"]
CMD ["serve","--bind","0.0.0.0:8686","--allow-lan","--scan-every","60","--backup-dir","/backups","--backup-every","24"]

# Stage only the server workspace and the app manifest required by Cargo.
# Keep Android builds, signing files and local media out of the builder.
FROM scratch AS source
COPY Cargo.toml Cargo.lock LICENSE ./
COPY crates/ crates/
COPY src-tauri/Cargo.toml src-tauri/Cargo.toml
COPY src-tauri/src/lib.rs src-tauri/src/lib.rs
COPY cast-receiver/kinora.svg cast-receiver/kinora.svg

FROM rust:1.101-slim-trixie AS build
RUN apt-get update \
    && apt-get install -y --no-install-recommends build-essential cmake pkg-config libdbus-1-dev libssl-dev \
    && apt-get clean && rm -rf /var/lib/apt/lists/*
# The writable mount discards target/ after this step. Only the executable
# and license are exported, even on storage drivers that copy whole layers.
RUN --mount=type=bind,from=source,target=/build,rw \
    --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    cargo build --manifest-path /build/Cargo.toml --locked --release -p kinora-server \
    && install -Dm755 /build/target/release/kinora-server /out/usr/local/bin/kinora-server \
    && install -Dm644 /build/LICENSE /out/usr/share/doc/kinora-server/LICENSE

FROM runtime AS server
COPY --from=build /out/ /
