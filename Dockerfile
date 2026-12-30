FROM rust:1-alpine AS build
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src src
COPY assets assets
RUN cargo build --release --locked

FROM alpine:3
RUN apk add --no-cache ca-certificates && adduser -D -u 10001 sbha && mkdir /data && chown sbha /data && chmod 700 /data
COPY --from=build /src/target/release/sbha-server /usr/local/bin/sbha-server
USER sbha
VOLUME /data
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=5s CMD wget -q -O /dev/null http://127.0.0.1:8080/healthz || exit 1
CMD ["sbha-server"]
