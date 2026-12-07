# Self-contained image: builds the web UI and the server, ships one small binary.
#   docker build -t apiferry .
#   docker run -d -p 8080:8080 -v apiferry-data:/data --name apiferry apiferry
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
