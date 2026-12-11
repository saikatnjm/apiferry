# Builds the team server image from source: the web UI and the server, one small binary.
# Most people don't need this: every release publishes ready-made images (amd64 and arm64):
#   docker run -d --name apiferry -p 8080:8080 -v apiferry-data:/data ghcr.io/saikatnjm/apiferry
# To build your own:
#   docker build -t apiferry .
#   docker run -d --name apiferry -p 8080:8080 -v apiferry-data:/data apiferry
#   docker logs apiferry          # the setup code for the admin account
FROM rust:1-bookworm AS build
RUN rustup target add wasm32-unknown-unknown \
 && cargo install wasm-bindgen-cli --version 0.2.130 --locked \
 && apt-get update && apt-get install -y --no-install-recommends binaryen && rm -rf /var/lib/apt/lists/*
WORKDIR /src
COPY . .
RUN ./scripts/build-web.sh && cargo build --release -p apiferry-server

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/*
COPY --from=build /src/target/release/apiferry-server /usr/local/bin/apiferry-server
ENV APIFERRY_DATA=/data APIFERRY_PORT=8080
VOLUME /data
EXPOSE 8080
CMD ["apiferry-server"]
