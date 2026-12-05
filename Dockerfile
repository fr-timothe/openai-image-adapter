# syntax=docker/dockerfile:1
# Build a release binary, then copy it into a distroless image (glibc,
# CA certificates, no shell). Builder and runtime share Debian 13.
FROM rust:1-trixie AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock models.json ./
COPY src ./src
RUN cargo build --release --locked \
 && strip target/release/openai-image-adapter

FROM gcr.io/distroless/cc-debian13:nonroot
COPY --from=build /src/target/release/openai-image-adapter /usr/local/bin/openai-image-adapter
ENV PORT=8080
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=5s --start-period=5s --retries=3 \
  CMD ["/usr/local/bin/openai-image-adapter", "healthcheck"]
ENTRYPOINT ["/usr/local/bin/openai-image-adapter"]
