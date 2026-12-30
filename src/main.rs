//! Central server for the SkylineBiz Health Agent.

mod accounts;
mod alerts;
mod app;
mod db;
mod fleet;
mod ingest;
mod owner;
#[cfg(test)]
mod tests;

use app::{App, Rq, Settings};
use axum::body::Body;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{header, HeaderValue, Response, StatusCode};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

const MAX_BODY: usize = 2 * 1024 * 1024;

fn file(path: &str) -> Option<(&'static str, &'static [u8])> {
    Some(match path {
        "/" => ("text/html; charset=utf-8", include_bytes!("../assets/index.html")),
        "/app.js" => ("text/javascript; charset=utf-8", include_bytes!("../assets/app.js")),
        "/style.css" => ("text/css; charset=utf-8", include_bytes!("../assets/style.css")),
        "/icon.svg" => ("image/svg+xml", include_bytes!("../assets/icon.svg")),
        "/chevron.svg" => ("image/svg+xml", include_bytes!("../assets/chevron.svg")),
        _ => return None,
    })
}

fn answer(code: u16, kind: &'static str, body: impl Into<Body>) -> Response<Body> {
    let mut r = Response::new(body.into());
    *r.status_mut() = StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let h = r.headers_mut();
    for (k, v) in [
        (header::CONTENT_TYPE, kind),
        (header::CACHE_CONTROL, "no-store"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::X_FRAME_OPTIONS, "DENY"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::CONTENT_SECURITY_POLICY, "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'"),
    ] {
        h.insert(k, HeaderValue::from_static(v));
    }
    r
}

async fn serve(State(app): State<Arc<App>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, rq: Request) -> Response<Body> {
    let (p, body) = rq.into_parts();
    let path = p.uri.path().to_string();
    let get = p.method == axum::http::Method::GET;
    if get || p.method == axum::http::Method::HEAD {
        if let Some((kind, data)) = file(&path) {
            return answer(200, kind, data);
        }
        if path == "/healthz" {
            return answer(200, "text/plain", "ok");
        }
    }
    let error = |code, text: &str| answer(code, "application/json", serde_json::json!({ "error": text }).to_string());
    if !path.starts_with("/api/") || !(get || p.method == axum::http::Method::POST) {
        return error(404, "Not found.");
    }
    let head = |k: &str| p.headers.get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    // The last entry is the one our own proxy added.
    let ip = if app.set.trust_proxy { head("x-forwarded-for").rsplit(',').next().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) } else { None };
    let r = Rq {
        post: !get,
        path,
        query: p.uri.query().unwrap_or("").into(),
        cookie: head("cookie"),
        bearer: head("authorization").strip_prefix("Bearer ").unwrap_or("").into(),
        ours: !head("x-sbha").is_empty(),
        ip: ip.unwrap_or_else(|| peer.ip().to_string()),
        body: match tokio::time::timeout(Duration::from_secs(60), axum::body::to_bytes(body, MAX_BODY)).await {
            Ok(Ok(b)) => b.to_vec(),
            Ok(Err(_)) => return error(413, "The request is too large."),
            Err(_) => return error(408, "The request took too long."),
        },
    };
    match tokio::task::spawn_blocking(move || app.handle(&r)).await {
        Ok(Ok(r)) => {
            let mut a = answer(200, "application/json", r.json.to_string());
            if let Some(c) = r.cookie.and_then(|c| HeaderValue::from_str(&c).ok()) {
                a.headers_mut().insert(header::SET_COOKIE, c);
            }
            a
        }
        Ok(Err(e)) => error(e.0, &e.1),
        Err(_) => error(500, "The server has a problem. Please try again later."),
    }
}

fn background(app: &App) {
    let show = |what: &str, r: Result<(), app::Fail>| {
        if let Err(e) = r {
            eprintln!("{what}: {}", e.1);
        }
    };
    let mut round = 0u64;
    loop {
        show("messages", alerts::deliver(app));
        if round % 6 == 0 {
            show("silence", alerts::silence(app));
        }
        if round % 360 == 0 {
            while db::prune(&app.db(), app.now()).unwrap_or(false) {
                std::thread::sleep(Duration::from_millis(200));
            }
        }
        round += 1;
        std::thread::sleep(Duration::from_secs(10));
    }
}

#[tokio::main]
async fn main() {
    if let Err(e) = start().await {
        eprintln!("Error: {e}");
        std::process::exit(1);
    }
}

async fn start() -> Result<(), String> {
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("sbha-server {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let env = |k: &str, d: &str| std::env::var(k).ok().filter(|v| !v.is_empty()).unwrap_or(d.into());
    let path = env("SBHA_DATABASE", "/data/sbha.db");
    if std::env::args().nth(1).as_deref() == Some("backup") {
        let to = std::env::args().nth(2).ok_or("usage: sbha-server backup FILE")?;
        let _ = std::fs::remove_file(&to);
        let c = db::open(&path).map_err(|e| e.to_string())?;
        return c.execute("VACUUM INTO ?1", [&to]).map(|_| println!("Backup written to {to}")).map_err(|e| e.to_string());
    }
    let db = db::open(&path).map_err(|e| format!("cannot open the database {path}: {e}"))?;
    let app = Arc::new(App::new(Settings::from_env()?, db));
    if let Some(link) = owner::setup_link(&app).map_err(|e| e.1)? {
        println!("\nNo super admin yet. Open this link to create one (valid for 7 days, a restart prints a new one):\n{link}\n");
    }
    for f in [background, alerts::telegram_loop] {
        let a = app.clone();
        std::thread::spawn(move || loop {
            // A bug in one round must not end all alerts.
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&a))).is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_secs(10));
        });
    }
    let bind = env("SBHA_BIND", "0.0.0.0:8080");
    let l = tokio::net::TcpListener::bind(&bind).await.map_err(|e| format!("cannot listen on {bind}: {e}"))?;
    println!("sbha-server {} listens on {bind}, public address {}", env!("CARGO_PKG_VERSION"), app.set.public_url);
    let router = axum::Router::new().fallback(serve).with_state(app).into_make_service_with_connect_info::<SocketAddr>();
    axum::serve(l, router).with_graceful_shutdown(stop()).await.map_err(|e| e.to_string())
}

async fn stop() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut term = signal(SignalKind::terminate()).expect("signals work");
        tokio::select! { _ = term.recv() => {}, _ = tokio::signal::ctrl_c() => {} }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
}
