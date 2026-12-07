//! API da interface: fila de instalação e eventos ao vivo (SSE).
//!
//! A página sempre recebe primeiro a lista completa (`snapshot`) e depois só as mudanças; se perder
//! eventos (conexão lenta), recebe outro `snapshot`. Assim, atualizar, fechar ou reabrir a página nunca
//! perde o progresso.

use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{FromRef, Path, State};
use axum::http::StatusCode;
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use futures_util::Stream;
use pkg2ps4_pkg::{PkgFile, is_secondary_part};
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast::error::RecvError;

use crate::installed::{Installed, InstalledState};
use crate::jobs::{Job, NewJob, Queue, QueueError, UserRequest};

#[derive(Clone)]
struct AppState {
    queue: Arc<Queue>,
    installed: Arc<Installed>,
}

impl FromRef<AppState> for Arc<Queue> {
    fn from_ref(s: &AppState) -> Self {
        s.queue.clone()
    }
}

impl FromRef<AppState> for Arc<Installed> {
    fn from_ref(s: &AppState) -> Self {
        s.installed.clone()
    }
}

pub fn router(queue: Arc<Queue>, installed: Arc<Installed>) -> Router {
    Router::new()
        .route("/api/jobs", get(list).post(add))
        .route("/api/jobs/clear", post(clear))
        .route("/api/jobs/{id}", delete(remove))
        .route("/api/jobs/{id}/{action}", post(action))
        .route("/api/installed", get(installed_state))
        .route("/api/installed/scan", post(installed_scan))
        .route("/api/events", get(events))
        .with_state(AppState { queue, installed })
}

struct ApiError(StatusCode, String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(serde_json::json!({ "error": self.1 }))).into_response()
    }
}

impl From<QueueError> for ApiError {
    fn from(e: QueueError) -> Self {
        let status = match e {
            QueueError::NotFound => StatusCode::NOT_FOUND,
            QueueError::AlreadyQueued | QueueError::Invalid(_) => StatusCode::CONFLICT,
        };
        Self(status, e.to_string())
    }
}

#[derive(Serialize)]
struct JobList {
    jobs: Vec<Job>,
}

async fn list(State(q): State<Arc<Queue>>) -> Json<JobList> {
    Json(JobList { jobs: q.list() })
}

#[derive(Deserialize)]
struct AddRequest {
    paths: Vec<PathBuf>,
}

#[derive(Serialize)]
struct AddError {
    path: PathBuf,
    error: String,
}

#[derive(Serialize)]
struct AddResponse {
    added: Vec<Job>,
    errors: Vec<AddError>,
}

/// Acrescenta PKGs à fila (o que já está lá continua).
///
/// Abre o lote todo antes e adiciona os jogos base primeiro, para que updates e DLCs do mesmo lote
/// já entrem sem o aviso "jogo base ausente"; a fila põe cada um no grupo do seu Title ID.
async fn add(
    State(q): State<Arc<Queue>>,
    Json(req): Json<AddRequest>,
) -> Result<Json<AddResponse>, ApiError> {
    if req.paths.is_empty() {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            "nenhum arquivo informado".into(),
        ));
    }
    let mut opened_ok = Vec::new();
    let mut errors = Vec::new();
    for path in req.paths {
        let p = path.clone();
        let opened = tokio::task::spawn_blocking(move || {
            if !p.is_file() {
                return Err("arquivo não encontrado".to_owned());
            }
            if is_secondary_part(&p) {
                return Err("é uma parte de um PKG dividido; adicione a primeira parte".to_owned());
            }
            PkgFile::open(&p).map_err(|e| e.to_string())
        })
        .await
        .unwrap_or_else(|e| Err(e.to_string()));
        match opened {
            Ok(f) => opened_ok.push((path, NewJob::from_pkg(&f))),
            Err(error) => errors.push(AddError { path, error }),
        }
    }
    // Ordenação estável: base → patch → DLC, mantendo a ordem do usuário dentro de cada papel.
    opened_ok.sort_by_key(|(_, new)| new.role);
    let mut added = Vec::new();
    for (path, new) in opened_ok {
        match q.add(new) {
            Ok(job) => added.push(job),
            Err(e) => errors.push(AddError {
                path,
                error: e.to_string(),
            }),
        }
    }
    Ok(Json(AddResponse { added, errors }))
}

async fn action(
    State(q): State<Arc<Queue>>,
    Path((id, action)): Path<(String, String)>,
) -> Result<Json<Job>, ApiError> {
    let req = match action.as_str() {
        "pause" => UserRequest::Pause,
        "resume" => UserRequest::Resume,
        "cancel" => UserRequest::Cancel,
        _ => return Err(ApiError(StatusCode::NOT_FOUND, "ação desconhecida".into())),
    };
    Ok(Json(q.request(&id, req)?))
}

