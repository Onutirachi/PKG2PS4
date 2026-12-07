//! Interface web, embutida no executável (HTML/CSS/JS sem etapa de build).
//!
//! Sem cache no navegador (`no-cache`): uma versão nova do executável vale ao recarregar a página.

use axum::Router;
use axum::http::header;
use axum::response::IntoResponse;
use axum::routing::get;

const INDEX: &str = include_str!("../ui/index.html");
const CSS: &str = include_str!("../ui/app.css");
const JS: &str = include_str!("../ui/app.js");
const ICON: &str = include_str!("../ui/icon.svg");

fn page(kind: &'static str, body: &'static str) -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, kind),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        body,
    )
}

pub(crate) fn router<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route(
            "/",
            get(|| async { page("text/html; charset=utf-8", INDEX) }),
        )
        .route(
            "/app.css",
            get(|| async { page("text/css; charset=utf-8", CSS) }),
        )
        .route(
            "/app.js",
            get(|| async { page("text/javascript; charset=utf-8", JS) }),
        )
        .route("/icon.svg", get(|| async { page("image/svg+xml", ICON) }))
}
