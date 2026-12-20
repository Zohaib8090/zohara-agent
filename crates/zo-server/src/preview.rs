//! The live preview (`/preview`): it runs a project that the agent wrote in a chat (an HTML site, Vite, Next.js, Express, Python)
//! in the person's own browser with vivari (MIT, https://github.com/maitrungduc1410/vivari: Node, npm and CPython in the browser),
//! and shows it in a frame. Nothing of the project runs on this server.
//!
//! Two origins (see docs/PREVIEW.md):
//! * The app's own origin serves the preview page, vivari's SDK (`/preview/vivari/...`) and its runtime files (`/vendor/...`; the
//!   kernel fetches them from the root of the page's origin). The preview page, and only it, is cross-origin isolated (COOP
//!   `same-origin`, COEP `require-corp`): vivari needs SharedArrayBuffer, and the rest of the app cannot be isolated because its
//!   Google sign-in is a popup.
//! * A second origin, `ZO_PREVIEW_ORIGIN` (its own site, for example another DuckDNS name pointed at this service), shows the
//!   running project. The generated site's code runs there and never on the app's origin, so it cannot read anyone's sign-in.
//!   On that host this server answers only vivari's service worker and its two small pages; everything else (the app, the API) is
//!   not found there.
//!
//! The vivari files are not in this repository: the Dockerfile fetches them at a pinned version into `ZO_VIVARI_DIR`
//! (`sdk/`, `vendor/`, `origin/`). Without them the page says that the preview is not installed on this server.

use crate::{header, send_response, App};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use tiny_http::{Request, Response};

const PAGE: &str = include_str!("../web/preview.html");
const ORIGIN_SLOT: &str = "__PREVIEW_ORIGIN__";
const DEFAULT_DIR: &str = "/usr/local/share/zo-vivari";

/// The page's own policy: its inline script and the SDK from this origin; frames from the preview origin; `https:` for scripts,
/// styles, fonts and pictures only matters for the fallback view of a plain HTML site, which runs in a sandboxed frame without
/// this origin and inherits this policy.
pub const PREVIEW_CSP: &str = "default-src 'self'; \
script-src 'self' 'unsafe-inline' 'wasm-unsafe-eval' https:; \
style-src 'self' 'unsafe-inline' https:; \
font-src 'self' data: https:; \
img-src 'self' data: blob: https:; \
media-src 'self' data: blob: https:; \
connect-src 'self' https: wss:; \
frame-src https: blob:; child-src https: blob:; \
worker-src 'self' blob:; manifest-src 'self'; \
object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'self'";

/// The second origin, from `ZO_PREVIEW_ORIGIN` (https, no path), read once.
pub fn preview_origin() -> Option<&'static str> {
    static O: OnceLock<Option<String>> = OnceLock::new();
    O.get_or_init(|| {
        let raw = std::env::var("ZO_PREVIEW_ORIGIN").unwrap_or_default();
        let Some(o) = clean_origin(&raw) else {
            if !raw.trim().is_empty() {
                eprintln!("zo-server: ZO_PREVIEW_ORIGIN is not usable: it must be only https:// and a second host name, for example https://zohara-preview.duckdns.org (no path, no list). The preview origin is off.");
            }
            return None;
        };
        // the app's own address can never be the preview's: every page of the app would answer as the preview
        let app = crate::devicelogin::salvage_public_base(&std::env::var("ZO_PUBLIC_URL").unwrap_or_default());
        if host_of(&o) == host_of(&app) {
            eprintln!("zo-server: ZO_PREVIEW_ORIGIN is the app's own address; it must be a second name (see docs/PREVIEW.md). The preview origin is off.");
            return None;
        }
        Some(o)
    }).as_deref()
}

/// `https://name[:port]` and nothing else; `http://localhost...` is allowed for a local test.
pub fn clean_origin(s: &str) -> Option<String> {
    let s = s.trim().trim_end_matches('/');
    let rest = s.strip_prefix("https://").or_else(|| s.strip_prefix("http://").filter(|r| r.starts_with("localhost") || r.starts_with("127.0.0.1")))?;
    let ok = !rest.is_empty() && rest.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'));
    ok.then(|| s.to_string())
}

/// The host part (with port) of an origin, lower case.
fn host_of(origin: &str) -> String {
    origin.split("://").nth(1).unwrap_or("").to_ascii_lowercase()
}

