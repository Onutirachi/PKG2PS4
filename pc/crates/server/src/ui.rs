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

/// Carimbo da interface embutida (hash dos arquivos). Vai no `snapshot`: uma página aberta que vê um
/// carimbo diferente depois de reconectar está com a interface velha e se recarrega.
pub(crate) fn build_id() -> &'static str {
    static ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ID.get_or_init(|| {
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        for part in [INDEX, CSS, JS, ICON] {
            h.update(part.as_bytes());
            h.update([0]);
        }
        hex::encode(&h.finalize()[..8])
    })
}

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
