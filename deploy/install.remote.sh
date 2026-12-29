#!/usr/bin/env bash
# Runs as root on the server, started by install.sh.
set -euo pipefail
umask 077
src=/tmp/musicbot
dst=/opt/stack/musicbot
trap 'rm -rf "$src"' EXIT

# The Docker network of the TeamSpeak server, see compose.yaml.
docker network inspect teamspeak_ts >/dev/null
chmod 755 "$src/build/tsmusicbot"
docker build --pull -q -t tsmusicbot:latest "$src/build"

# YouTube often blocks data centre addresses, so test before installing anything.
chmod 755 "$src/testbin"
youtube_test() {
  docker run --rm --read-only --tmpfs /tmp:size=200m --cap-drop ALL --security-opt no-new-privileges \
    -v "$src/testbin:/testbin:ro" "$@" --entrypoint /testbin tsmusicbot:latest --ignored streams_a_real_video
}
cookies=no
if [ -f "$src/cookies.txt" ]; then
  chown 10001:10001 "$src/cookies.txt"
  if youtube_test -v "$src/cookies.txt:/cookies.txt:ro" -e TEST_COOKIES=/cookies.txt; then
    cookies=yes
  else
    echo "== Test with cookies failed, trying without"
  fi
fi
if [ $cookies = no ]; then
  youtube_test || { echo "ABORT: YouTube blocks this server, nothing installed"; exit 1; }
fi
echo "== YouTube works, cookies used: $cookies"

mkdir -p "$dst/config" "$dst/data" "$dst/build"
install -m 644 "$src"/build/* "$dst/build/"
chmod 755 "$dst/build/tsmusicbot"
install -m 600 "$src/compose.yaml" "$dst/compose.yaml"
install -m 700 "$src/update.sh" "$dst/update.sh"
install -m 600 "$src/config.toml" "$src/server-password" "$dst/config/"
if [ -f "$src/avatar.png" ]; then
  install -m 600 "$src/avatar.png" "$dst/config/avatar.png"
fi
if [ $cookies = yes ]; then
  install -m 600 "$src/cookies.txt" "$dst/config/cookies.txt"
fi
chown -R 10001:10001 "$dst/config" "$dst/data"
install -m 644 "$src"/tsmusicbot-update.* /etc/systemd/system/

cd "$dst"
docker compose up -d --force-recreate
systemctl daemon-reload
systemctl enable --now tsmusicbot-update.timer
sleep 20
docker inspect -f 'running={{.State.Running}} restarts={{.RestartCount}}' musicbot
docker logs --tail 15 musicbot 2>&1 | grep -v Resend
