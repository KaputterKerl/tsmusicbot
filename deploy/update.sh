#!/usr/bin/env bash
# Weekly: rebuild the image with current yt-dlp and deno, fall back if the bot does not come up.
set -euo pipefail
cd /opt/stack/musicbot
[ -e .off ] && exit 0
docker tag tsmusicbot:latest tsmusicbot:prev
docker build --no-cache --pull -q -t tsmusicbot:latest build
docker compose up -d --force-recreate
sleep 60
if [ "$(docker inspect -f '{{.State.Running}} {{.RestartCount}}' musicbot)" = "true 0" ]; then
  echo "update ok"
  docker image prune -f >/dev/null
else
  echo "update failed, rolling back"
  docker tag tsmusicbot:prev tsmusicbot:latest
  docker compose up -d --force-recreate
  exit 1
fi
