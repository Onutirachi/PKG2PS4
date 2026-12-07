//! Fila de instalação: itens, estados, pedidos do usuário e persistência em disco.
//!
//! O estado vive aqui (e não na página): a interface lê a lista completa e depois recebe as mudanças
//! por eventos. Quem avança os estados é o [`crate::worker::Worker`]; a fila só guarda, valida pedidos
//! do usuário e salva.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use parking_lot::Mutex;
use pkg2ps4_text::{Localized, Text, text};
use serde::{Deserialize, Serialize};
use tokio::sync::{Notify, broadcast};

/// Intervalo mínimo entre gravações causadas só por progresso.
const LAZY_SAVE: Duration = Duration::from_secs(5);
const STATE_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    /// Na fila, esperando a vez.
    Queued,
    /// Preparando o console (achar ou enviar o payload).
    Preparing,
    /// Registrando a instalação no console.
    Sending,
    /// O console está baixando do PC.
    Transferring,
    /// O console recebeu tudo e está terminando a instalação.
    Installing,
    Done,
    Failed,
    Paused,
    Cancelled,
}

impl JobState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Queued => "na fila",
            Self::Preparing => "preparando o console",
            Self::Sending => "enviando ao console",
            Self::Transferring => "transferindo",
            Self::Installing => "instalando",
            Self::Done => "concluído",
            Self::Failed => "falhou",
            Self::Paused => "pausado",
            Self::Cancelled => "cancelado",
        }
    }

    /// Estado final: nada mais acontece com o item.
    pub fn is_final(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Cancelled)
    }

    /// Há uma tarefa no console ligada ao item.
    pub fn has_console_task(self) -> bool {
        matches!(self, Self::Transferring | Self::Installing | Self::Paused)
    }

    /// Ocupa a vez da fila (só um item começa ou transfere por vez; pausado não ocupa).
    pub fn is_active(self) -> bool {
        matches!(
            self,
            Self::Preparing | Self::Sending | Self::Transferring | Self::Installing
        )
    }
}

/// Papel do PKG dentro do jogo, para ordenar a fila (base → patch → DLC).
///
/// Vem do `CATEGORY` do PARAM.SFO (via [`pkg2ps4_pkg::PkgKind`]), nunca do nome do arquivo.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Jogo ou aplicativo base.
    Base,
    Patch,
    /// DLC com dados ou só licença.
    Dlc,
    /// Desconhecido: não é agrupado nem gera aviso.
    #[default]
    Other,
}

impl Role {
    pub fn from_kind(kind: pkg2ps4_pkg::PkgKind) -> Self {
        use pkg2ps4_pkg::PkgKind as K;
        match kind {
            K::Game | K::App => Self::Base,
            K::Patch => Self::Patch,
            K::Dlc | K::DlcLicense => Self::Dlc,
            K::Other => Self::Other,
        }
    }

    /// Depende do jogo base instalado.
    pub fn needs_base(self) -> bool {
        matches!(self, Self::Patch | Self::Dlc)
    }
}

/// Pedido do usuário que o worker aplica no console na próxima volta.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UserRequest {
    Pause,
    Resume,
    Cancel,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Progress {
    /// Bytes recebidos segundo o console.
    pub console_done: u64,
    pub console_total: u64,
    /// Segundos restantes estimados pelo console.
    pub rest_sec: u32,
    /// Bytes distintos que o PC já serviu.
    pub pc_done: u64,
    /// Velocidade medida no PC, em bytes/s.
    pub speed: u64,
    /// Porcentagem mostrada (a do console quando houver).
    pub percent: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Job {
    pub id: String,
    /// Primeira parte do PKG.
    pub path: PathBuf,
    pub content_id: String,
    #[serde(default)]
    pub title_id: Option<String>,
    pub title: String,
    /// Tipo para exibição (jogo, update, DLC…), em português (CLI).
    pub kind: String,
    /// DLC só de licença (instala como DLC comum, T035).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub license: bool,
    /// Papel para ordenar (base → patch → DLC).
    #[serde(default)]
    pub role: Role,
    /// Update/DLC cujo jogo base não está instalado nem na fila (aviso; o item segue na fila).
    #[serde(default)]
    pub base_missing: bool,
    #[serde(default)]
    pub version: Option<String>,
    pub size: u64,
    pub state: JobState,
    /// Etapa atual em texto para o usuário (vazia = nenhuma).
    #[serde(default)]
    pub step: Text,
    #[serde(default)]
    pub request: Option<UserRequest>,
    #[serde(default)]
    pub task_id: Option<i32>,
    /// Token da URL do arquivo (estável entre reinícios, para o console continuar baixando).
    pub file_token: String,
    #[serde(default)]
    pub progress: Progress,
    #[serde(default)]
    pub error: Option<Text>,
    #[serde(default)]
    pub error_code: Option<u32>,
    pub created_at: u64,
    pub updated_at: u64,
    #[serde(default)]
    pub finished_at: Option<u64>,
}

/// Dados de um PKG para criar um item.
#[derive(Debug, Clone)]
pub struct NewJob {
    pub path: PathBuf,
    pub content_id: String,
    pub title_id: Option<String>,
    pub title: String,
    pub kind: String,
    pub license: bool,
    pub role: Role,
    pub version: Option<String>,
    pub size: u64,
}

impl NewJob {
    /// Monta a partir de um PKG já aberto.
    pub fn from_pkg(file: &pkg2ps4_pkg::PkgFile) -> Self {
        let info = &file.info;
        let title = info
            .title(None)
            .and_then(clean_title)
            .unwrap_or_else(|| info.content_id().to_owned());
        Self {
            path: file.parts[0].path.clone(),
            content_id: info.content_id().to_owned(),
            title_id: info.title_id().map(str::to_owned),
            title,
            kind: info.kind.label().to_owned(),
            license: info.kind == pkg2ps4_pkg::PkgKind::DlcLicense,
            role: Role::from_kind(info.kind),
            version: info.version().map(str::to_owned),
            size: file.total_size(),
        }
    }
}

/// Mudança na fila, enviada à interface.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    Job {
        job: Box<Job>,
    },
    Removed {
        id: String,
    },
    /// A ordem da fila mudou (item inserido no meio): ids de todos os itens, na ordem.
    Order {
        ids: Vec<String>,
    },
}

