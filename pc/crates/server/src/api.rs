//! API da interface: fila de instalação e eventos ao vivo (SSE).
//!
//! A página sempre recebe primeiro a lista completa (`snapshot`) e depois só as mudanças; se perder
//! eventos (conexão lenta), recebe outro `snapshot`. Assim, atualizar, fechar ou reabrir a página nunca
//! perde o progresso.
//!
//! Eventos: `snapshot` (fila, instalado, biblioteca, selos, configurações e `ui`, o carimbo da
//! interface), `ping` (a cada 15 s sem outro evento), `job`, `removed`, `order`, `installed`,
//! `library`, `badges` e `settings`. O evento `badges` (selo de cada item da biblioteca, T043) vem só quando algum
//! selo mudou, logo depois do evento que causou a mudança.
//! No evento `library` o campo `items` só vem quando a lista mudou desde o último evento daquela
//! conexão; sem ele, a página mantém a lista que já tem (o progresso da varredura não reenvia tudo).

use pkg2ps4_text::{Localized, Text, text};
use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{Extension, FromRef, Path, State};
use axum::http::{StatusCode, header};
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use futures_util::Stream;
use pkg2ps4_pkg::{PkgFile, is_secondary_part};
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast::error::RecvError;

use crate::compare::{self, Badges};
use crate::dialog::{Dialog, DialogError, PickKind, Picker};
use crate::discovery::Discovery;
use crate::installed::{Installed, InstalledState};
use crate::jobs::{Enqueued, Job, NewJob, Queue, QueueError, UserRequest};
use crate::library::{
    AddFiles, Library, LibraryError, LibraryItem, LibraryState, PAGE_STALE_AFTER,
};
use crate::settings::{self, Peer, Settings, SettingsState};

#[derive(Clone)]
struct AppState {
    queue: Arc<Queue>,
    installed: Arc<Installed>,
    library: Arc<Library>,
    settings: Arc<Settings>,
    dialog: Arc<Dialog>,
    discovery: Arc<Discovery>,
}

impl FromRef<AppState> for Arc<Discovery> {
    fn from_ref(s: &AppState) -> Self {
        s.discovery.clone()
    }
}

impl FromRef<AppState> for Arc<Dialog> {
    fn from_ref(s: &AppState) -> Self {
        s.dialog.clone()
    }
}

impl FromRef<AppState> for Arc<Settings> {
    fn from_ref(s: &AppState) -> Self {
        s.settings.clone()
    }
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

impl FromRef<AppState> for Arc<Library> {
    fn from_ref(s: &AppState) -> Self {
        s.library.clone()
    }
}

/// Rotas da interface e da API. Para o filtro de acesso pela rede valer, sirva com
/// `into_make_service_with_connect_info::<SocketAddr>()`.
pub fn router(
    queue: Arc<Queue>,
    installed: Arc<Installed>,
    library: Arc<Library>,
    settings: Arc<Settings>,
) -> Router {
    router_with_picker(queue, installed, library, settings, crate::dialog::native())
}

/// Como [`router`], com outro jeito de abrir o diálogo de arquivos (testes).
pub fn router_with_picker(
    queue: Arc<Queue>,
    installed: Arc<Installed>,
    library: Arc<Library>,
    settings: Arc<Settings>,
    picker: Arc<dyn Picker>,
) -> Router {
    let discovery = Arc::new(Discovery::new(settings.clone(), installed.clone()));
    router_full(queue, installed, library, settings, picker, discovery)
}

/// Como [`router`], com o diálogo de arquivos e a descoberta escolhidos (o `serve` divide a
/// descoberta com [`crate::discovery::run_tracker`]; os testes usam falsos).
pub fn router_full(
    queue: Arc<Queue>,
    installed: Arc<Installed>,
    library: Arc<Library>,
    settings: Arc<Settings>,
    picker: Arc<dyn Picker>,
    discovery: Arc<Discovery>,
) -> Router {
    Router::new()
        .route("/api/jobs", get(list).post(add))
        .route("/api/jobs/clear", post(clear))
        .route("/api/jobs/{id}", delete(remove))
        .route("/api/jobs/{id}/{action}", post(action))
        .route("/api/installed", get(installed_state))
        .route("/api/installed/scan", post(installed_scan))
        .route("/api/installed/icons/{name}", get(installed_icon))
        .route("/api/library", get(library_state))
        .route("/api/library/scan", post(library_scan))
        .route("/api/library/folders", post(library_add_folder))
        .route("/api/library/folders/remove", post(library_remove_folder))
        .route("/api/library/files", post(library_add_files))
        .route("/api/library/files/remove", post(library_remove_files))
        .route("/api/library/pick", post(library_pick))
        .route("/api/library/icons/{name}", get(library_icon))
        .route("/api/library/badges", get(library_badges))
        .route(
            "/api/settings",
            get(settings::get_settings).post(settings_change),
        )
        .route("/api/settings/test", post(settings_test))
        .route("/api/discover", post(discover))
        .route("/api/events", get(events))
        .merge(crate::ui::router())
        .layer(axum::middleware::from_fn_with_state(
            settings.clone(),
            settings::guard,
        ))
        .with_state(AppState {
            queue,
            installed,
            library,
            settings,
            dialog: Arc::new(Dialog::new(picker)),
            discovery,
        })
}

struct ApiError(StatusCode, Text);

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
        Self(status, e.text())
    }
}

