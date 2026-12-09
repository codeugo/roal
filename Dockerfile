# syntax=docker/dockerfile:1

# Mirage container image: a static (musl) `mirage` binary on an empty `scratch` base, running as
# an unprivileged user (uid/gid 65532) with its data directory on the /data volume.
#
# Build from source, for the architecture of the Docker host:
#
#   docker build -t mirage .
#
# The release workflow does not compile inside Docker: it reuses the musl binaries it has
# already cross-compiled (one per architecture, no QEMU), placed at
# dist/docker/linux-<amd64|arm64>/mirage:
#
#   docker buildx build --platform linux/amd64,linux/arm64 --build-arg BINARY_SOURCE=prebuilt .

# `source` (compile in the image) or `prebuilt` (take dist/docker/linux-$TARGETARCH/mirage).
ARG BINARY_SOURCE=source

# ---------------------------------------------------------------------------------------------
# Web UI: architecture-independent, so always built on the build platform.
# ---------------------------------------------------------------------------------------------
FROM --platform=$BUILDPLATFORM node:24-alpine AS web
WORKDIR /web
COPY web/package.json web/package-lock.json ./
RUN --mount=type=cache,target=/root/.npm,sharing=locked \
    npm ci --no-audit --no-fund
COPY web/ ./
RUN npm run build

# ---------------------------------------------------------------------------------------------
# `mirage` compiled from source. On Alpine the host target is `*-linux-musl`, statically linked
# by default; TLS is rustls + ring, so no OpenSSL is involved.
# ---------------------------------------------------------------------------------------------
FROM rust:1-alpine AS binary-source
ARG TARGETARCH
RUN apk add --no-cache musl-dev
WORKDIR /src
# rust-toolchain.toml is deliberately not copied: the image's own toolchain is used as is.
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY resources ./resources
# mirage-server embeds web/dist at compile time (see crates/mirage-server/build.rs).
COPY --from=web /web/dist ./web/dist
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/usr/local/cargo/git,sharing=locked \
    --mount=type=cache,id=mirage-target-${TARGETARCH},target=/src/target,sharing=locked \
    cargo build --release --locked -p mirage-cli \
 && mkdir -p /out \
 && cp target/release/mirage /out/mirage

# ---------------------------------------------------------------------------------------------
# `mirage` prebuilt by the release workflow.
# ---------------------------------------------------------------------------------------------
FROM scratch AS binary-prebuilt
ARG TARGETARCH
COPY dist/docker/linux-${TARGETARCH}/mirage /out/mirage

FROM binary-${BINARY_SOURCE} AS binary

# ---------------------------------------------------------------------------------------------
# Root filesystem skeleton: the unprivileged user, and a /data directory it owns. Built on the
# build platform with plain file operations, so multi-arch builds need no emulation.
# ---------------------------------------------------------------------------------------------
FROM --platform=$BUILDPLATFORM alpine:3 AS rootfs
RUN mkdir -p /rootfs/etc /rootfs/data /rootfs/tmp \
 && echo 'mirage:x:65532:65532:Mirage:/data:/sbin/nologin' > /rootfs/etc/passwd \
 && echo 'mirage:x:65532:' > /rootfs/etc/group \
 && chmod 0750 /rootfs/data \
 && chmod 1777 /rootfs/tmp

# ---------------------------------------------------------------------------------------------
# Final image.
# ---------------------------------------------------------------------------------------------
FROM scratch

COPY --from=rootfs /rootfs/etc/ /etc/
COPY --from=rootfs /rootfs/tmp/ /tmp/
# A named volume mounted on /data is initialised from this directory, ownership included.
# Bind mounts keep the host's ownership: make the host directory writable by uid 65532, or run
# the container with `--user <uid>:<gid>` of the directory's owner.
COPY --from=rootfs --chown=65532:65532 /rootfs/data/ /data/
COPY --from=binary --chmod=0755 /out/mirage /usr/local/bin/mirage

ENV PATH=/usr/local/bin \
    MIRAGE_DATA_DIR=/data

USER 65532:65532
WORKDIR /data
VOLUME ["/data"]
EXPOSE 8080

# `mirage status` finds the running instance through /data/instance.json and queries its API
# with the token stored there: it succeeds only when the server answers authenticated requests.
HEALTHCHECK --interval=30s --timeout=10s --start-period=30s --start-interval=2s --retries=3 \
    CMD ["/usr/local/bin/mirage", "--color", "never", "status"]

# On SIGTERM Mirage sends `stopped` announces before exiting (up to ~15 s): give it time with
# `docker run --stop-timeout 30` / compose `stop_grace_period: 30s`.
STOPSIGNAL SIGTERM

ENTRYPOINT ["/usr/local/bin/mirage"]
# Web UI on all interfaces of the container. The token comes from MIRAGE_TOKEN or
# MIRAGE_TOKEN_FILE (a random one is generated and printed at startup otherwise), the optional
# path prefix from MIRAGE_PATH_PREFIX, the peer port from MIRAGE_PEER_PORT, the accepted host
# names from MIRAGE_ALLOWED_HOSTS (any by default, since the bind address is not loopback).
CMD ["serve", "--bind", "0.0.0.0:8080"]

ARG VERSION=dev
ARG REVISION=unknown
LABEL org.opencontainers.image.title="Mirage" \
      org.opencontainers.image.description="Emulates real BitTorrent clients towards trackers and reports a believable upload, without transferring any data." \
      org.opencontainers.image.licenses="Apache-2.0" \
      org.opencontainers.image.source="https://github.com/codeugo/mirage" \
      org.opencontainers.image.version="${VERSION}" \
      org.opencontainers.image.revision="${REVISION}"