/// Pedido que a fila recusa. `Display` em português; [`Localized::text`] nas duas línguas.
#[derive(Debug, thiserror::Error)]
pub enum QueueError {
    NotFound,
    AlreadyQueued,
    Invalid(Text),
}

impl Localized for QueueError {
    fn text(&self) -> Text {
        match self {
            Self::NotFound => text!("item não encontrado", "item not found"),
            Self::AlreadyQueued => text!(
                "este arquivo já está indo para o PS4",
                "this file is already on its way to the PS4"
            ),
            Self::Invalid(t) => t.clone(),
        }
    }
}

impl std::fmt::Display for QueueError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text().pt)
    }
}

/// O que [`Queue::enqueue`] fez com o arquivo.
#[derive(Debug, Clone, PartialEq)]
pub enum Enqueued {
    /// Item novo.
    Added(Job),
    /// O item falho ou cancelado do mesmo arquivo voltou para a fila.
    Retried(Job),
    /// Já estava esperando ou em andamento: nada mudou.
    Ignored(Job),
}

/// Quando gravar uma mudança no disco.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Save {
    /// Mudança de estado: grava já.
    Now,
    /// Só progresso: grava no máximo a cada poucos segundos.
    Later,
}

#[derive(Serialize, Deserialize)]
struct StateFile {
    version: u32,
    jobs: Vec<Job>,
}

struct Inner {
    jobs: Vec<Job>,
    /// Title IDs com o jogo base instalado no console (vem da varredura do instalado).
    installed_bases: HashSet<String>,
    dirty: bool,
    last_save: Instant,
}

impl Inner {
    /// Onde entra um item novo: no grupo do seu Title ID entre os que esperam na fila, na ordem
    /// base → patch → DLC; sem grupo, no fim.
    fn insert_pos(&self, title_id: Option<&str>, role: Role) -> usize {
        let end = self.jobs.len();
        let Some(tid) = title_id else { return end };
        if role == Role::Other {
            return end;
        }
        let same = |j: &Job| {
            j.state == JobState::Queued
                && j.role != Role::Other
                && j.title_id.as_deref() == Some(tid)
        };
        if let Some(p) = self.jobs.iter().position(|j| same(j) && j.role > role) {
            return p;
        }
        self.jobs.iter().rposition(same).map_or(end, |p| p + 1)
    }

    /// Recalcula o aviso "jogo base ausente" dos itens não terminados; devolve os que mudaram.
    ///
    /// O jogo base conta como presente se está instalado ou se há um item base do mesmo Title ID
    /// na fila (esperando, em andamento ou concluído).
    fn refresh_base_missing(&mut self) -> Vec<Job> {
        let mut bases: HashSet<&str> = self.installed_bases.iter().map(String::as_str).collect();
        for j in &self.jobs {
            if j.role == Role::Base && !matches!(j.state, JobState::Failed | JobState::Cancelled) {
                if let Some(t) = j.title_id.as_deref() {
                    bases.insert(t);
                }
            }
        }
        let missing: Vec<bool> = self
            .jobs
            .iter()
            .map(|j| {
                j.role.needs_base() && j.title_id.as_deref().is_none_or(|t| !bases.contains(t))
            })
            .collect();
        let mut changed = Vec::new();
        for (j, m) in self.jobs.iter_mut().zip(missing) {
            if !j.state.is_final() && j.base_missing != m {
                j.base_missing = m;
                changed.push(j.clone());
            }
        }
        if !changed.is_empty() {
            self.dirty = true;
        }
        changed
    }
}

pub struct Queue {
    inner: Mutex<Inner>,
    /// Serializa as gravações (a ordem no disco segue a ordem das mudanças).
    save_lock: Mutex<()>,
    path: Option<PathBuf>,
    events: broadcast::Sender<Event>,
    wake: Notify,
}

