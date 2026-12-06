//! Fila de instalação: itens, estados, pedidos do usuário e persistência em disco.
//!
//! O estado vive aqui (e não na página): a interface lê a lista completa e depois recebe as mudanças
//! por eventos. Quem avança os estados é o [`crate::worker::Worker`]; a fila só guarda, valida pedidos
//! do usuário e salva.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use parking_lot::Mutex;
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
    /// Tipo para exibição (jogo, update, DLC…).
    pub kind: String,
    #[serde(default)]
    pub version: Option<String>,
    pub size: u64,
    pub state: JobState,
    /// Etapa atual em texto para o usuário.
    #[serde(default)]
    pub step: String,
    #[serde(default)]
    pub request: Option<UserRequest>,
    #[serde(default)]
    pub task_id: Option<i32>,
    /// Token da URL do arquivo (estável entre reinícios, para o console continuar baixando).
    pub file_token: String,
    #[serde(default)]
    pub progress: Progress,
    #[serde(default)]
    pub error: Option<String>,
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
    pub version: Option<String>,
    pub size: u64,
}

impl NewJob {
    /// Monta a partir de um PKG já aberto.
    pub fn from_pkg(file: &pkg2ps4_pkg::PkgFile) -> Self {
        let info = &file.info;
        let title = info
            .title(None)
            .map(|t| t.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| info.content_id().to_owned());
        Self {
            path: file.parts[0].path.clone(),
            content_id: info.content_id().to_owned(),
            title_id: info.title_id().map(str::to_owned),
            title,
            kind: info.kind.label().to_owned(),
            version: info.version().map(str::to_owned),
            size: file.total_size(),
        }
    }
}

/// Mudança na fila, enviada à interface.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    Job { job: Box<Job> },
    Removed { id: String },
}

#[derive(Debug, thiserror::Error)]
pub enum QueueError {
    #[error("item não encontrado na fila")]
    NotFound,
    #[error("este arquivo já está na fila")]
    AlreadyQueued,
    #[error("{0}")]
    Invalid(&'static str),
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
    dirty: bool,
    last_save: Instant,
}

pub struct Queue {
    inner: Mutex<Inner>,
    /// Serializa as gravações (a ordem no disco segue a ordem das mudanças).
    save_lock: Mutex<()>,
    path: Option<PathBuf>,
    events: broadcast::Sender<Event>,
    wake: Notify,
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
                job.step = "retomado após reiniciar".into();
            }
        }
        Ok(Self::with_jobs(Some(path.to_owned()), jobs))
    }

    fn with_jobs(path: Option<PathBuf>, jobs: Vec<Job>) -> Self {
        let (events, _) = broadcast::channel(512);
        Self {
            inner: Mutex::new(Inner {
                jobs,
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

    /// Acrescenta ao fim da fila (nunca limpa o que já está lá).
    pub fn add(&self, new: NewJob) -> Result<Job, QueueError> {
        let job = {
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
                version: new.version,
                size: new.size,
                state: JobState::Queued,
                step: String::new(),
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
            inner.jobs.push(job.clone());
            inner.dirty = true;
            job
        };
        self.emit(Event::Job {
            job: Box::new(job.clone()),
        });
        self.save();
        self.wake.notify_one();
        Ok(job)
    }

    /// Registra um pedido do usuário. Cancelar um item que ainda não chegou ao console vale na hora;
    /// o resto o worker aplica no console.
    pub fn request(&self, id: &str, req: UserRequest) -> Result<Job, QueueError> {
        let job = {
            let mut inner = self.inner.lock();
            let job = inner
                .jobs
                .iter_mut()
                .find(|j| j.id == id)
                .ok_or(QueueError::NotFound)?;
            match (req, job.state) {
                (_, s) if s.is_final() => return Err(QueueError::Invalid("o item já terminou")),
                (UserRequest::Cancel, JobState::Queued) => {
                    job.state = JobState::Cancelled;
                    job.step = String::new();
                    job.finished_at = Some(now_secs());
                }
                (UserRequest::Cancel, _) => job.request = Some(req),
                (UserRequest::Pause, JobState::Transferring) => job.request = Some(req),
                (UserRequest::Pause, _) => {
                    return Err(QueueError::Invalid(
                        "só dá para pausar durante a transferência",
                    ));
                }
                (UserRequest::Resume, JobState::Paused) => job.request = Some(req),
                (UserRequest::Resume, _) => {
                    return Err(QueueError::Invalid("o item não está pausado"));
                }
            }
            job.updated_at = now_secs();
            let job = job.clone();
            inner.dirty = true;
            job
        };
        self.emit(Event::Job {
            job: Box::new(job.clone()),
        });
        self.save();
        self.wake.notify_one();
        Ok(job)
    }

    /// Tira um item terminado (ou ainda na fila) da lista.
    pub fn remove(&self, id: &str) -> Result<(), QueueError> {
        {
            let mut inner = self.inner.lock();
            let pos = inner
                .jobs
                .iter()
                .position(|j| j.id == id)
                .ok_or(QueueError::NotFound)?;
            let state = inner.jobs[pos].state;
            if !(state.is_final() || state == JobState::Queued) {
                return Err(QueueError::Invalid(
                    "cancele o item antes de tirá-lo da lista",
                ));
            }
            inner.jobs.remove(pos);
            inner.dirty = true;
        }
        self.emit(Event::Removed { id: id.to_owned() });
        self.save();
        Ok(())
    }

    /// Tira da lista todos os itens terminados.
    pub fn clear_finished(&self) -> usize {
        let removed: Vec<String> = {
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
            removed
        };
        for id in &removed {
            self.emit(Event::Removed { id: id.clone() });
        }
        if !removed.is_empty() {
            self.save();
        }
        removed.len()
    }

    /// Altera um item (uso do worker) e avisa a interface.
    pub fn update(&self, id: &str, save: Save, f: impl FnOnce(&mut Job)) -> Option<Job> {
        let job = {
            let mut inner = self.inner.lock();
            let job = inner.jobs.iter_mut().find(|j| j.id == id)?;
            f(job);
            job.updated_at = now_secs();
            if job.state.is_final() && job.finished_at.is_none() {
                job.finished_at = Some(job.updated_at);
            }
            let job = job.clone();
            inner.dirty = true;
            job
        };
        self.emit(Event::Job {
            job: Box::new(job.clone()),
        });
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
            version: Some("01.00".into()),
            size: 1000,
        }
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
