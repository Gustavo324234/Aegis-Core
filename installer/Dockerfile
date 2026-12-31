FROM debian:bookworm-slim

RUN apt-get update && apt-get install -y --no-install-recommends curl && rm -rf /var/lib/apt/lists/* \
    && groupadd -r aegis && useradd -r -g aegis -d /data -s /usr/sbin/nologin aegis \
    && mkdir -p /data && chown -R aegis:aegis /data

# Assuming binaries and assets are provided in the context or build stage
# For a production image, these would be copied from a builder stage or downloaded
COPY ank-server /usr/local/bin/ank-server
COPY ui-dist/   /usr/share/aegis/ui/

ENV UI_DIST_PATH=/usr/share/aegis/ui
# Release binary requires a plugin signer key. Server will automatically
# generate a local keypair inside the data directory on first boot.
EXPOSE 8000 50051

USER aegis

ENTRYPOINT ["ank-server"]