/// Is this request for the preview origin? Decided by its Host header.
pub fn is_preview_host(req: &Request) -> bool {
    match (preview_origin(), crate::get_header(req, "Host")) {
        (Some(o), Some(h)) => h.trim().eq_ignore_ascii_case(&host_of(o)),
        _ => false,
    }
}

fn dir() -> PathBuf {
    PathBuf::from(std::env::var("ZO_VIVARI_DIR").ok().filter(|d| !d.trim().is_empty()).unwrap_or_else(|| DEFAULT_DIR.into()))
}

/// Paths of the app's origin that this module answers.
pub fn serves(path: &str) -> bool {
    path == "/preview" || path == "/preview/" || path.starts_with("/preview/vivari/") || path.starts_with("/vendor/")
}

/// A file under `base` named by `rel`: plain names only (no "..", no empty parts, no percent escapes, no backslash), and it must
/// really be inside `base` once links are resolved.
pub fn safe_file(base: &Path, rel: &str) -> Option<PathBuf> {
    if rel.is_empty() || rel.len() > 300 || rel.contains(['\\', '%', '\0']) || rel.split('/').any(|p| p.is_empty() || p == "." || p == ".." || p.starts_with('.')) {
        return None;
    }
    let base = base.canonicalize().ok()?;
    let f = base.join(rel).canonicalize().ok()?;
    (f.starts_with(&base) && f.is_file()).then_some(f)
}

pub fn content_type(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase().as_str() {
        "js" | "mjs" | "cjs" => "text/javascript; charset=utf-8",
        "json" | "map" => "application/json",
        "wasm" => "application/wasm",
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "txt" | "md" => "text/plain; charset=utf-8",
        "svg" => "image/svg+xml",
        "py" => "text/x-python; charset=utf-8",
        // .bin (gzip inside, on purpose not named .gz), .zip, .whl, .tar and anything else: bytes, never a Content-Encoding
        _ => "application/octet-stream",
    }
}

fn file_response(f: &Path, cache: &str) -> Option<Response<std::fs::File>> {
    let file = std::fs::File::open(f).ok()?;
    Some(Response::from_file(file).with_header(header("Content-Type", content_type(f))).with_header(header("Cache-Control", cache)))
}

fn not_found(app: &App, req: Request) {
    crate::text(app, req, 404, "not found")
}

/// The preview page, with the preview origin filled in ("" when it is not set: the page then says so).
pub fn page_for(origin: Option<&str>) -> String {
    PAGE.replace(ORIGIN_SLOT, origin.unwrap_or(""))
}

/// Answers on the app's origin: the page, the SDK and the runtime files.
pub fn serve(app: &App, req: Request, path: &str) {
    if path == "/preview" || path == "/preview/" {
        let installed = safe_file(&dir().join("sdk"), "index.js").is_some();
        let body = page_for(preview_origin()).replace("__VIVARI_INSTALLED__", if installed { "true" } else { "false" });
        // isolated only where the full sandbox can run (a preview origin, in a tab of its own): inside the chat's side panel, or with
        // no preview origin, the page shows the quick preview, and isolation would only block the pictures of the sites it shows
        let embed = req.url().split_once('?').is_some_and(|(_, q)| q.split('&').any(|kv| kv == "embed=1" || kv.starts_with("embed=1") || kv == "embed"));
        let isolate = preview_origin().is_some() && !embed;
        let mut r = Response::from_string(body)
            .with_header(header("Content-Type", "text/html; charset=utf-8"))
            .with_header(header("Cache-Control", "no-cache"))
            .with_header(header("Content-Security-Policy", PREVIEW_CSP))
            .with_header(header("X-Frame-Options", "SAMEORIGIN"))
            .with_header(header("Cross-Origin-Resource-Policy", "same-origin"))
            .with_header(header("Permissions-Policy", "microphone=(), camera=()"));
        if isolate {
            r = r.with_header(header("Cross-Origin-Opener-Policy", "same-origin")).with_header(header("Cross-Origin-Embedder-Policy", "require-corp"));
        }
        return send_response(app, req, r);
    }
    let (base, rel) = match path.strip_prefix("/preview/vivari/") {
        Some(rel) => (dir().join("sdk"), rel),
        None => (dir().join("vendor"), path.strip_prefix("/vendor/").unwrap_or("")),
    };
    let Some(f) = safe_file(&base, rel) else { return not_found(app, req) };
    // hashed SDK chunks and pinned runtime packs: a day is safe (a new pin is a new deploy, and the names of the chunks change)
    let Some(mut r) = file_response(&f, "public, max-age=86400") else { return not_found(app, req) };
    // the workers are created from these scripts by the isolated page: they must be embeddable there
    r.add_header(header("Cross-Origin-Resource-Policy", "same-origin"));
    r.add_header(header("Cross-Origin-Embedder-Policy", "require-corp"));
    r.add_header(header("X-Content-Type-Options", "nosniff"));
    let _ = req.respond(r);
}

