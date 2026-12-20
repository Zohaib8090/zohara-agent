# Live preview (Zohara Agent Beta)

When Zohara Agent builds a website or web app in a web chat, a **Preview** button under its answer runs the project in a
**Preview tab** of the person's own browser, like Bolt or Lovable. It is a beta feature: it shows only after the person turns on
**Settings > Zohara Agent Beta** (kept in that browser, off by default).

## How it works

1. With the beta feature on, the web page sends `"preview": true` with each message. The server then adds the `LIVE PREVIEW`
   section (`WEB_PREVIEW` in `crates/zo-core/src/ai/agent.rs`) to the model's instructions: write the project as code blocks whose
   first line names the file (```` ```html file=index.html ````), pick the simplest stack that fits (plain HTML, Vite, Next.js,
   a small Node server), and say plainly what cannot run in a browser (database servers, Docker, PHP/Go/Java backends, secrets) and
   that it needs a deploy, their VPS or their Zohara OS computer.
2. The page finds those blocks (`fileOf` / `projectFiles` in `web/index.html`). Preview collects the files of the chat up to that
   answer (later ones replace earlier ones), stores them in `localStorage` (`zo-preview-project`) and opens `/preview`, or updates
   an open Preview tab through `BroadcastChannel("zo-preview")`.
3. `/preview` (`web/preview.html`) runs them with **vivari** (MIT, <https://github.com/maitrungduc1410/vivari>): Node.js, real
   npm/yarn/pnpm and CPython (Pyodide) in the browser. No package.json: a tiny static server. With one: `npm install`, then the
   `dev` (or `start`) script. `--turbopack` is taken off a Next.js script (Turbopack cannot run in a browser). Errors go to a
   terminal pane, and **Ask Zohara to fix** puts them in the chat's message box.

Nothing of a project runs on the server.

## Two origins

* **The app's origin** serves `/preview`, vivari's SDK (`/preview/vivari/...`) and its runtime packs (`/vendor/...`, fetched by
  vivari's kernel from the root of the origin). Only `/preview` is cross-origin isolated (COOP `same-origin`, COEP
  `require-corp`): vivari needs `SharedArrayBuffer`. The rest of the app cannot be isolated because Google sign-in is a popup.
* **The preview origin** (`ZO_PREVIEW_ORIGIN`) shows the running site (vivari's "mode B"). Generated code runs there, never on
  the app's origin, so it cannot read anybody's sign-in. On that host the server answers only vivari's `sw.js`,
  `__vv-bridge.html` and `__vv-preview-boot.html` (and `/healthz`); the app and the API are not found there.

vivari would also like a service worker at `/sw.js` on the app's origin (for "open in new tab"). That path is the app's own
worker, so registering it changes nothing; pop-out tabs are simply not offered.

## Setting it up (owner)

1. Make a second DuckDNS name (for example `zohara-preview`) with the same IP as `zohara-agent`.
2. Render > the service > Settings > Custom Domains: add `zohara-preview.duckdns.org`.
3. Render > Environment: `ZO_PREVIEW_ORIGIN=https://zohara-preview.duckdns.org`.
   Never use the app's own address, and not `zo-ai-server.onrender.com` (older installs still use it for the app).

The Docker build fetches vivari at a pinned release (`VIVARI_VERSION` and `VIVARI_COMMIT` in the `Dockerfile`) into
`/usr/local/share/zo-vivari` (`sdk/`, `vendor/`, `origin/`; another folder with `ZO_VIVARI_DIR`). If that step fails the server
still builds, and the Preview tab says the preview is not installed; plain HTML sites then still show in a simple sandboxed frame.

## Limits

* Chrome or Edge on a computer works best. Phones and Safari are untested.
* The first start downloads the runtime (several MB) and the project's packages; vivari caches them in the browser after that.
* vivari is young (first release July 2026, one maintainer). Pin upgrades and try a Vite and a Next.js project before moving the pin.
* Licence: vivari is MIT with no usage fee. StackBlitz WebContainers were tried first and dropped: their terms need a paid licence
  for production use in a commercial setting.
