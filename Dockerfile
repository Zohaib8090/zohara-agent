# Zohara Agent server for Render. Only the server and zo-mcp are built: the desktop app (zohara-agent) needs GTK and is not part of this image.
# zo-mcp is the program Claude Code connects to; zo-server looks for it next to itself.
FROM rust:1-bookworm AS build
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p zo-server -p zo-mcp

# The live preview (a Zohara Agent Beta feature, docs/PREVIEW.md) runs projects in the browser with vivari (MIT, by Duc Trung Mai).
# Its files are fetched here at a pinned release: the SDK from npm, and the runtime packs (npm, yarn, pnpm, corepack, SQLite, Pyodide)
# built by vivari's own scripts from the same release's commit. A failure here never stops the server's build: the preview page then
# says it is not installed. To move to a newer vivari, change both values together (the npm version and its release commit).
FROM node:22-bookworm AS vivari
ARG VIVARI_VERSION=1.14.2
ARG VIVARI_COMMIT=5c3fd771b101eca9796dd4f4fc39a8166393ea41
WORKDIR /vv
RUN mkdir -p out/sdk out/vendor out/origin \
    && ( npm pack "@vivari/core@${VIVARI_VERSION}" --silent && tar -xzf "vivari-core-${VIVARI_VERSION}.tgz" && cp -r package/dist/. out/sdk/ \
         || echo "vivari: the SDK was not fetched" ) \
    && ( git init -q src && cd src \
         && git fetch -q --depth 1 https://github.com/maitrungduc1410/vivari.git "${VIVARI_COMMIT}" && git checkout -q FETCH_HEAD \
         && cp packages/studio/public/sw.js packages/studio/public/__vv-bridge.html packages/studio/public/__vv-preview-boot.html /vv/out/origin/ \
         && for s in npm yarn pnpm corepack sqlite pyodide; do VV_VENDOR_DIR="/tmp/vv-$s" node "scripts/vendor-$s.mjs" || echo "vivari: the $s pack failed"; done \
         && cp -r packages/studio/public/vendor/. /vv/out/vendor/ \
         || echo "vivari: the runtime files were not built" ) \
    && rm -rf src package vivari-core-*.tgz /tmp/vv-* /root/.npm

# The Node image already has node and npm (Debian's own npm package pulls in about 400 packages).
FROM node:22-bookworm-slim
# ca-certificates: HTTPS to the model providers and Firestore. git, ssh: tools the AI uses. tini: a small init. claude-code: Claude Code mode.
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl git openssh-client tini \
    && npm install -g @anthropic-ai/claude-code \
    && npm cache clean --force \
    && rm -rf /var/lib/apt/lists/* /root/.npm
# A normal user (not root). Everything the service writes goes under paths this user owns:
# data and config under HOME, and the socket in a short XDG_RUNTIME_DIR (unix socket paths are limited to about 100 characters).
RUN useradd -m -u 10001 zo && mkdir -p /tmp/zo-run && chown zo:zo /tmp/zo-run && chmod 700 /tmp/zo-run
USER zo
ENV HOME=/home/zo \
    XDG_DATA_HOME=/home/zo/.local/share \
    XDG_CONFIG_HOME=/home/zo/.config \
    XDG_RUNTIME_DIR=/tmp/zo-run
RUN mkdir -p /home/zo/.local/share /home/zo/.config /home/zo/.claude
WORKDIR /home/zo
COPY --from=build /src/target/release/zo-server /src/target/release/zo-mcp /usr/local/bin/
# vivari's files for the live preview (see the stage above and crates/zo-server/src/preview.rs)
COPY --from=vivari /vv/out /usr/local/share/zo-vivari
COPY zo-entrypoint.sh /usr/local/bin/zo-entrypoint.sh
# Render sets PORT and uses healthCheckPath from render.yaml; this line is for running the image anywhere else.
HEALTHCHECK --interval=60s --timeout=5s --start-period=20s CMD curl -fsS "http://127.0.0.1:${PORT:-8787}/healthz" || exit 1
# tini is process 1: it passes the stop signal on, so a redeploy ends the server at once. The entrypoint script gives the secrets to
# zo-server through a pipe and starts tini WITHOUT them in its environment (/proc/1/environ is readable by the same user).
ENTRYPOINT ["sh", "/usr/local/bin/zo-entrypoint.sh"]
CMD ["zo-server"]