impl From<LibraryError> for ApiError {
    fn from(e: LibraryError) -> Self {
        let status = match e {
            LibraryError::FolderNotFound | LibraryError::InvalidPath(_) => StatusCode::BAD_REQUEST,
            LibraryError::AlreadyAdded => StatusCode::CONFLICT,
            LibraryError::NotInLibrary => StatusCode::NOT_FOUND,
        };
        Self(status, e.text())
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
    error: Text,
}

#[derive(Serialize)]
struct AddResponse {
    /// Itens novos.
    added: Vec<Job>,
    /// Itens falhos ou cancelados do mesmo arquivo que voltaram para a fila.
    retried: Vec<Job>,
    /// Já esperavam ou estavam em andamento: nada mudou.
    ignored: Vec<Job>,
    errors: Vec<AddError>,
}

/// Acrescenta PKGs à fila (o que já está lá continua), sem duplicar: ver [`Queue::enqueue`].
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
            text!("nenhum arquivo informado", "no file given"),
        ));
    }
    let mut opened_ok = Vec::new();
    let mut errors = Vec::new();
    for path in req.paths {
        let p = path.clone();
        let opened = tokio::task::spawn_blocking(move || {
            if !p.is_file() {
                return Err(crate::library::file_not_found());
            }
            if is_secondary_part(&p) {
                return Err(crate::library::secondary_part());
            }
            PkgFile::open(&p).map_err(|e| e.text())
        })
        .await
        .unwrap_or_else(|e| Err(Text::same(e.to_string())));
        match opened {
            Ok(f) => opened_ok.push((path, NewJob::from_pkg(&f))),
            Err(error) => errors.push(AddError { path, error }),
        }
    }
    // Ordenação estável: base → patch → DLC, mantendo a ordem do usuário dentro de cada papel.
    opened_ok.sort_by_key(|(_, new)| new.role);
    let (mut added, mut retried, mut ignored) = (Vec::new(), Vec::new(), Vec::new());
    for (path, new) in opened_ok {
        match q.enqueue(new) {
            Ok(Enqueued::Added(job)) => added.push(job),
            Ok(Enqueued::Retried(job)) => retried.push(job),
            Ok(Enqueued::Ignored(job)) => ignored.push(job),
            Err(e) => errors.push(AddError {
                path,
                error: e.text(),
            }),
        }
    }
    Ok(Json(AddResponse {
        added,
        retried,
        ignored,
        errors,
    }))
}