/// Everything on the preview origin: vivari's service worker and its bridge and boot pages, and nothing of the app.
pub fn serve_origin(req: Request, path: &str) {
    let get = matches!(req.method(), tiny_http::Method::Get | tiny_http::Method::Head);
    let name = match path {
        _ if !get => None,
        "/healthz" => {
            let _ = req.respond(Response::from_string("ok"));
            return;
        }
        "/sw.js" => Some("sw.js"),
        "/__vv-bridge.html" => Some("__vv-bridge.html"),
        // a preview opened in a tab of its own before the worker controls it: the boot page registers the worker and reloads
        "/__vv-preview-boot.html" => Some("__vv-preview-boot.html"),
        p if p.starts_with("/preview/") => Some("__vv-preview-boot.html"),
        _ => None,
    };
    let found = name.and_then(|n| safe_file(&dir().join("origin"), n)).and_then(|f| file_response(&f, "no-cache"));
    let Some(mut r) = found else {
        let _ = req.respond(Response::from_string("not found").with_status_code(404).with_header(header("Cache-Control", "no-store")));
        return;
    };
    for (k, v) in [
        ("Cross-Origin-Opener-Policy", "same-origin"),
        ("Cross-Origin-Embedder-Policy", "credentialless"),
        ("Cross-Origin-Resource-Policy", "cross-origin"),
        ("X-Content-Type-Options", "nosniff"),
        ("Referrer-Policy", "no-referrer"),
    ] {
        r.add_header(header(k, v));
    }
    if path == "/sw.js" {
        r.add_header(header("Service-Worker-Allowed", "/"));
    }
    let _ = req.respond(r);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origins_are_checked() {
        assert_eq!(clean_origin(" https://zohara-preview.duckdns.org/ ").as_deref(), Some("https://zohara-preview.duckdns.org"));
        assert_eq!(clean_origin("http://localhost:8788").as_deref(), Some("http://localhost:8788"));
        for bad in ["", "http://example.org", "https://a.org/path", "https://a.org?x", "javascript:alert(1)", "https://"] {
            assert_eq!(clean_origin(bad), None, "{bad}");
        }
        assert_eq!(host_of("https://Zohara-Preview.duckdns.org"), "zohara-preview.duckdns.org");
    }

    #[test]
    fn only_plain_files_inside_the_folder() {
        let d = std::env::temp_dir().join(format!("zo-vivari-test-{}", std::process::id()));
        std::fs::create_dir_all(d.join("sdk/assets")).unwrap();
        std::fs::write(d.join("sdk/index.js"), "x").unwrap();
        std::fs::write(d.join("sdk/assets/kernel.js"), "y").unwrap();
        std::fs::write(d.join("secret.txt"), "no").unwrap();
        let sdk = d.join("sdk");
        assert!(safe_file(&sdk, "index.js").is_some() && safe_file(&sdk, "assets/kernel.js").is_some());
        for bad in ["", "../secret.txt", "assets/../../secret.txt", "/etc/passwd", "assets//kernel.js", "%2e%2e/secret.txt", ".hidden", "assets", "a\\b"] {
            assert!(safe_file(&sdk, bad).is_none(), "{bad}");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_page_and_its_types() {
        assert!(PAGE.contains(ORIGIN_SLOT) && PAGE.contains("__VIVARI_INSTALLED__"));
        let p = page_for(Some("https://zohara-preview.duckdns.org"));
        assert!(!p.contains(ORIGIN_SLOT) && p.contains("\"https://zohara-preview.duckdns.org\""));
        assert!(p.contains("/preview/vivari/index.js") && p.contains("zo-preview-project") && p.contains("BroadcastChannel(\"zo-preview\")"));
        assert!(serves("/preview") && serves("/preview/vivari/assets/kernel-worker-x.js") && serves("/vendor/npm-pack.bin") && !serves("/previews") && !serves("/api/op"));
        assert_eq!(content_type(Path::new("npm-pack.bin")), "application/octet-stream");
        assert_eq!(content_type(Path::new("sqlite3.wasm")), "application/wasm");
        assert!(PREVIEW_CSP.contains("frame-ancestors 'self'") && PREVIEW_CSP.contains("object-src 'none'"));
    }
}
