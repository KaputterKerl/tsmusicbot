# tsmusicbot: a music bot for TeamSpeak 6

A small, self-hosted **TeamSpeak 6 music bot** that plays YouTube and YouTube Music and
is controlled by chat commands. It connects as a normal client, so it needs no
TeamSpeak client installation, no virtual desktop and no web interface, and it opens no
ports.

- Written in Rust; about 10 MB of memory while idle
- Queue, search, playlists, adjustable volume, avatar
- Runs in a locked down Docker container next to your server
- Updates `yt-dlp` weekly and rolls back if the bot does not start

Developed and used with a TeamSpeak 6 server in Docker. The bot answers in **German**.

## Commands

Write them in the bot's channel or send them as a private message.

| Command | Effect |
| --- | --- |
| `!y <link>` (`!yt`) | Play a video or playlist, or add it to the queue |
| `!ys <term>`, then `!1` to `!5` | Search and pick a result |
| `!yp <link or ID>` | Add a whole playlist (up to 200 tracks) |
| `!q`, `!np` | Show the queue, show the current track |
| `!skip` (`!next`), `!stop` | Next track, stop and empty the queue |
| `!remove <n>`, `!shuffle`, `!clear` | Edit the queue |
| `!vol [0-100]` | Show or set the volume; the setting is remembered |
| `!yh` | Help |

YouTube and YouTube Music links are accepted. Live streams and videos longer than
three hours are skipped. Everyone who can write to the bot can control it.

## Requirements

- On your PC: `podman`, `ssh`, `scp`
- On the server: Linux (x86_64) with Docker and Compose
- A TeamSpeak server in a Docker network called `teamspeak_ts`
  (change the name in `deploy/compose.yaml` and `deploy/install.remote.sh` if yours differs)

## Install

```sh
cp deploy/config.example.toml deploy/config.toml   # then edit it
mkdir -m 700 ~/tsmusicbot-secrets
(umask 077; read -rs -p "Server password: " p && echo "$p" > ~/tsmusicbot-secrets/server-password)

deploy/build.sh                          # builds the binary in a container
TSBOT_HOST=user@server deploy/install.sh # asks for the sudo password on the server
```

The installer first checks that YouTube can be reached from the server and installs
nothing if it cannot. A systemd timer rebuilds the image every Sunday to pick up new
`yt-dlp` releases and falls back to the previous image if the bot does not start.
`touch /opt/stack/musicbot/.off` disables that.

Give the bot a server group that may join your channel, write messages and set an
avatar.

### YouTube cookies

YouTube often asks servers in data centres to sign in ("Sign in to confirm you're not a
bot"). Cookies of a logged-in account help. They are optional: try without first, the
installer tells you whether YouTube works.

**Use a throwaway Google account, never your main one.** The exported file is a
logged-in session, and YouTube may ban the account.

1. Install a cookie export extension that writes the **Netscape format**, for example
   "Get cookies.txt LOCALLY" (Chrome, Firefox) or "cookies.txt" (Firefox). Check what
   an extension does before you trust it with your cookies.
2. Allow the extension in private windows (in the extension settings).
3. Open a **new private window** and log in to youtube.com with the throwaway account.
4. In the **same tab**, open `https://www.youtube.com/robots.txt`.
5. Export the cookies of the current site (`youtube.com` only, not all cookies).
6. **Close the private window** and do not use that session again. Otherwise YouTube
   renews the cookies in the browser and your export stops working.
7. Put the file in place and protect it:

```sh
mv ~/Downloads/www.youtube.com_cookies.txt ~/tsmusicbot-secrets/cookies.txt
chmod 600 ~/tsmusicbot-secrets/cookies.txt
```

The name of the downloaded file may differ. Then run `deploy/install.sh` again. When the
cookies expire, repeat these steps. More background:
[yt-dlp wiki on YouTube cookies](https://github.com/yt-dlp/yt-dlp/wiki/Extractors#exporting-youtube-cookies).

## Security

The container runs without root, with a read-only file system, no capabilities and
memory and CPU limits. Links from the chat are never passed on: only the video or
playlist ID is taken from them.

## Development

```sh
deploy/test.sh   # clippy and unit tests in a container
```

Tests marked `ignored` need network access, `yt-dlp` and `ffmpeg`.

## Notes

Downloading from YouTube may violate its terms of service. Use at your own risk and
only for content you are allowed to play.

## License

[MIT](LICENSE). Uses [tsclientlib](https://github.com/ReSpeak/tsclientlib), `yt-dlp`
and `ffmpeg`.
