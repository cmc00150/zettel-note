# Se construye desde la raíz: docker build -f crates/server/Dockerfile .
FROM rust:1-slim-trixie AS build
RUN apt-get update && apt-get install -y --no-install-recommends libsqlite3-dev && rm -rf /var/lib/apt/lists/*
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p zettel-server

FROM debian:trixie-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends libsqlite3-0 tesseract-ocr tesseract-ocr-spa \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 zettel \
 && install -d -o zettel /data
COPY --from=build /src/target/release/zettel-server /usr/local/bin/zettel-server
USER zettel
VOLUME /data
ENV ZETTEL_DB=/data/zettel.db
# UDP: los dispositivos vinculados, cifrado. TCP: HTTP sin cifrar, solo si se arranca con --addr.
EXPOSE 8788/udp 8787
ENTRYPOINT ["zettel-server"]