async fn remove(
    State(q): State<Arc<Queue>>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    q.remove(&id)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn clear(State(q): State<Arc<Queue>>) -> Json<serde_json::Value> {
    Json(serde_json::json!({ "removed": q.clear_finished() }))
}

/// O que está instalado no console (última varredura).
async fn installed_state(State(i): State<Arc<Installed>>) -> Json<InstalledState> {
    Json(i.state())
}

/// Pede uma nova varredura; ela começa assim que a fila liberar a vez. O resultado chega pelo evento
/// `installed`.
async fn installed_scan(State(i): State<Arc<Installed>>) -> (StatusCode, Json<InstalledState>) {
    i.request_scan();
    (StatusCode::ACCEPTED, Json(i.state()))
}

fn json_event<T: Serialize>(value: &T) -> SseEvent {
    SseEvent::default().data(serde_json::to_string(value).unwrap_or_default())
}

fn snapshot_event(jobs: &[Job], installed: &InstalledState) -> SseEvent {
    json_event(&serde_json::json!({ "type": "snapshot", "jobs": jobs, "installed": installed }))
}

fn installed_event(installed: &InstalledState) -> SseEvent {
    json_event(&serde_json::json!({ "type": "installed", "installed": installed }))
}

/// Lista completa (fila e instalado) e depois as mudanças, para sempre.
async fn events(
    State(q): State<Arc<Queue>>,
    State(i): State<Arc<Installed>>,
) -> Sse<impl Stream<Item = Result<SseEvent, Infallible>>> {
    let mut irx = i.subscribe();
    let (jobs, rx) = q.snapshot_and_subscribe();
    let first = Some(snapshot_event(&jobs, &irx.borrow_and_update()));
    let stream = futures_util::stream::unfold(
        (first, rx, irx, q),
        |(first, mut rx, mut irx, q)| async move {
            if let Some(ev) = first {
                return Some((Ok(ev), (None, rx, irx, q)));
            }
            tokio::select! {
                r = rx.recv() => match r {
                    Ok(e) => Some((Ok(json_event(&e)), (None, rx, irx, q))),
                    Err(RecvError::Lagged(_)) => {
                        // Ficou para trás: manda tudo de novo.
                        let (jobs, rx) = q.snapshot_and_subscribe();
                        let ev = snapshot_event(&jobs, &irx.borrow_and_update());
                        Some((Ok(ev), (None, rx, irx, q)))
                    }
                    Err(RecvError::Closed) => None,
                },
                r = irx.changed() => match r {
                    Ok(()) => {
                        let ev = installed_event(&irx.borrow_and_update());
                        Some((Ok(ev), (None, rx, irx, q)))
                    }
                    Err(_) => None,
                },
            }
        },
    );
    Sse::new(stream).keep_alive(KeepAlive::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::JobState;
    use pkg2ps4_pkg::testing::{PkgBuilder, SfoBuilder};
    use serde_json::Value;

    async fn serve(q: Arc<Queue>) -> String {
        serve_with(q, Arc::new(Installed::in_memory())).await
    }

    async fn serve_with(q: Arc<Queue>, installed: Arc<Installed>) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, router(q, installed)).await });
        format!("http://{addr}")
    }

    fn write_pkg(dir: &std::path::Path, name: &str) -> PathBuf {
        write_pkg_as(dir, name, "gd")
    }

    fn write_pkg_as(dir: &std::path::Path, name: &str, category: &str) -> PathBuf {
        let cid = format!("UP0001-CUSA00001_00-{:0>16}", name.to_uppercase());
        let sfo = SfoBuilder::new()
            .text("TITLE", name)
            .text("CONTENT_ID", &cid)
            .text("CATEGORY", category)
            .build();
        let path = dir.join(format!("{name}.pkg"));
        std::fs::write(&path, PkgBuilder::new(&cid).sfo(sfo).body(1024).build()).unwrap();
        path
    }

    /// Lê eventos SSE até ter `n` (cada um é um JSON em `data:`).
    async fn read_events(resp: &mut reqwest::Response, n: usize) -> Vec<Value> {
        let mut buf = String::new();
        let mut out = Vec::new();
        while out.len() < n {
            let chunk = tokio::time::timeout(std::time::Duration::from_secs(5), resp.chunk())
                .await
                .expect("evento demorou")
                .unwrap()
                .expect("fluxo terminou");
            buf.push_str(&String::from_utf8_lossy(&chunk));
            while let Some(end) = buf.find("\n\n") {
                let block: String = buf.drain(..end + 2).collect();
                for line in block.lines() {
                    if let Some(data) = line.strip_prefix("data: ") {
                        out.push(serde_json::from_str(data).unwrap());
                    }
                }
            }
        }
        out
    }

    #[tokio::test]
    async fn add_list_cancel_remove() {
        let dir = tempfile::tempdir().unwrap();
        let a = write_pkg(dir.path(), "a");
        let b = write_pkg(dir.path(), "b");
        let base = serve(Arc::new(Queue::in_memory())).await;
        let http = reqwest::Client::new();

        let r: Value = http
            .post(format!("{base}/api/jobs"))
            .json(&serde_json::json!({ "paths": [a, dir.path().join("nada.pkg")] }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(r["added"].as_array().unwrap().len(), 1);
        assert_eq!(r["errors"].as_array().unwrap().len(), 1);

        // Adicionar mais acrescenta.
        http.post(format!("{base}/api/jobs"))
            .json(&serde_json::json!({ "paths": [b] }))
            .send()
            .await
            .unwrap();
        let list: Value = http
            .get(format!("{base}/api/jobs"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let jobs = list["jobs"].as_array().unwrap();
        assert_eq!(jobs.len(), 2);
        assert_eq!(jobs[0]["title"], "a");
        assert_eq!(jobs[0]["state"], "queued");
        let id = jobs[0]["id"].as_str().unwrap();

        // Pausar item na fila não vale.
        let r = http
            .post(format!("{base}/api/jobs/{id}/pause"))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 409);
        let r: Value = http
            .post(format!("{base}/api/jobs/{id}/cancel"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(r["state"], "cancelled");
        let r = http
            .delete(format!("{base}/api/jobs/{id}"))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 204);
        let r = http
            .delete(format!("{base}/api/jobs/{id}"))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 404);
    }

    #[tokio::test]
    async fn batch_is_ordered_base_patch_dlc() {
        let dir = tempfile::tempdir().unwrap();
        let dlc = write_pkg_as(dir.path(), "dlc", "ac");
        let patch = write_pkg_as(dir.path(), "patch", "gp");
        let game = write_pkg_as(dir.path(), "game", "gd");
        let base = serve(Arc::new(Queue::in_memory())).await;
        let http = reqwest::Client::new();
        let r: Value = http
            .post(format!("{base}/api/jobs"))
            .json(&serde_json::json!({ "paths": [dlc, patch, game] }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let added = r["added"].as_array().unwrap();
        let roles: Vec<_> = added.iter().map(|j| j["role"].as_str().unwrap()).collect();
        assert_eq!(roles, ["base", "patch", "dlc"]);
        // O jogo base veio no mesmo lote: ninguém sai com o aviso.
        assert!(
            added.iter().all(|j| j["base_missing"] == false),
            "{added:?}"
        );

        // Um update sozinho, de um jogo que não está na fila nem instalado, entra com aviso.
        let lone = dir.path().join("lone.pkg");
        let cid = "UP0002-CUSA00002_00-LONE000000000000";
        let sfo = SfoBuilder::new()
            .text("TITLE", "lone")
            .text("CONTENT_ID", cid)
            .text("CATEGORY", "gp")
            .build();
        std::fs::write(&lone, PkgBuilder::new(cid).sfo(sfo).body(1024).build()).unwrap();
        let r: Value = http
            .post(format!("{base}/api/jobs"))
            .json(&serde_json::json!({ "paths": [lone] }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(r["added"][0]["base_missing"], true);
    }

    #[tokio::test]
    async fn events_start_with_snapshot_then_changes() {
        let dir = tempfile::tempdir().unwrap();
        let q = Arc::new(Queue::in_memory());
        let first = q
            .add(NewJob::from_pkg(
                &PkgFile::open(&write_pkg(dir.path(), "a")).unwrap(),
            ))
            .unwrap();
        let base = serve(q.clone()).await;

        let mut resp = reqwest::get(format!("{base}/api/events")).await.unwrap();
        assert!(
            resp.headers()["content-type"]
                .to_str()
                .unwrap()
                .starts_with("text/event-stream")
        );
        let ev = read_events(&mut resp, 1).await;
        assert_eq!(ev[0]["type"], "snapshot");
        assert_eq!(ev[0]["jobs"][0]["id"], first.id.as_str());

        q.update(&first.id, crate::jobs::Save::Now, |j| {
            j.state = JobState::Transferring;
            j.progress.percent = 42.5;
        });
        q.remove(&first.id).unwrap_err(); // transferindo: não pode tirar
        let ev = read_events(&mut resp, 1).await;
        assert_eq!(ev[0]["type"], "job");
        assert_eq!(ev[0]["job"]["state"], "transferring");
        assert_eq!(ev[0]["job"]["progress"]["percent"], 42.5);

        // Uma página nova (atualizar) recebe o estado atual.
        let mut again = reqwest::get(format!("{base}/api/events")).await.unwrap();
        let ev = read_events(&mut again, 1).await;
        assert_eq!(ev[0]["jobs"][0]["state"], "transferring");
    }

    #[tokio::test]
    async fn installed_state_scan_request_and_events() {
        let q = Arc::new(Queue::in_memory());
        let installed = Arc::new(Installed::in_memory());
        let base = serve_with(q, installed.clone()).await;
        let client = reqwest::Client::new();

        let s: Value = client
            .get(format!("{base}/api/installed"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(s["items"], serde_json::json!([]));
        assert_eq!(s["scanned_at"], Value::Null);

        let r = client
            .post(format!("{base}/api/installed/scan"))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::ACCEPTED);

        let mut resp = reqwest::get(format!("{base}/api/events")).await.unwrap();
        let ev = read_events(&mut resp, 1).await;
        assert_eq!(ev[0]["type"], "snapshot");
        assert_eq!(ev[0]["installed"]["scanning"], false);

        installed.update(|s| s.scanning = true);
        let ev = read_events(&mut resp, 1).await;
        assert_eq!(ev[0]["type"], "installed");
        assert_eq!(ev[0]["installed"]["scanning"], true);
    }
}
