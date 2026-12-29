# Runtime image. The bot binary is built separately (build.sh) and copied in.
# Rebuilding with --no-cache picks up the latest yt-dlp and deno releases.
FROM docker.io/library/debian:trixie-slim
RUN set -eu; \
    apt-get update; \
    apt-get install -y --no-install-recommends ca-certificates curl ffmpeg libopus0 python3 unzip; \
    cd /tmp; \
    base=https://github.com/yt-dlp/yt-dlp/releases/latest/download; \
    curl -fsSLO "$base/yt-dlp"; curl -fsSLO "$base/SHA2-256SUMS"; \
    grep ' yt-dlp$' SHA2-256SUMS | sha256sum -c -; \
    install -m 755 yt-dlp /usr/local/bin/yt-dlp; \
    base=https://github.com/denoland/deno/releases/latest/download; \
    zip=deno-x86_64-unknown-linux-gnu.zip; \
    curl -fsSLO "$base/$zip"; curl -fsSLO "$base/$zip.sha256sum"; \
    sha256sum -c "$zip.sha256sum"; \
    unzip -q "$zip" -d /usr/local/bin; \
    apt-get purge -y --auto-remove curl unzip; \
    rm -rf /var/lib/apt/lists/* /tmp/*
RUN useradd --system --uid 10001 --no-create-home bot
COPY tsmusicbot /usr/local/bin/tsmusicbot
USER 10001:10001
ENV HOME=/tmp XDG_CACHE_HOME=/tmp/cache DENO_DIR=/tmp/deno
ENTRYPOINT ["/usr/local/bin/tsmusicbot", "/config/config.toml"]
