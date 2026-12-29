#!/usr/bin/env bash
# Run on the PC after build.sh. The server is reached with "ssh $TSBOT_HOST".
# Secrets are read from $TSBOT_SECRETS (default: ~/tsmusicbot-secrets):
#   server-password  required if the config names it, otherwise an empty file
#   cookies.txt      optional YouTube cookies in Netscape format
set -euo pipefail
cd "$(dirname "$0")/.."
host=${TSBOT_HOST:?set TSBOT_HOST to the SSH target, for example user@server}
secrets=${TSBOT_SECRETS:-$HOME/tsmusicbot-secrets}
testbin=target/container/testbin
[ -x target/deploy/tsmusicbot ] && [ -x "$testbin" ] || { echo "run deploy/build.sh first"; exit 1; }
[ -f deploy/config.toml ] || { echo "copy deploy/config.example.toml to deploy/config.toml"; exit 1; }
[ -f "$secrets/server-password" ] || { echo "missing $secrets/server-password"; exit 1; }
optional=()
[ -f deploy/avatar.png ] && optional+=(deploy/avatar.png)
[ -f "$secrets/cookies.txt" ] && optional+=("$secrets/cookies.txt")
ssh "$host" 'rm -rf /tmp/musicbot && mkdir -m 700 /tmp/musicbot /tmp/musicbot/build'
scp -q target/deploy/Dockerfile target/deploy/tsmusicbot "$host":/tmp/musicbot/build/
scp -q "$testbin" deploy/compose.yaml deploy/config.toml deploy/update.sh deploy/install.remote.sh \
  deploy/tsmusicbot-update.service deploy/tsmusicbot-update.timer \
  "$secrets/server-password" "${optional[@]}" "$host":/tmp/musicbot/
ssh -t "$host" 'sudo bash /tmp/musicbot/install.remote.sh'