/// Título em uma linha, sem espaços repetidos (o PARAM.SFO às vezes traz quebras de linha).
pub fn clean_title(title: &str) -> Option<String> {
    let t = title.split_whitespace().collect::<Vec<_>>().join(" ");
    (!t.is_empty()).then_some(t)
}

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl Queue {
    /// Fila só em memória (testes).
    pub fn in_memory() -> Self {
        Self::with_jobs(None, Vec::new())
    }

    /// Abre a fila salva em `path` (cria vazia se não existir).
    ///
    /// Um arquivo ilegível é renomeado para `<nome>.bad-<timestamp>` e a fila começa vazia, para
    /// nunca impedir o programa de abrir. Itens que estavam começando (sem tarefa no console) voltam
    /// para a fila.
    pub fn open(path: &Path) -> std::io::Result<Self> {
        let jobs = match std::fs::read(path) {
            Ok(data) => match serde_json::from_slice::<StateFile>(&data) {
                Ok(state) => state.jobs,
                Err(e) => {
                    let bad = path.with_extension(format!("bad-{}", now_secs()));
                    tracing::warn!(
                        "estado da fila ilegível ({e}); movido para {} e começando vazio",
                        bad.display()
                    );
                    std::fs::rename(path, &bad)?;
                    Vec::new()
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e),
        };
        let mut jobs = jobs;
        for job in &mut jobs {
            if matches!(job.state, JobState::Preparing | JobState::Sending) {
                job.state = JobState::Queued;
                job.step = text!("retomado após reiniciar", "resumed after a restart");
            }
        }
        Ok(Self::with_jobs(Some(path.to_owned()), jobs))
    }

    fn with_jobs(path: Option<PathBuf>, jobs: Vec<Job>) -> Self {
        let (events, _) = broadcast::channel(512);
        Self {
            inner: Mutex::new(Inner {
                jobs,
                installed_bases: HashSet::new(),
                dirty: false,
                last_save: Instant::now(),
            }),
            save_lock: Mutex::new(()),
            path,
            events,
            wake: Notify::new(),
        }
    }

    pub fn list(&self) -> Vec<Job> {
        self.inner.lock().jobs.clone()
    }

    pub fn get(&self, id: &str) -> Option<Job> {
        self.inner.lock().jobs.iter().find(|j| j.id == id).cloned()
    }

    /// Lista atual + assinatura das mudanças seguintes, sem buraco entre as duas.
    pub fn snapshot_and_subscribe(&self) -> (Vec<Job>, broadcast::Receiver<Event>) {
        let inner = self.inner.lock();
        (inner.jobs.clone(), self.events.subscribe())
    }

    /// Espera algo novo para o worker (item adicionado, pedido do usuário).
    pub async fn notified(&self) {
        self.wake.notified().await;
    }

    /// Põe um item na fila (nunca limpa o que já está lá).
    ///
    /// Entra junto dos itens do mesmo Title ID que ainda esperam, na ordem base → patch → DLC; sem
    /// nenhum, vai para o fim. Update/DLC sem o jogo base (nem instalado nem na fila) entra com o
    /// aviso `base_missing`.
    pub fn add(&self, new: NewJob) -> Result<Job, QueueError> {
        let (job, reordered, changed) = {
            let mut inner = self.inner.lock();
            if inner
                .jobs
                .iter()
                .any(|j| j.path == new.path && !j.state.is_final())
            {
                return Err(QueueError::AlreadyQueued);
            }
            let now = now_secs();
            let job = Job {
                id: uuid::Uuid::new_v4().simple().to_string(),
                path: new.path,
                content_id: new.content_id,
                title_id: new.title_id,
                title: new.title,
                kind: new.kind,
                license: new.license,
                role: new.role,
                base_missing: false,
                version: new.version,
                size: new.size,
                state: JobState::Queued,
                step: Text::default(),
                request: None,
                task_id: None,
                file_token: uuid::Uuid::new_v4().simple().to_string(),
                progress: Progress::default(),
                error: None,
                error_code: None,
                created_at: now,
                updated_at: now,
                finished_at: None,
            };
            let pos = inner.insert_pos(job.title_id.as_deref(), job.role);
            let reordered = pos < inner.jobs.len();
            inner.jobs.insert(pos, job);
            inner.dirty = true;
            let mut changed = inner.refresh_base_missing();
            let job = inner.jobs[pos].clone();
            changed.retain(|j| j.id != job.id);
            let order = reordered.then(|| inner.jobs.iter().map(|j| j.id.clone()).collect());
            (job, order, changed)
        };
        self.emit(Event::Job {
            job: Box::new(job.clone()),
        });
        if let Some(ids) = reordered {
            self.emit(Event::Order { ids });
        }
        self.emit_jobs(changed);
        self.save();
        self.wake.notify_one();
        Ok(job)
    }

    /// Põe um arquivo na fila sem duplicar (é o que a interface usa).
    ///
    /// O mesmo arquivo esperando ou em andamento: nada muda ([`Enqueued::Ignored`]). Falho ou
    /// cancelado: volta pelo [`Queue::retry`] do mesmo item ([`Enqueued::Retried`]). Senão, ou se só
    /// há um item concluído, entra um item novo ([`Enqueued::Added`]).
    pub fn enqueue(&self, new: NewJob) -> Result<Enqueued, QueueError> {
        let retry = {
            let inner = self.inner.lock();
            if let Some(j) = inner
                .jobs
                .iter()
                .find(|j| j.path == new.path && !j.state.is_final())
            {
                return Ok(Enqueued::Ignored(j.clone()));
            }
            inner
                .jobs
                .iter()
                .filter(|j| {
                    j.path == new.path && matches!(j.state, JobState::Failed | JobState::Cancelled)
                })
                .max_by_key(|j| j.updated_at)
                .map(|j| j.id.clone())
        };
        match retry {
            Some(id) => self.retry(&id).map(Enqueued::Retried),
            None => self.add(new).map(Enqueued::Added),
        }
    }

    /// Informa quais Title IDs têm o jogo base instalado no console (varredura do instalado) e
    /// recalcula os avisos "jogo base ausente".
    pub fn set_installed_bases(&self, title_ids: impl IntoIterator<Item = String>) {
        let changed = {
            let mut inner = self.inner.lock();
            inner.installed_bases = title_ids.into_iter().collect();
            inner.refresh_base_missing()
        };
        if !changed.is_empty() {
            self.emit_jobs(changed);
            self.save();
        }
    }

    fn emit_jobs(&self, jobs: Vec<Job>) {
        for job in jobs {
            self.emit(Event::Job { job: Box::new(job) });
        }
    }

    /// Registra um pedido do usuário. Cancelar um item que ainda não chegou ao console vale na hora;
    /// o resto o worker aplica no console.
    pub fn request(&self, id: &str, req: UserRequest) -> Result<Job, QueueError> {
        let (job, changed) = {
            let mut inner = self.inner.lock();
            let job = inner
                .jobs
                .iter_mut()
                .find(|j| j.id == id)
                .ok_or(QueueError::NotFound)?;
            match (req, job.state) {
                (_, s) if s.is_final() => {
                    return Err(QueueError::Invalid(text!(
                        "o item já terminou",
                        "the item has already finished"
                    )));
                }
                (UserRequest::Cancel, JobState::Queued) => {
                    job.state = JobState::Cancelled;
                    job.step = Text::default();
                    job.finished_at = Some(now_secs());
                }
                (UserRequest::Cancel, _) => job.request = Some(req),
                (UserRequest::Pause, JobState::Transferring) => job.request = Some(req),
                (UserRequest::Pause, _) => {
                    return Err(QueueError::Invalid(text!(
                        "só dá para pausar durante a transferência",
                        "it can only be paused while transferring"
                    )));
                }
                (UserRequest::Resume, JobState::Paused) => job.request = Some(req),
                (UserRequest::Resume, _) => {
                    return Err(QueueError::Invalid(text!(
                        "o item não está pausado",
                        "the item is not paused"
                    )));
                }
            }
            job.updated_at = now_secs();
            let job = job.clone();
            inner.dirty = true;
            (job, inner.refresh_base_missing())
        };
        self.emit(Event::Job {
            job: Box::new(job.clone()),
        });
        self.emit_jobs(changed);
        self.save();
        self.wake.notify_one();
        Ok(job)
    }

    /// Põe de novo na fila um item que falhou ou foi cancelado (tarefa do console já removida pelo
    /// worker). Começa do zero, com outro token de URL, e vai para o grupo do seu Title ID entre os
    /// que esperam, como um item novo; sem grupo, para o fim.
    pub fn retry(&self, id: &str) -> Result<Job, QueueError> {
        let (job, order, changed) = {
            let mut inner = self.inner.lock();
            let pos = inner
                .jobs
                .iter()
                .position(|j| j.id == id)
                .ok_or(QueueError::NotFound)?;
            let old = &inner.jobs[pos];
            if !matches!(old.state, JobState::Failed | JobState::Cancelled) {
                return Err(QueueError::Invalid(text!(
                    "só dá para tentar de novo um item que falhou ou foi cancelado",
                    "only a failed or cancelled item can be tried again"
                )));
            }
            if inner
                .jobs
                .iter()
                .any(|j| j.id != id && j.path == old.path && !j.state.is_final())
            {
                return Err(QueueError::AlreadyQueued);
            }
            let mut job = inner.jobs.remove(pos);
            job.state = JobState::Queued;
            job.step = Text::default();
            job.request = None;
            job.task_id = None;
            job.file_token = uuid::Uuid::new_v4().simple().to_string();
            job.progress = Progress::default();
            job.error = None;
            job.error_code = None;
            job.finished_at = None;
            job.updated_at = now_secs();
            let new_pos = inner.insert_pos(job.title_id.as_deref(), job.role);
            inner.jobs.insert(new_pos, job);
            inner.dirty = true;
            let mut changed = inner.refresh_base_missing();
            let job = inner.jobs[new_pos].clone();
            changed.retain(|j| j.id != job.id);
            let order = (new_pos != pos).then(|| inner.jobs.iter().map(|j| j.id.clone()).collect());
            (job, order, changed)
        };
        self.emit(Event::Job {
            job: Box::new(job.clone()),
        });
        if let Some(ids) = order {
            self.emit(Event::Order { ids });
        }
        self.emit_jobs(changed);
        self.save();
        self.wake.notify_one();
        Ok(job)
    }

    /// Tira um item terminado (ou ainda na fila) da lista.
    pub fn remove(&self, id: &str) -> Result<(), QueueError> {
        let changed = {
            let mut inner = self.inner.lock();
            let pos = inner
                .jobs
                .iter()
                .position(|j| j.id == id)
                .ok_or(QueueError::NotFound)?;
            let state = inner.jobs[pos].state;
            if !(state.is_final() || state == JobState::Queued) {
                return Err(QueueError::Invalid(text!(
                    "cancele o item antes de tirá-lo da lista",
                    "cancel the item before removing it from the list"
                )));
            }
            inner.jobs.remove(pos);
            inner.dirty = true;
            inner.refresh_base_missing()
        };
        self.emit(Event::Removed { id: id.to_owned() });
        self.emit_jobs(changed);
        self.save();
        Ok(())
    }

    /// Tira da lista todos os itens terminados.
    pub fn clear_finished(&self) -> usize {
        let (removed, changed) = {
            let mut inner = self.inner.lock();
            let removed = inner
                .jobs
                .iter()
                .filter(|j| j.state.is_final())
                .map(|j| j.id.clone())
                .collect::<Vec<_>>();
            inner.jobs.retain(|j| !j.state.is_final());
            if !removed.is_empty() {
                inner.dirty = true;
            }
            (removed, inner.refresh_base_missing())
        };
        for id in &removed {
            self.emit(Event::Removed { id: id.clone() });
        }
        self.emit_jobs(changed);
        if !removed.is_empty() {
            self.save();
        }
        removed.len()
    }

    /// Altera um item (uso do worker) e avisa a interface.
    pub fn update(&self, id: &str, save: Save, f: impl FnOnce(&mut Job)) -> Option<Job> {
        let (job, changed) = {
            let mut inner = self.inner.lock();
            let job = inner.jobs.iter_mut().find(|j| j.id == id)?;
            f(job);
            job.updated_at = now_secs();
            if job.state.is_final() && job.finished_at.is_none() {
                job.finished_at = Some(job.updated_at);
            }
            let job = job.clone();
            inner.dirty = true;
            // Um jogo base que falhou deixa seus updates/DLCs sem base.
            let changed = if job.role == Role::Base && job.state.is_final() {
                inner.refresh_base_missing()
            } else {
                Vec::new()
            };
            (job, changed)
        };
        self.emit(Event::Job {
            job: Box::new(job.clone()),
        });
        self.emit_jobs(changed);
        match save {
            Save::Now => self.save(),
            Save::Later => self.flush_if_due(),
        }
        Some(job)
    }

    /// Grava se houver mudança pendente há tempo suficiente.
    pub fn flush_if_due(&self) {
        let due = {
            let inner = self.inner.lock();
            inner.dirty && inner.last_save.elapsed() >= LAZY_SAVE
        };
        if due {
            self.save();
        }
    }

    /// Grava agora (escreve num temporário e renomeia, para nunca deixar um arquivo pela metade).
    pub fn save(&self) {
        let Some(path) = &self.path else {
            self.inner.lock().dirty = false;
            return;
        };
        let _order = self.save_lock.lock();
        let data = {
            let mut inner = self.inner.lock();
            inner.dirty = false;
            inner.last_save = Instant::now();
            serde_json::to_vec_pretty(&StateFile {
                version: STATE_VERSION,
                jobs: inner.jobs.clone(),
            })
        };
        let result = data.map_err(std::io::Error::other).and_then(|data| {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let tmp = path.with_extension("tmp");
            std::fs::write(&tmp, data)?;
            std::fs::rename(&tmp, path)
        });
        if let Err(e) = result {
            self.inner.lock().dirty = true;
            tracing::warn!("falha ao salvar a fila em {}: {e}", path.display());
        }
    }

    /// Anota uma falha em `failures.log` (um JSON por linha), ao lado do arquivo da fila. O "Tentar de
    /// novo" apaga o erro do item; o log guarda o histórico para diagnóstico.
    pub fn log_failure(&self, job: &Job) {
        let Some(path) = &self.path else { return };
        let log = path.with_file_name("failures.log");
        let line = serde_json::json!({
            "at": now_secs(),
            "id": job.id,
            "content_id": job.content_id,
            "title": job.title,
            "path": job.path,
            "task_id": job.task_id,
            "error": job.error.as_ref().map(|e| &e.pt),
            "error_code": job.error_code.map(|c| format!("0x{c:08x}")),
        });
        let result = (|| {
            use std::io::Write;
            if let Some(dir) = log.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let mut f = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&log)?;
            writeln!(f, "{line}")
        })();
        if let Err(e) = result {
            tracing::warn!("falha ao anotar em {}: {e}", log.display());
        }
    }

    fn emit(&self, event: Event) {
        // Sem ninguém ouvindo não é erro.
        let _ = self.events.send(event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new_job(name: &str) -> NewJob {
        NewJob {
            path: PathBuf::from(format!("/pkgs/{name}.pkg")),
            content_id: format!("UP0001-CUSA00001_00-{name:0>16}"),
            title_id: Some("CUSA00001".into()),
            title: name.into(),
            kind: "jogo".into(),
            license: false,
            role: Role::Other,
            version: Some("01.00".into()),
            size: 1000,
        }
    }

    /// Item de um jogo: `name` vira o título e o caminho.
    fn pkg(name: &str, title_id: &str, role: Role) -> NewJob {
        NewJob {
            title_id: Some(title_id.into()),
            role,
            ..new_job(name)
        }
    }

    fn titles(q: &Queue) -> Vec<String> {
        q.list().into_iter().map(|j| j.title).collect()
    }

    fn missing(q: &Queue, title: &str) -> bool {
        q.list()
            .into_iter()
            .find(|j| j.title == title)
            .unwrap()
            .base_missing
    }

    #[test]
    fn add_groups_by_title_id_base_patch_dlc() {
        let q = Queue::in_memory();
        // Adicionados fora de ordem e misturados entre dois jogos.
        q.add(pkg("a-dlc", "CUSA00001", Role::Dlc)).unwrap();
        q.add(pkg("b-patch", "CUSA00002", Role::Patch)).unwrap();
        q.add(pkg("a-patch", "CUSA00001", Role::Patch)).unwrap();
        q.add(pkg("a-base", "CUSA00001", Role::Base)).unwrap();
        q.add(pkg("b-base", "CUSA00002", Role::Base)).unwrap();
        q.add(pkg("a-dlc2", "CUSA00001", Role::Dlc)).unwrap();
        q.add(pkg("outro", "CUSA00003", Role::Other)).unwrap();
        assert_eq!(
            titles(&q),
            [
                "a-base", "a-patch", "a-dlc", "a-dlc2", "b-base", "b-patch", "outro"
            ]
        );
    }

    #[test]
    fn add_never_jumps_ahead_of_started_items() {
        let q = Queue::in_memory();
        let base = q.add(pkg("a-base", "CUSA00001", Role::Base)).unwrap();
        let patch = q.add(pkg("a-patch", "CUSA00001", Role::Patch)).unwrap();
        q.update(&patch.id, Save::Now, |j| j.state = JobState::Transferring);
        q.add(pkg("b", "CUSA00002", Role::Base)).unwrap();
        // O patch já começou: o novo base do mesmo jogo não passa na frente dele (só dos que esperam).
        q.update(&base.id, Save::Now, |j| j.state = JobState::Done);
        q.add(pkg("a-dlc", "CUSA00001", Role::Dlc)).unwrap();
        assert_eq!(titles(&q), ["a-base", "a-patch", "b", "a-dlc"]);
    }

    #[test]
    fn insert_in_the_middle_announces_new_order() {
        let q = Queue::in_memory();
        q.add(pkg("a-patch", "CUSA00001", Role::Patch)).unwrap();
        let mut rx = q.events.subscribe();
        let base = q.add(pkg("a-base", "CUSA00001", Role::Base)).unwrap();
        let mut got = Vec::new();
        while let Ok(e) = rx.try_recv() {
            got.push(e);
        }
        let ids: Vec<_> = q.list().into_iter().map(|j| j.id).collect();
        assert_eq!(ids[0], base.id);
        assert!(got.contains(&Event::Order { ids }), "{got:?}");
        // O patch perdeu o aviso de base ausente.
        assert!(got.iter().any(
            |e| matches!(e, Event::Job { job } if job.title == "a-patch" && !job.base_missing)
        ));
    }

    #[test]
    fn base_missing_follows_queue_and_installed() {
        let q = Queue::in_memory();
        let patch = q.add(pkg("a-patch", "CUSA00001", Role::Patch)).unwrap();
        assert!(patch.base_missing);
        let dlc = q.add(pkg("a-dlc", "CUSA00001", Role::Dlc)).unwrap();
        assert!(dlc.base_missing);
        let base = q.add(pkg("a-base", "CUSA00001", Role::Base)).unwrap();
        assert!(!base.base_missing);
        assert!(!missing(&q, "a-patch") && !missing(&q, "a-dlc"));

        // Cancelar o base volta o aviso.
        q.request(&base.id, UserRequest::Cancel).unwrap();
        assert!(missing(&q, "a-patch") && missing(&q, "a-dlc"));

        // Instalado no console resolve.
        q.set_installed_bases(["CUSA00001".to_owned()]);
        assert!(!missing(&q, "a-patch"));
        q.set_installed_bases([]);
        assert!(missing(&q, "a-patch"));

        // Base que falha no console também deixa sem base; concluído conta como presente.
        let base2 = q.add(pkg("a-base2", "CUSA00001", Role::Base)).unwrap();
        assert!(!missing(&q, "a-patch"));
        q.update(&base2.id, Save::Now, |j| j.state = JobState::Done);
        assert!(!missing(&q, "a-patch"));
        q.clear_finished();
        assert!(missing(&q, "a-patch"));
        let base3 = q.add(pkg("a-base3", "CUSA00001", Role::Base)).unwrap();
        q.update(&base3.id, Save::Now, |j| j.state = JobState::Failed);
        assert!(missing(&q, "a-patch"));

        // Item de outro tipo nunca recebe aviso.
        assert!(
            !q.add(pkg("x", "CUSA00009", Role::Other))
                .unwrap()
                .base_missing
        );
    }

    #[test]
    fn add_appends_and_rejects_duplicates() {
        let q = Queue::in_memory();
        let a = q.add(new_job("a")).unwrap();
        q.add(new_job("b")).unwrap();
        assert!(matches!(
            q.add(new_job("a")),
            Err(QueueError::AlreadyQueued)
        ));
        let ids: Vec<_> = q.list().into_iter().map(|j| j.title).collect();
        assert_eq!(ids, ["a", "b"]);
        // Depois de terminado, o mesmo arquivo pode voltar.
        q.request(&a.id, UserRequest::Cancel).unwrap();
        q.add(new_job("a")).unwrap();
        assert_eq!(q.list().len(), 3);
    }

    #[test]
    fn enqueue_never_duplicates() {
        let q = Queue::in_memory();
        let a = match q.enqueue(new_job("a")).unwrap() {
            Enqueued::Added(j) => j,
            other => panic!("{other:?}"),
        };
        // Esperando: ignorado.
        assert!(matches!(q.enqueue(new_job("a")).unwrap(), Enqueued::Ignored(j) if j.id == a.id));
        // Em andamento: ignorado.
        q.update(&a.id, Save::Now, |j| j.state = JobState::Transferring);
        assert!(matches!(q.enqueue(new_job("a")).unwrap(), Enqueued::Ignored(j) if j.id == a.id));
        // Falhou: o mesmo item volta, sem item novo.
        q.update(&a.id, Save::Now, |j| {
            j.state = JobState::Failed;
            j.error = Some(Text::same("x"));
        });
        match q.enqueue(new_job("a")).unwrap() {
            Enqueued::Retried(j) => {
                assert_eq!(j.id, a.id);
                assert_eq!(j.state, JobState::Queued);
                assert_eq!(j.error, None);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(q.list().len(), 1);
        // Cancelado: idem.
        q.request(&a.id, UserRequest::Cancel).unwrap();
        assert!(matches!(q.enqueue(new_job("a")).unwrap(), Enqueued::Retried(j) if j.id == a.id));
        assert_eq!(q.list().len(), 1);
        // Concluído: entra um item novo.
        q.update(&a.id, Save::Now, |j| j.state = JobState::Done);
        assert!(matches!(q.enqueue(new_job("a")).unwrap(), Enqueued::Added(j) if j.id != a.id));
        assert_eq!(q.list().len(), 2);
    }

    #[test]
    fn requests_are_validated() {
        let q = Queue::in_memory();
        let a = q.add(new_job("a")).unwrap();
        assert!(matches!(
            q.request(&a.id, UserRequest::Pause),
            Err(QueueError::Invalid(_))
        ));
        assert!(matches!(
            q.request("nada", UserRequest::Cancel),
            Err(QueueError::NotFound)
        ));
        q.update(&a.id, Save::Now, |j| j.state = JobState::Transferring);
        let j = q.request(&a.id, UserRequest::Pause).unwrap();
        assert_eq!(j.request, Some(UserRequest::Pause));
        assert_eq!(j.state, JobState::Transferring);
        assert!(matches!(q.remove(&a.id), Err(QueueError::Invalid(_))));
    }

    #[test]
    fn cancel_queued_is_immediate_and_removable() {
        let q = Queue::in_memory();
        let a = q.add(new_job("a")).unwrap();
        let j = q.request(&a.id, UserRequest::Cancel).unwrap();
        assert_eq!(j.state, JobState::Cancelled);
        assert!(j.finished_at.is_some());
        assert_eq!(q.clear_finished(), 1);
        assert!(q.list().is_empty());
    }

    #[test]
    fn retry_requeues_failed_or_cancelled_from_scratch() {
        let q = Queue::in_memory();
        let base = q.add(pkg("base", "CUSA00001", Role::Base)).unwrap();
        let patch = q.add(pkg("patch", "CUSA00001", Role::Patch)).unwrap();
        let other = q.add(pkg("outro", "CUSA00002", Role::Base)).unwrap();

        // Só item que falhou ou foi cancelado.
        assert!(matches!(q.retry(&base.id), Err(QueueError::Invalid(_))));
        assert!(matches!(q.retry("nada"), Err(QueueError::NotFound)));

        // O base falhou no meio da transferência; o patch ficou sem base.
        q.update(&base.id, Save::Now, |j| {
            j.state = JobState::Transferring;
            j.task_id = Some(3);
            j.progress.percent = 40.0;
        });
        q.update(&base.id, Save::Now, |j| {
            j.state = JobState::Failed;
            j.error = Some(Text::same("erro"));
            j.error_code = Some(0x8099_0015);
        });
        assert!(missing(&q, "patch"));

        let (_, mut rx) = q.snapshot_and_subscribe();
        let j = q.retry(&base.id).unwrap();
        assert_eq!(j.state, JobState::Queued);
        assert_eq!(j.task_id, None);
        assert_eq!(j.error, None);
        assert_eq!(j.error_code, None);
        assert_eq!(j.finished_at, None);
        assert_eq!(j.progress, Progress::default());
        assert_ne!(j.file_token, base.file_token, "URL nova");
        // Volta antes do patch do mesmo jogo, que ainda espera; o patch volta a ter base.
        assert_eq!(titles(&q), ["base", "patch", "outro"]);
        assert!(!missing(&q, "patch"));
        assert!(matches!(rx.try_recv().unwrap(), Event::Job { job } if job.id == base.id));

        // Sem grupo esperando: vai para o fim e a página recebe a ordem nova.
        q.request(&other.id, UserRequest::Cancel).unwrap();
        q.update(&base.id, Save::Now, |j| j.state = JobState::Transferring);
        q.update(&patch.id, Save::Now, |j| j.state = JobState::Done);
        let (_, mut rx) = q.snapshot_and_subscribe();
        q.retry(&other.id).unwrap();
        assert_eq!(titles(&q), ["base", "patch", "outro"]);
        assert!(matches!(rx.try_recv().unwrap(), Event::Job { .. }));
        assert!(rx.try_recv().is_err(), "mesma posição: sem evento order");

        q.update(&patch.id, Save::Now, |j| j.state = JobState::Failed);
        q.update(&base.id, Save::Now, |j| j.state = JobState::Done);
        let (_, mut rx) = q.snapshot_and_subscribe();
        q.retry(&patch.id).unwrap();
        assert_eq!(titles(&q), ["base", "outro", "patch"]);
        assert!(matches!(rx.try_recv().unwrap(), Event::Job { .. }));
        assert!(matches!(rx.try_recv().unwrap(), Event::Order { ids } if ids[2] == patch.id));

        // O mesmo arquivo já voltou à fila por outro item: recusa.
        q.update(&patch.id, Save::Now, |j| j.state = JobState::Cancelled);
        let again = q.add(pkg("patch", "CUSA00001", Role::Patch)).unwrap();
        assert!(matches!(q.retry(&patch.id), Err(QueueError::AlreadyQueued)));
        q.remove(&again.id).unwrap();
        q.retry(&patch.id).unwrap();
    }

    #[test]
    fn events_follow_snapshot() {
        let q = Queue::in_memory();
        q.add(new_job("a")).unwrap();
        let (snap, mut rx) = q.snapshot_and_subscribe();
        assert_eq!(snap.len(), 1);
        let b = q.add(new_job("b")).unwrap();
        q.remove(&b.id).unwrap();
        assert!(matches!(rx.try_recv().unwrap(), Event::Job { job } if job.id == b.id));
        assert_eq!(rx.try_recv().unwrap(), Event::Removed { id: b.id });
    }

    #[test]
    fn persists_and_restores() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data").join("queue.json");
        let (a, b) = {
            let q = Queue::open(&path).unwrap();
            let a = q.add(new_job("a")).unwrap();
            let b = q.add(new_job("b")).unwrap();
            q.update(&a.id, Save::Now, |j| {
                j.state = JobState::Transferring;
                j.task_id = Some(7);
            });
            q.update(&b.id, Save::Now, |j| j.state = JobState::Preparing);
            // Progresso não grava na hora...
            q.update(&a.id, Save::Later, |j| j.progress.percent = 50.0);
            (a, b)
        };
        let q = Queue::open(&path).unwrap();
        let ja = q.get(&a.id).unwrap();
        assert_eq!(ja.state, JobState::Transferring);
        assert_eq!(ja.task_id, Some(7));
        assert_eq!(ja.file_token, a.file_token);
        assert_eq!(
            ja.progress.percent, 0.0,
            "progresso só grava depois de alguns segundos"
        );
        // ...e quem estava começando volta para a fila.
        assert_eq!(q.get(&b.id).unwrap().state, JobState::Queued);
    }

    #[test]
    fn failures_are_appended_to_log() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data").join("queue.json");
        let q = Queue::open(&path).unwrap();
        let a = q.add(new_job("a")).unwrap();
        for msg in ["primeira", "segunda"] {
            let j = q
                .update(&a.id, Save::Now, |j| {
                    j.state = JobState::Failed;
                    j.task_id = Some(103);
                    j.error = Some(Text::same(msg));
                    j.error_code = Some(0x8099_0004);
                })
                .unwrap();
            q.log_failure(&j);
        }
        let text = std::fs::read_to_string(dir.path().join("data").join("failures.log")).unwrap();
        let lines: Vec<serde_json::Value> = text
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["error"], "primeira");
        assert_eq!(lines[1]["error"], "segunda");
        assert_eq!(lines[1]["error_code"], "0x80990004");
        assert_eq!(lines[1]["task_id"], 103);
        assert_eq!(lines[1]["content_id"], a.content_id);
        // Sem arquivo da fila, não grava nada (nem falha).
        Queue::in_memory().log_failure(&a);
    }

    #[test]
    fn unreadable_state_is_moved_aside() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("queue.json");
        std::fs::write(&path, b"{ isto nao e json").unwrap();
        let q = Queue::open(&path).unwrap();
        assert!(q.list().is_empty());
        let names: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert!(
            names.iter().any(|n| n.starts_with("queue.bad-")),
            "{names:?}"
        );
    }
}
