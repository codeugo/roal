# syntax=docker/dockerfile:1

# `source` (compile in the image) or `prebuilt` (release workflow: dist/docker/linux-$TARGETARCH/roal).
ARG BINARY_SOURCE=source

FROM --platform=$BUILDPLATFORM node:24-alpine AS web
WORKDIR /web
COPY web/package.json web/package-lock.json ./
RUN --mount=type=cache,target=/root/.npm,sharing=locked \
    npm ci --no-audit --no-fund
COPY web/ ./
RUN npm run build

# Alpine's host target is musl, statically linked by default.
FROM rust:1-alpine AS binary-source
ARG TARGETARCH
RUN apk add --no-cache musl-dev
WORKDIR /src
# rust-toolchain.toml is deliberately not copied: the image's toolchain is used as is.
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY resources ./resources
# roal-server embeds web/dist at compile time.
COPY --from=web /web/dist ./web/dist
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/usr/local/cargo/git,sharing=locked \
    --mount=type=cache,id=roal-target-${TARGETARCH},target=/src/target,sharing=locked \
    cargo build --release --locked -p roal-cli \
 && mkdir -p /out \
 && cp target/release/roal /out/roal

FROM scratch AS binary-prebuilt
ARG TARGETARCH
COPY dist/docker/linux-${TARGETARCH}/roal /out/roal

FROM binary-${BINARY_SOURCE} AS binary

# Plain file operations on the build platform, so multi-arch builds need no emulation.
FROM --platform=$BUILDPLATFORM alpine:3 AS rootfs
RUN mkdir -p /rootfs/etc /rootfs/data /rootfs/tmp \
 && echo 'roal:x:65532:65532:ROAL:/data:/sbin/nologin' > /rootfs/etc/passwd \
 && echo 'roal:x:65532:' > /rootfs/etc/group \
 && chmod 0750 /rootfs/data \
 && chmod 1777 /rootfs/tmp

FROM scratch

COPY --from=rootfs /rootfs/etc/ /etc/
COPY --from=rootfs /rootfs/tmp/ /tmp/
# Named volumes inherit this ownership; bind mounts must be writable by uid 65532.
COPY --from=rootfs --chown=65532:65532 /rootfs/data/ /data/
COPY --from=binary --chmod=0755 /out/roal /usr/local/bin/roal

ENV PATH=/usr/local/bin \
    ROAL_DATA_DIR=/data

USER 65532:65532
WORKDIR /data
VOLUME ["/data"]
EXPOSE 8080

# Succeeds only when the server answers authenticated requests (token from /data/instance.json).
HEALTHCHECK --interval=30s --timeout=10s --start-period=30s --start-interval=2s --retries=3 \
    CMD ["/usr/local/bin/roal", "--color", "never", "status"]

# `stopped` announces take up to ~15 s: use a stop timeout of 30 s.
STOPSIGNAL SIGTERM

ENTRYPOINT ["/usr/local/bin/roal"]
CMD ["serve", "--bind", "0.0.0.0:8080"]

ARG VERSION=dev
ARG REVISION=unknown
LABEL org.opencontainers.image.title="ROAL" \
      org.opencontainers.image.description="Emulates real BitTorrent clients towards trackers and reports a believable upload, without transferring any data." \
      org.opencontainers.image.licenses="Apache-2.0" \
      org.opencontainers.image.source="https://github.com/codeugo/roal" \
      org.opencontainers.image.version="${VERSION}" \
      org.opencontainers.image.revision="${REVISION}"