async fn action(
    State(q): State<Arc<Queue>>,
    Path((id, action)): Path<(String, String)>,
) -> Result<Json<Job>, ApiError> {
    let req = match action.as_str() {
        "pause" => UserRequest::Pause,
        "resume" => UserRequest::Resume,
        "cancel" => UserRequest::Cancel,
        "retry" => return Ok(Json(q.retry(&id)?)),
        _ => {
            return Err(ApiError(
                StatusCode::NOT_FOUND,
                text!("ação desconhecida", "unknown action"),
            ));
        }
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

/// Biblioteca: pastas, arquivos avulsos, itens e varredura em andamento.
async fn library_state(State(l): State<Arc<Library>>) -> Json<LibraryState> {
    Json(l.state())
}

/// Pede uma nova varredura; o resultado chega pelo evento `library`.
async fn library_scan(State(l): State<Arc<Library>>) -> (StatusCode, Json<LibraryState>) {
    l.request_scan();
    (StatusCode::ACCEPTED, Json(l.state()))
}

#[derive(Deserialize)]
struct FolderRequest {
    path: PathBuf,
}

async fn library_add_folder(
    State(l): State<Arc<Library>>,
    Json(req): Json<FolderRequest>,
) -> Result<Json<LibraryState>, ApiError> {
    Ok(Json(l.add_folder(&req.path)?))
}

async fn library_remove_folder(
    State(l): State<Arc<Library>>,
    Json(req): Json<FolderRequest>,
) -> Result<Json<LibraryState>, ApiError> {
    Ok(Json(l.remove_folder(&req.path)?))
}

/// Acrescenta arquivos avulsos (nunca limpa; repetidos são ignorados).
async fn library_add_files(
    State(l): State<Arc<Library>>,
    Json(req): Json<AddRequest>,
) -> Json<AddFiles> {
    Json(l.add_files(&req.paths))
}

async fn library_remove_files(
    State(l): State<Arc<Library>>,
    Json(req): Json<AddRequest>,
) -> Json<serde_json::Value> {
    Json(serde_json::json!({ "removed": l.remove_files(&req.paths) }))
}

#[derive(Deserialize)]
struct PickRequest {
    kind: PickRequestKind,
    /// Idioma da página ("pt-BR", "en"), para os textos do diálogo.
    #[serde(default)]
    lang: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum PickRequestKind {
    Files,
    Folder,
}

impl From<DialogError> for ApiError {
    fn from(e: DialogError) -> Self {
        let code = match e {
            DialogError::Remote => StatusCode::FORBIDDEN,
            DialogError::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
            DialogError::Busy => StatusCode::CONFLICT,
        };
        ApiError(code, e.text())
    }
}

/// Abre o diálogo do sistema no PC (só para quem usa a interface no próprio PC) e acrescenta o que
/// foi escolhido: arquivos avulsos ou uma pasta. Resposta como a de `/api/library/files`, mais
/// `cancelled`.
async fn library_pick(
    State(l): State<Arc<Library>>,
    State(d): State<Arc<Dialog>>,
    peer: Option<Extension<Peer>>,
    Json(req): Json<PickRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let kind = match req.kind {
        PickRequestKind::Files => PickKind::Files,
        PickRequestKind::Folder => PickKind::Folder,
    };
    let remote = peer.is_some_and(|p| p.remote);
    let english = req.lang.as_deref().is_some_and(|l| l.starts_with("en"));
    let paths = d.pick(kind, remote, english).await?;
    if paths.is_empty() {
        return Ok(Json(serde_json::json!({ "cancelled": true })));
    }
    let mut out = match kind {
        PickKind::Files => serde_json::to_value(l.add_files(&paths)).unwrap_or_default(),
        PickKind::Folder => {
            let path = &paths[0];
            match l.add_folder(path) {
                Ok(_) => serde_json::json!({ "added": [path], "ignored": [], "errors": [] }),
                Err(LibraryError::AlreadyAdded) => {
                    serde_json::json!({ "added": [], "ignored": [path], "errors": [] })
                }
                Err(e) => return Err(e.into()),
            }
        }
    };
    out["cancelled"] = false.into();
    Ok(Json(out))
}

/// Selo de cada item da biblioteca (por id), comparando com o instalado e a fila.
async fn library_badges(
    State(q): State<Arc<Queue>>,
    State(i): State<Arc<Installed>>,
    State(l): State<Arc<Library>>,
) -> Json<Badges> {
    Json(compare::badges(&l.state().items, &i.state(), &q.list()))
}

/// Ícone de um PKG da biblioteca.
async fn library_icon(State(l): State<Arc<Library>>, Path(name): Path<String>) -> Response {
    icon_response(l.icon_path(&name)).await
}

/// Ícone de um item instalado (baixado do console pela varredura).
async fn installed_icon(State(i): State<Arc<Installed>>, Path(name): Path<String>) -> Response {
    icon_response(i.icon_path(&name)).await
}

/// O nome do ícone é o hash do conteúdo: pode ficar em cache para sempre.
async fn icon_response(path: Option<PathBuf>) -> Response {
    let Some(path) = path else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match tokio::fs::read(&path).await {
        Ok(data) => (
            [
                (header::CONTENT_TYPE, "image/png"),
                (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
            ],
            data,
        )
            .into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

/// Muda as configurações. IP novo: o worker e a varredura passam a usá-lo na próxima conversa com o
/// console, e o instalado é varrido de novo (pode ser outro console).
async fn settings_change(
    State(s): State<Arc<Settings>>,
    State(i): State<Arc<Installed>>,
    Json(change): Json<settings::SettingsChange>,
) -> Result<Json<settings::SettingsView>, ApiError> {
    let (view, ip_changed) = settings::apply(&s, change).map_err(|(c, m)| ApiError(c, m))?;
    if ip_changed {
        i.request_scan();
    }
    Ok(Json(view))
}

/// Testa o console (o IP digitado ou o salvo). Leva alguns segundos; não mexe na fila.
async fn settings_test(
    State(s): State<Arc<Settings>>,
    State(q): State<Arc<Queue>>,
    State(i): State<Arc<Installed>>,
    body: Option<Json<settings::TestRequest>>,
) -> Result<Json<settings::TestReport>, ApiError> {
    let req = body.map(|b| b.0).unwrap_or_default();
    let ip = settings::test_target(&s, &req).map_err(|(c, m)| ApiError(c, m))?;
    // Mesma regra da varredura (T042): FTP não disputa a rede com uma transferência.
    let ftp_skip = if q.list().iter().any(|j| j.state.is_active()) {
        Some(text!(
            "não testado agora: há uma instalação em andamento",
            "not tested now: an install is in progress"
        ))
    } else if i.state().scanning && Some(ip) == s.ps4_ip() {
        Some(text!(
            "não testado agora: a lista do PS4 está sendo lida pelo FTP, que atende uma conexão \
             por vez",
            "not tested now: the PS4 list is being read over FTP, which serves one connection \
             at a time"
        ))
    } else {
        None
    };
    Ok(Json(settings::test_connection(ip, ftp_skip).await))
}

/// Procura consoles na rede (T054). Leva cerca de 1,5 s.
async fn discover(State(d): State<Arc<Discovery>>) -> Json<serde_json::Value> {
    Json(serde_json::json!({ "consoles": d.search().await }))
}

fn json_event<T: Serialize>(value: &T) -> SseEvent {
    SseEvent::default().data(serde_json::to_string(value).unwrap_or_default())
}

fn snapshot_event(
    jobs: &[Job],
    installed: &InstalledState,
    library: &LibraryState,
    badges: &Badges,
    settings: &Settings,
    dialog: bool,
) -> SseEvent {
    json_event(&serde_json::json!({
        "type": "snapshot",
        "ui": crate::ui::build_id(),
        "jobs": jobs,
        "installed": installed,
        "library": library,
        "badges": badges,
        "settings": settings.view(),
        "dialog": dialog,
    }))
}

/// Evento `library`; `items` só vai se mudou desde `sent` (o que esta conexão já mandou).
fn library_event(library: &LibraryState, sent: &mut Vec<LibraryItem>) -> SseEvent {
    let mut value = serde_json::to_value(library).unwrap_or_default();
    if library.items == *sent {
        if let Some(obj) = value.as_object_mut() {
            obj.remove("items");
        }
    } else {
        sent.clone_from(&library.items);
    }
    json_event(&serde_json::json!({ "type": "library", "library": value }))
}

fn installed_event(installed: &InstalledState) -> SseEvent {
    json_event(&serde_json::json!({ "type": "installed", "installed": installed }))
}

/// O que cada conexão SSE acompanha.
struct EventStream {
    first: Option<SseEvent>,
    queue: Arc<Queue>,
    jobs: tokio::sync::broadcast::Receiver<crate::jobs::Event>,
    installed: tokio::sync::watch::Receiver<InstalledState>,
    library: tokio::sync::watch::Receiver<LibraryState>,
    /// Itens da biblioteca já enviados a esta página.
    library_sent: Vec<LibraryItem>,
    /// Selos já enviados a esta página.
    badges_sent: Badges,
    /// Evento `badges` à espera de sair depois do evento que o causou.
    pending: Option<SseEvent>,
    settings: Arc<Settings>,
    settings_rx: tokio::sync::watch::Receiver<SettingsState>,
    /// A página está em outro aparelho: a conexão termina se o acesso pela rede for desligado.
    remote: bool,
    /// A página pode abrir o diálogo de arquivos (está no próprio PC e há ambiente gráfico).
    dialog: bool,
}

impl EventStream {
    fn snapshot(&mut self, jobs: &[Job]) -> SseEvent {
        let library = self.library.borrow_and_update().clone();
        self.library_sent.clone_from(&library.items);
        let installed = self.installed.borrow_and_update().clone();
        self.badges_sent = compare::badges(&library.items, &installed, jobs);
        self.settings_rx.mark_unchanged();
        snapshot_event(
            jobs,
            &installed,
            &library,
            &self.badges_sent,
            &self.settings,
            self.dialog,
        )
    }

    /// Recalcula os selos; se mudaram, deixa o evento `badges` para a próxima volta.
    fn check_badges(&mut self) {
        let badges = compare::badges(
            &self.library.borrow().items,
            &self.installed.borrow(),
            &self.queue.list(),
        );
        if badges != self.badges_sent {
            self.pending = Some(json_event(
                &serde_json::json!({ "type": "badges", "badges": badges }),
            ));
            self.badges_sent = badges;
        }
    }

    async fn next(&mut self) -> Option<SseEvent> {
        if let Some(ev) = self.first.take().or_else(|| self.pending.take()) {
            return Some(ev);
        }
        let ev = self.next_change().await?;
        // Depois de um `snapshot` não muda nada: ele já leva os selos.
        self.check_badges();
        Some(ev)
    }

    async fn next_change(&mut self) -> Option<SseEvent> {
        tokio::select! {
            r = self.jobs.recv() => match r {
                Ok(e) => Some(json_event(&e)),
                Err(RecvError::Lagged(_)) => {
                    // Ficou para trás: manda tudo de novo.
                    let (jobs, rx) = self.queue.snapshot_and_subscribe();
                    self.jobs = rx;
                    Some(self.snapshot(&jobs))
                }
                Err(RecvError::Closed) => None,
            },
            r = self.installed.changed() => match r {
                Ok(()) => Some(installed_event(&self.installed.borrow_and_update())),
                Err(_) => None,
            },
            r = self.library.changed() => match r {
                Ok(()) => {
                    let library = self.library.borrow_and_update().clone();
                    Some(library_event(&library, &mut self.library_sent))
                }
                Err(_) => None,
            },
            r = self.settings_rx.changed() => match r {
                Ok(()) => {
                    let remote_access = self.settings_rx.borrow_and_update().remote_access;
                    if self.remote && !remote_access {
                        return None;
                    }
                    Some(json_event(&serde_json::json!({
                        "type": "settings",
                        "settings": self.settings.view(),
                    })))
                }
                Err(_) => None,
            },
        }
    }
}

/// Sem nenhum evento nesse tempo, a conexão manda um `ping`: a página que fica muito tempo sem
/// receber nada sabe que a ligação morreu (ex.: PC voltou do repouso) e reconecta.
const PING_EVERY: std::time::Duration = std::time::Duration::from_secs(15);

/// Lista completa (fila, instalado e biblioteca) e depois as mudanças, para sempre. Abrir a página
/// também atualiza a biblioteca, se a última varredura não for recente.
async fn events(
    State(q): State<Arc<Queue>>,
    State(i): State<Arc<Installed>>,
    State(l): State<Arc<Library>>,
    State(s): State<Arc<Settings>>,
    State(d): State<Arc<Dialog>>,
    peer: Option<Extension<Peer>>,
) -> Sse<impl Stream<Item = Result<SseEvent, Infallible>>> {
    l.request_if_stale(PAGE_STALE_AFTER);
    let (jobs, rx) = q.snapshot_and_subscribe();
    let mut st = EventStream {
        first: None,
        queue: q,
        jobs: rx,
        installed: i.subscribe(),
        library: l.subscribe(),
        library_sent: Vec::new(),
        badges_sent: Badges::new(),
        pending: None,
        settings_rx: s.subscribe(),
        settings: s,
        remote: peer.is_some_and(|p| p.remote),
        dialog: !peer.is_some_and(|p| p.remote) && d.available(),
    };
    st.first = Some(st.snapshot(&jobs));
    let stream = futures_util::stream::unfold(st, |mut st| async move {
        let ev = st.next().await?;
        Some((Ok(ev), st))
    });
    Sse::new(stream).keep_alive(
        KeepAlive::new()
            .interval(PING_EVERY)
            .event(json_event(&serde_json::json!({ "type": "ping" }))),
    )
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
        let icons = std::env::temp_dir().join("pkg2ps4-test-sem-icones");
        serve_all(q, installed, Arc::new(Library::in_memory(&icons))).await
    }

    async fn serve_all(q: Arc<Queue>, installed: Arc<Installed>, library: Arc<Library>) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let settings = Arc::new(Settings::in_memory());
        tokio::spawn(async move {
            axum::serve(listener, router(q, installed, library, settings)).await
        });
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

        // O mesmo arquivo de novo, ainda esperando: ignorado, sem item novo.
        let r: Value = http
            .post(format!("{base}/api/jobs"))
            .json(&serde_json::json!({ "paths": [a] }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(r["added"].as_array().unwrap().len(), 0);
        assert_eq!(r["ignored"][0]["id"], id);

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

        // Mandar de novo o arquivo cancelado reaproveita o item (retry), sem duplicar.
        let r: Value = http
            .post(format!("{base}/api/jobs"))
            .json(&serde_json::json!({ "paths": [a] }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(r["retried"][0]["id"], id);
        assert_eq!(r["retried"][0]["state"], "queued");
        let r: Value = http
            .post(format!("{base}/api/jobs/{id}/cancel"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(r["state"], "cancelled");

        // Tentar de novo: volta para a fila; só vale para item que falhou ou foi cancelado.
        let r: Value = http
            .post(format!("{base}/api/jobs/{id}/retry"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(r["state"], "queued");
        let r = http
            .post(format!("{base}/api/jobs/{id}/retry"))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 409);
        let r = http
            .post(format!("{base}/api/jobs/{id}/nada"))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 404);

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
        assert_eq!(ev[0]["ui"], crate::ui::build_id());
        assert_eq!(crate::ui::build_id().len(), 16);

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

    #[tokio::test]
    async fn badges_follow_installed_and_queue() {
        use pkg2ps4_ps4::installed::{InstalledItem, InstalledKind, Storage};

        let dir = tempfile::tempdir().unwrap();
        let game = write_pkg_as(dir.path(), "jogo", "gd");
        let patch = write_pkg_as(dir.path(), "patch", "gp");
        let library = Arc::new(Library::in_memory(&dir.path().join("icons")));
        library.add_files(&[game.clone(), patch.clone()]);
        library.scan_blocking();
        let ids: std::collections::HashMap<PathBuf, String> = library
            .state()
            .items
            .into_iter()
            .map(|i| (i.path, i.id))
            .collect();
        let (game_id, patch_id) = (ids[&game].as_str(), ids[&patch].as_str());

        let q = Arc::new(Queue::in_memory());
        let installed = Arc::new(Installed::in_memory());
        installed.update(|s| s.scanned_at = Some(1));
        let base = serve_all(q.clone(), installed.clone(), library).await;

        let mut resp = reqwest::get(format!("{base}/api/events")).await.unwrap();
        let ev = read_events(&mut resp, 1).await.remove(0);
        assert_eq!(ev["type"], "snapshot");
        assert_eq!(ev["badges"][game_id]["badge"], "new");
        assert_eq!(ev["badges"][patch_id]["badge"], "base_missing");

        // Jogo base instalado no console: evento `installed` e logo depois `badges`.
        installed.update(|s| {
            s.items.push(InstalledItem {
                kind: InstalledKind::Game,
                storage: Storage::Internal,
                title_id: "CUSA00001".to_owned(),
                dlc_label: None,
                content_id: None,
                title: None,
                version: None,
                size: 1,
                pkg_path: "/user/app/CUSA00001/app.pkg".to_owned(),
                icon_path: None,
                error: None,
                addcont: None,
            });
        });
        let ev = read_events(&mut resp, 2).await;
        assert_eq!(ev[0]["type"], "installed");
        assert_eq!(ev[1]["type"], "badges");
        assert_eq!(ev[1]["badges"][game_id]["badge"], "installed");
        assert_eq!(ev[1]["badges"][patch_id]["badge"], "update");

        // Na fila: o item aponta o job.
        let job = q
            .add(NewJob::from_pkg(&PkgFile::open(&patch).unwrap()))
            .unwrap();
        let ev = read_events(&mut resp, 2).await;
        assert_eq!(ev[0]["type"], "job");
        assert_eq!(ev[1]["type"], "badges");
        assert_eq!(ev[1]["badges"][patch_id]["job_id"], job.id.as_str());

        // Progresso sem mudança de selo: nenhum evento `badges`.
        q.update(&job.id, crate::jobs::Save::Later, |j| {
            j.step = Text::same("x")
        });
        q.update(&job.id, crate::jobs::Save::Later, |j| {
            j.step = Text::same("y")
        });
        let ev = read_events(&mut resp, 2).await;
        assert_eq!(ev[0]["type"], "job");
        assert_eq!(ev[1]["type"], "job");

        let b: Value = reqwest::get(format!("{base}/api/library/badges"))
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(b[game_id]["badge"], "installed");
        assert_eq!(b[patch_id]["job_id"], job.id.as_str());
    }

    const PNG_ICON: &[u8] = b"\x89PNG\r\n\x1a\nicone";

    #[tokio::test]
    async fn library_folders_files_icons_and_events() {
        let dir = tempfile::tempdir().unwrap();
        let pkgs = dir.path().join("pkgs");
        std::fs::create_dir_all(&pkgs).unwrap();
        let cid = "UP0001-CUSA00001_00-GAME000000000001";
        let sfo = SfoBuilder::new()
            .text("TITLE", "Jogo")
            .text("CONTENT_ID", cid)
            .text("CATEGORY", "gd")
            .build();
        let icon = PNG_ICON.to_vec();
        std::fs::write(
            pkgs.join("jogo.pkg"),
            PkgBuilder::new(cid).sfo(sfo).icon(icon.clone()).build(),
        )
        .unwrap();
        let library = Arc::new(Library::in_memory(&dir.path().join("icons")));
        tokio::spawn(crate::library::run_library(library.clone()));
        let base = serve_all(
            Arc::new(Queue::in_memory()),
            Arc::new(Installed::in_memory()),
            library.clone(),
        )
        .await;
        let http = reqwest::Client::new();

        let mut resp = reqwest::get(format!("{base}/api/events")).await.unwrap();
        let ev = read_events(&mut resp, 1).await;
        assert_eq!(ev[0]["type"], "snapshot");
        assert!(ev[0]["library"]["folders"].as_array().unwrap().is_empty());

        let r = http
            .post(format!("{base}/api/library/folders"))
            .json(&serde_json::json!({ "path": pkgs }))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
        let r = http
            .post(format!("{base}/api/library/folders"))
            .json(&serde_json::json!({ "path": pkgs }))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 409);
        let r = http
            .post(format!("{base}/api/library/folders"))
            .json(&serde_json::json!({ "path": dir.path().join("nada") }))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 400);

        // Eventos até a varredura terminar com o item; `items` só vem quando muda.
        let mut item = Value::Null;
        let mut badges = Value::Null;
        for _ in 0..20 {
            let ev = read_events(&mut resp, 1).await.remove(0);
            if ev["type"] == "badges" {
                badges = ev["badges"].clone();
                continue;
            }
            assert_eq!(ev["type"], "library");
            if let Some(items) = ev["library"]["items"].as_array()
                && !items.is_empty()
            {
                item = items[0].clone();
            }
            if !item.is_null() && ev["library"]["scanning"] == false {
                break;
            }
        }
        assert_eq!(item["title"], "Jogo");
        assert_eq!(item["role"], "base");
        if badges.is_null() {
            // O evento `badges` vem logo depois do `library` que trouxe o item.
            let ev = read_events(&mut resp, 1).await.remove(0);
            assert_eq!(ev["type"], "badges");
            badges = ev["badges"].clone();
        }
        // Sem varredura do console: o item aparece, mas sem selo.
        let id = item["id"].as_str().unwrap();
        assert_eq!(badges[id]["badge"], Value::Null, "{badges}");

        let s: Value = http
            .get(format!("{base}/api/library"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(s["folders"][0]["count"], 1);
        let name = s["items"][0]["icon"].as_str().unwrap();
        let r = http
            .get(format!("{base}/api/library/icons/{name}.png"))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
        assert_eq!(r.headers()["content-type"], "image/png");
        assert_eq!(r.bytes().await.unwrap().as_ref(), icon.as_slice());
        let r = http
            .get(format!("{base}/api/library/icons/nao-existe.png"))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 404);

        // Pedido de varredura sem mudança: eventos sem `items`.
        let r = http
            .post(format!("{base}/api/library/scan"))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 202);
        let ev = read_events(&mut resp, 1).await.remove(0);
        assert_eq!(ev["type"], "library");
        assert!(ev["library"].get("items").is_none(), "{ev}");

        // Arquivos avulsos e remoção da pasta.
        let r: Value = http
            .post(format!("{base}/api/library/files"))
            .json(&serde_json::json!({ "paths": [pkgs.join("jogo.pkg"), pkgs.join("x.pkg")] }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(r["added"].as_array().unwrap().len(), 1);
        assert_eq!(r["errors"].as_array().unwrap().len(), 1);
        let r = http
            .post(format!("{base}/api/library/folders/remove"))
            .json(&serde_json::json!({ "path": pkgs }))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
        let r: Value = http
            .post(format!("{base}/api/library/files/remove"))
            .json(&serde_json::json!({ "paths": [pkgs.join("jogo.pkg")] }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(r["removed"], 1);
    }

    #[tokio::test]
    async fn serves_page_and_installed_icons() {
        let dir = tempfile::tempdir().unwrap();
        let installed = Arc::new(Installed::open(
            &dir.path().join("installed.json"),
            &dir.path().join("icons"),
        ));
        let base = serve_with(Arc::new(Queue::in_memory()), installed).await;
        for (path, kind) in [
            ("/", "text/html"),
            ("/app.js", "text/javascript"),
            ("/app.css", "text/css"),
            ("/icon.svg", "image/svg+xml"),
        ] {
            let r = reqwest::get(format!("{base}{path}")).await.unwrap();
            assert_eq!(r.status(), 200, "{path}");
            assert!(
                r.headers()["content-type"]
                    .to_str()
                    .unwrap()
                    .starts_with(kind),
                "{path}"
            );
            assert_eq!(r.headers()["cache-control"], "no-cache");
        }

        let name = crate::icons::store(&dir.path().join("icons"), b"png").unwrap();
        let r = reqwest::get(format!("{base}/api/installed/icons/{name}.png"))
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
        assert_eq!(r.bytes().await.unwrap().as_ref(), b"png");
        for bad in ["..%2Finstalled.json", "nao-existe.png", &"0".repeat(32)] {
            let r = reqwest::get(format!("{base}/api/installed/icons/{bad}"))
                .await
                .unwrap();
            assert_eq!(r.status(), 404, "{bad}");
        }
    }

    /// Servidor em todas as interfaces com o endereço do cliente (como o `serve`). Devolve a porta.
    async fn serve_lan(settings: Arc<Settings>) -> u16 {
        let listener = tokio::net::TcpListener::bind("0.0.0.0:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let icons = std::env::temp_dir().join("pkg2ps4-test-sem-icones");
        let app = router(
            Arc::new(Queue::in_memory()),
            Arc::new(Installed::in_memory()),
            Arc::new(Library::in_memory(&icons)),
            settings,
        )
        .into_make_service_with_connect_info::<std::net::SocketAddr>();
        tokio::spawn(async move { axum::serve(listener, app).await });
        port
    }

    #[tokio::test]
    async fn discover_lists_consoles_and_choice_keeps_host_id() {
        use pkg2ps4_ps4::discovery::Found;
        let settings = Arc::new(Settings::in_memory());
        let installed = Arc::new(Installed::in_memory());
        let finder: crate::discovery::Finder = Arc::new(|| {
            Box::pin(async {
                vec![Found {
                    ip: "192.168.0.200".parse().unwrap(),
                    host_id: "2CCC44563FEE".into(),
                    host_name: "PS4-341".into(),
                    firmware: Some("11.00".into()),
                    standby: true,
                }]
            })
        });
        let discovery = Arc::new(Discovery::with_finder(
            settings.clone(),
            installed.clone(),
            finder,
        ));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let icons = std::env::temp_dir().join("pkg2ps4-test-sem-icones");
        let app = router_full(
            Arc::new(Queue::in_memory()),
            installed,
            Arc::new(Library::in_memory(&icons)),
            settings.clone(),
            crate::dialog::native(),
            discovery,
        );
        tokio::spawn(async move { axum::serve(listener, app).await });
        let http = reqwest::Client::new();

        let r: Value = http
            .post(format!("{base}/api/discover"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let c = &r["consoles"][0];
        assert_eq!(c["ip"], "192.168.0.200");
        assert_eq!(c["host_name"], "PS4-341");
        assert_eq!(c["firmware"], "11.00");
        assert_eq!(c["standby"], true);
        assert_eq!(settings.ps4_ip(), None, "buscar não escolhe sozinho");

        let v: Value = http
            .post(format!("{base}/api/settings"))
            .json(&serde_json::json!({
                "ps4_ip": "192.168.0.200", "host_id": "2CCC44563FEE", "host_name": "PS4-341"
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(v["ps4_name"], "PS4-341");
        assert_eq!(
            settings.state().ps4_host_id.as_deref(),
            Some("2CCC44563FEE")
        );
    }

    #[tokio::test]
    async fn settings_get_change_and_event() {
        let q = Arc::new(Queue::in_memory());
        let base = serve(q).await;
        let http = reqwest::Client::new();

        let s: Value = http
            .get(format!("{base}/api/settings"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(s["ps4_ip"], Value::Null);
        assert_eq!(s["remote_access"], false);

        let mut resp = reqwest::get(format!("{base}/api/events")).await.unwrap();
        let ev = read_events(&mut resp, 1).await;
        assert_eq!(ev[0]["settings"]["ps4_ip"], Value::Null);

        let r = http
            .post(format!("{base}/api/settings"))
            .json(&serde_json::json!({ "ps4_ip": "192.168.0" }))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 400);
        let err: Value = r.json().await.unwrap();
        assert!(
            err["error"]["pt"]
                .as_str()
                .unwrap()
                .contains("não é um IP válido")
        );
        assert!(
            err["error"]["en"]
                .as_str()
                .unwrap()
                .contains("not a valid IP address")
        );

        let s: Value = http
            .post(format!("{base}/api/settings"))
            .json(&serde_json::json!({ "ps4_ip": "192.168.0.200" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(s["ps4_ip"], "192.168.0.200");
        let ev = read_events(&mut resp, 1).await;
        assert_eq!(ev[0]["type"], "settings");
        assert_eq!(ev[0]["settings"]["ps4_ip"], "192.168.0.200");
    }

    #[tokio::test]
    async fn settings_test_reports_each_part() {
        let base = serve(Arc::new(Queue::in_memory())).await;
        let http = reqwest::Client::new();
        // Sem IP salvo nem digitado: pede o IP.
        let r = http
            .post(format!("{base}/api/settings/test"))
            .json(&serde_json::json!({}))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 400);
        // Este PC: nada nas portas do payload nem do FTP (recusa = "na rede").
        let r: Value = http
            .post(format!("{base}/api/settings/test"))
            .json(&serde_json::json!({ "ps4_ip": "127.0.0.1" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(r["ip"], "127.0.0.1");
        assert_eq!(r["console"]["status"], "ok");
        assert_eq!(r["payload"]["status"], "warn");
        assert_eq!(r["ftp"]["status"], "fail");
    }

    /// Endereço deste PC na rede local, se houver (o teste de acesso pela rede precisa dele).
    fn lan_ip() -> Option<std::net::IpAddr> {
        let ip = pkg2ps4_ps4::console::local_ip_towards("192.168.0.1".parse().unwrap()).ok()?;
        (!ip.is_loopback() && !ip.is_unspecified()).then_some(ip)
    }

    #[tokio::test]
    async fn remote_access_guard() {
        let settings = Arc::new(Settings::in_memory());
        let port = serve_lan(settings.clone()).await;
        let http = reqwest::Client::new();

        // Deste PC: sempre.
        let r = http
            .get(format!("http://127.0.0.1:{port}/api/settings"))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);

        let Some(ip) = lan_ip() else {
            eprintln!("sem rede local; parte remota do teste pulada");
            return;
        };
        let remote = format!("http://{ip}:{port}");
        let r = http.get(format!("{remote}/")).send().await.unwrap();
        assert_eq!(r.status(), 403);
        assert!(
            r.text()
                .await
                .unwrap()
                .contains("acesso pela rede desligado")
        );
        let r = http
            .get(format!("{remote}/api/settings"))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 403);

        // Ligado: a página da rede abre e recebe eventos.
        http.post(format!("http://127.0.0.1:{port}/api/settings"))
            .json(&serde_json::json!({ "remote_access": true }))
            .send()
            .await
            .unwrap();
        let r = http.get(format!("{remote}/")).send().await.unwrap();
        assert_eq!(r.status(), 200);
        let mut sse = http
            .get(format!("{remote}/api/events"))
            .send()
            .await
            .unwrap();
        let ev = read_events(&mut sse, 1).await;
        assert_eq!(ev[0]["settings"]["remote_access"], true);
        assert!(ev[0]["settings"]["lan_url"].is_null(), "porta 0 em memória");

        // Desligado: a página da rede perde o SSE; a deste PC continua.
        let mut local_sse = http
            .get(format!("http://127.0.0.1:{port}/api/events"))
            .send()
            .await
            .unwrap();
        read_events(&mut local_sse, 1).await;
        settings.update(|s| s.remote_access = false);
        let end = tokio::time::timeout(std::time::Duration::from_secs(5), sse.chunk())
            .await
            .expect("o SSE remoto deveria terminar");
        assert!(matches!(end, Ok(None) | Err(_)), "{end:?}");
        let ev = read_events(&mut local_sse, 1).await;
        assert_eq!(ev[0]["type"], "settings");
        let r = http.get(format!("{remote}/")).send().await.unwrap();
        assert_eq!(r.status(), 403);
    }

    /// Diálogo falso: devolve as respostas da fila; `hold` segura o diálogo aberto até soltar.
    struct FakePicker {
        available: bool,
        answers: parking_lot::Mutex<std::collections::VecDeque<Vec<PathBuf>>>,
        kinds: parking_lot::Mutex<Vec<PickKind>>,
        hold: parking_lot::Mutex<Option<std::sync::mpsc::Receiver<()>>>,
    }

    impl Picker for FakePicker {
        fn available(&self) -> bool {
            self.available
        }
        fn pick(&self, kind: PickKind, _english: bool) -> Vec<PathBuf> {
            self.kinds.lock().push(kind);
            if let Some(rx) = self.hold.lock().take() {
                let _ = rx.recv();
            }
            self.answers.lock().pop_front().unwrap_or_default()
        }
    }

    async fn serve_picker(
        library: Arc<Library>,
        settings: Arc<Settings>,
        picker: Arc<FakePicker>,
    ) -> u16 {
        let listener = tokio::net::TcpListener::bind("0.0.0.0:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let app = router_with_picker(
            Arc::new(Queue::in_memory()),
            Arc::new(Installed::in_memory()),
            library,
            settings,
            picker,
        )
        .into_make_service_with_connect_info::<std::net::SocketAddr>();
        tokio::spawn(async move { axum::serve(listener, app).await });
        port
    }

    #[tokio::test]
    async fn pick_dialog_local_only() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.pkg");
        let b = dir.path().join("b.pkg");
        let cid = "UP0001-CUSA00001_00-GAME000000000001";
        let sfo = SfoBuilder::new().text("CONTENT_ID", cid).build();
        for p in [&a, &b] {
            std::fs::write(p, PkgBuilder::new(cid).sfo(sfo.clone()).body(64).build()).unwrap();
        }
        let (release, hold) = std::sync::mpsc::channel();
        let picker = Arc::new(FakePicker {
            available: true,
            answers: parking_lot::Mutex::new(
                [
                    vec![a.clone(), b.clone()],
                    vec![],
                    vec![a.clone(), dir.path().join("x.txt")],
                    vec![dir.path().to_path_buf()],
                    vec![dir.path().to_path_buf()],
                ]
                .into(),
            ),
            kinds: parking_lot::Mutex::new(Vec::new()),
            hold: parking_lot::Mutex::new(None),
        });
        let library = Arc::new(Library::in_memory(&dir.path().join("icons")));
        let settings = Arc::new(Settings::in_memory());
        let port = serve_picker(library.clone(), settings.clone(), picker.clone()).await;
        let base = format!("http://127.0.0.1:{port}");
        let http = reqwest::Client::new();
        let pick = |kind: &'static str| {
            http.post(format!("{base}/api/library/pick"))
                .json(&serde_json::json!({ "kind": kind }))
                .send()
        };

        let mut sse = http.get(format!("{base}/api/events")).send().await.unwrap();
        assert_eq!(read_events(&mut sse, 1).await[0]["dialog"], true);

        // Dois arquivos.
        let r: Value = pick("files").await.unwrap().json().await.unwrap();
        assert_eq!(r["cancelled"], false);
        assert_eq!(r["added"].as_array().unwrap().len(), 2);
        // Cancelado.
        let r: Value = pick("files").await.unwrap().json().await.unwrap();
        assert_eq!(r["cancelled"], true);
        // Repetido e um que não é PKG.
        let r: Value = pick("files").await.unwrap().json().await.unwrap();
        assert_eq!(r["ignored"].as_array().unwrap().len(), 1);
        assert_eq!(r["errors"].as_array().unwrap().len(), 1);
        assert_eq!(library.state().files.len(), 2);
        // Pasta, depois a mesma de novo.
        let r: Value = pick("folder").await.unwrap().json().await.unwrap();
        assert_eq!(r["added"].as_array().unwrap().len(), 1);
        let r: Value = pick("folder").await.unwrap().json().await.unwrap();
        assert_eq!(r["ignored"].as_array().unwrap().len(), 1);
        assert_eq!(library.state().folders.len(), 1);
        assert_eq!(
            *picker.kinds.lock(),
            [
                PickKind::Files,
                PickKind::Files,
                PickKind::Files,
                PickKind::Folder,
                PickKind::Folder
            ]
        );

        // Um por vez: com um aberto, o segundo pedido volta 409.
        *picker.hold.lock() = Some(hold);
        let first = tokio::spawn(pick("files"));
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while picker.kinds.lock().len() < 6 {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(pick("files").await.unwrap().status(), 409);
        release.send(()).unwrap();
        assert_eq!(first.await.unwrap().unwrap().status(), 200);
        assert_eq!(
            pick("files").await.unwrap().status(),
            200,
            "a vez foi solta"
        );

        // De outro aparelho: nunca abre, e a página nem mostra o botão.
        let Some(ip) = lan_ip() else {
            eprintln!("sem rede local; parte remota do teste pulada");
            return;
        };
        settings.update(|s| s.remote_access = true);
        let remote = format!("http://{ip}:{port}");
        let mut sse = http
            .get(format!("{remote}/api/events"))
            .send()
            .await
            .unwrap();
        assert_eq!(read_events(&mut sse, 1).await[0]["dialog"], false);
        let r = http
            .post(format!("{remote}/api/library/pick"))
            .json(&serde_json::json!({ "kind": "files" }))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 403);
        assert_eq!(picker.kinds.lock().len(), 7, "não abriu de novo");
    }

    #[tokio::test]
    async fn pick_dialog_unavailable() {
        let dir = tempfile::tempdir().unwrap();
        let picker = Arc::new(FakePicker {
            available: false,
            answers: parking_lot::Mutex::default(),
            kinds: parking_lot::Mutex::new(Vec::new()),
            hold: parking_lot::Mutex::new(None),
        });
        let port = serve_picker(
            Arc::new(Library::in_memory(&dir.path().join("icons"))),
            Arc::new(Settings::in_memory()),
            picker.clone(),
        )
        .await;
        let base = format!("http://127.0.0.1:{port}");
        let http = reqwest::Client::new();
        let mut sse = http.get(format!("{base}/api/events")).send().await.unwrap();
        assert_eq!(read_events(&mut sse, 1).await[0]["dialog"], false);
        let r = http
            .post(format!("{base}/api/library/pick"))
            .json(&serde_json::json!({ "kind": "folder" }))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 503);
        assert!(picker.kinds.lock().is_empty());
    }
}
