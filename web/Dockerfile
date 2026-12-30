# Beebeeb Pass web vault. Build context: the pass repo ROOT.
#   docker build -f web/Dockerfile --build-arg BB_API_URL=https://api.beebeeb.io/api -t beebeeb-pass-web .
FROM rust:1.91-bookworm AS wasm
RUN rustup target add wasm32-unknown-unknown \
 && cargo install wasm-pack --locked --version 0.13.1
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY desktop ./desktop
RUN CARGO_PROFILE_RELEASE_LTO=fat CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 wasm-pack build crates/beebeeb-pass-wasm --release --target web

FROM oven/bun:1 AS web
WORKDIR /src
COPY . ./
COPY --from=wasm /src/crates/beebeeb-pass-wasm/pkg ./crates/beebeeb-pass-wasm/pkg
WORKDIR /src/web
RUN bun install --frozen-lockfile
ARG BB_API_URL=https://api.beebeeb.io/api
ENV BB_API_URL=$BB_API_URL
ENV BB_RELEASE=1
RUN bun run build

FROM nginxinc/nginx-unprivileged:1.27-alpine
COPY web/nginx.conf /etc/nginx/conf.d/default.conf
COPY --from=web /src/web/dist /usr/share/nginx/html
EXPOSE 8080
