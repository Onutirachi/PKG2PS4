//! O que está instalado no console, ligado ao servidor (T042).
//!
//! Uma tarefa em segundo plano varre o console pelo FTP do GoldHEN: ao abrir o servidor, quando o
//! usuário pede, quando um item da fila termina e de tempos em tempos. Nunca varre com um item da fila
//! ocupando a vez (preparando, enviando, transferindo, instalando): a varredura disputa a rede com a
//! transferência e o efeito do FTP sobre o payload durante uma instalação não foi descartado (research
//! §10); o pedido fica esperando a fila liberar.
//!
//! O último resultado fica em disco, para a aba "No PS4" e o aviso "jogo base ausente" já valerem ao
//! abrir com o console desligado. Depois de cada varredura, os Title IDs com jogo base instalado vão
//! para [`Queue::set_installed_bases`].

use std::collections::HashSet;
use std::future::Future;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use pkg2ps4_ps4::ftp::FtpClient;
use pkg2ps4_ps4::installed::{InstalledItem, InstalledKind, MetaCache, PkgMeta};
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{Notify, watch};
use tokio::time::Instant;

use crate::jobs::{Event, JobState, Queue, now_secs};

const STATE_VERSION: u32 = 1;

/// Estado mostrado na interface.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct InstalledState {
    pub items: Vec<InstalledItem>,
    /// Quando a última varredura bem-sucedida terminou (segundos Unix); `None` = nunca.
    pub scanned_at: Option<u64>,
    /// Varrendo agora.
    pub scanning: bool,
    /// Há varredura pedida esperando a fila liberar a vez.
    pub waiting_queue: bool,
    /// Erro da última tentativa (os itens continuam os da última que deu certo).
    pub error: Option<String>,
}

impl InstalledState {
    /// Title IDs com o jogo base instalado.
    pub fn base_title_ids(&self) -> impl Iterator<Item = String> + '_ {
        self.items
            .iter()
            .filter(|i| i.kind == InstalledKind::Game)
            .map(|i| i.title_id.clone())
    }

    /// Metadados já lidos, para a próxima varredura não reler os .pkg que não mudaram.
    fn meta_cache(&self) -> MetaCache {
        self.items
            .iter()
            .filter_map(|i| {
                let meta = PkgMeta {
                    content_id: i.content_id.clone()?,
                    title: i.title.clone(),
                    version: i.version.clone(),
                };
                Some((i.pkg_path.clone(), (i.size, meta)))
            })
            .collect()
    }
}

#[derive(Serialize, Deserialize)]
struct StateFile {
    version: u32,
    scanned_at: Option<u64>,
    items: Vec<InstalledItem>,
}

/// Estado do instalado, compartilhado entre a varredura, a API e os eventos.
pub struct Installed {
    state: watch::Sender<InstalledState>,
    requested: AtomicBool,
    wake: Notify,
    path: Option<PathBuf>,
}

impl Installed {
    /// Só em memória (testes).
    pub fn in_memory() -> Self {
        Self::with_state(None, InstalledState::default())
    }

    /// Abre o último resultado salvo em `path`; arquivo ausente ou ilegível começa vazio.
    pub fn open(path: &Path) -> Self {
        let state = match std::fs::read(path) {
            Ok(data) => match serde_json::from_slice::<StateFile>(&data) {
                Ok(f) => InstalledState {
                    items: f.items,
                    scanned_at: f.scanned_at,
                    ..InstalledState::default()
                },
                Err(e) => {
                    tracing::warn!("{} ilegível ({e}); começando vazio", path.display());
                    InstalledState::default()
                }
            },
            Err(_) => InstalledState::default(),
        };
        Self::with_state(Some(path.to_owned()), state)
    }

    fn with_state(path: Option<PathBuf>, state: InstalledState) -> Self {
        Self {
            state: watch::channel(state).0,
            requested: AtomicBool::new(false),
            wake: Notify::new(),
            path,
        }
    }

    pub fn state(&self) -> InstalledState {
        self.state.borrow().clone()
    }

    /// Avisa a cada mudança do estado.
    pub fn subscribe(&self) -> watch::Receiver<InstalledState> {
        self.state.subscribe()
    }

    /// Pede uma varredura (feita assim que a fila liberar a vez).
    pub fn request_scan(&self) {
        self.requested.store(true, Ordering::SeqCst);
        self.wake.notify_one();
    }

    fn take_request(&self) -> bool {
        self.requested.swap(false, Ordering::SeqCst)
    }

    pub(crate) fn update(&self, f: impl FnOnce(&mut InstalledState)) {
        self.state.send_if_modified(|s| {
            let before = s.clone();
            f(s);
            *s != before
        });
    }

    fn save(&self) {
        let Some(path) = &self.path else { return };
        let data = {
            let s = self.state.borrow();
            serde_json::to_vec_pretty(&StateFile {
                version: STATE_VERSION,
                scanned_at: s.scanned_at,
                items: s.items.clone(),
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
            tracing::warn!("falha ao salvar {}: {e}", path.display());
        }
    }
}

/// De onde vem a lista do instalado (o real é [`FtpSource`]; os testes usam uma simulada).
pub trait InstalledSource: Send + Sync + 'static {
    fn scan(
        &self,
        cache: &mut MetaCache,
    ) -> impl Future<Output = Result<Vec<InstalledItem>, String>> + Send;
}

/// FTP do GoldHEN no console.
pub struct FtpSource {
    pub addr: SocketAddr,
}

impl InstalledSource for FtpSource {
    async fn scan(&self, cache: &mut MetaCache) -> Result<Vec<InstalledItem>, String> {
        let mut ftp = FtpClient::connect(self.addr).await.map_err(|e| {
            format!(
                "o FTP do GoldHEN não respondeu (porta {}): {e}",
                self.addr.port()
            )
        })?;
        let result = pkg2ps4_ps4::installed::scan(&mut ftp, cache).await;
        ftp.quit().await;
        result.map_err(|e| format!("falha ao ler o console pelo FTP: {e}"))
    }
}

#[derive(Debug, Clone)]
pub struct ScanConfig {
    /// Nova varredura depois de uma que deu certo (pega o que mudou direto no console).
    pub refresh_every: Duration,
    /// Nova tentativa depois de uma que falhou (console desligado, em repouso, sem GoldHEN).
    pub retry_after: Duration,
}

impl Default for ScanConfig {
    fn default() -> Self {
        Self {
            refresh_every: Duration::from_secs(10 * 60),
            retry_after: Duration::from_secs(60),
        }
    }
}

fn queue_busy(queue: &Queue) -> bool {
    queue.list().iter().any(|j| j.state.is_active())
}

/// Roda para sempre: varre quando pedido e a fila deixa.
pub async fn run_scanner<S: InstalledSource>(
    installed: Arc<Installed>,
    queue: Arc<Queue>,
    source: S,
    config: ScanConfig,
) {
    let (jobs, mut events) = queue.snapshot_and_subscribe();
    let mut done_seen: HashSet<String> = jobs
        .iter()
        .filter(|j| j.state == JobState::Done)
        .map(|j| j.id.clone())
        .collect();
    let mut cache = {
        let s = installed.state();
        if s.scanned_at.is_some() {
            queue.set_installed_bases(s.base_title_ids());
        }
        s.meta_cache()
    };
    let mut pending = true;
    let mut due = Instant::now() + config.refresh_every;

    loop {
        pending |= installed.take_request();
        if pending && !queue_busy(&queue) {
            pending = false;
            installed.update(|s| {
                s.scanning = true;
                s.waiting_queue = false;
            });
            let result = source.scan(&mut cache).await;
            let ok = result.is_ok();
            installed.update(|s| {
                s.scanning = false;
                match result {
                    Ok(items) => {
                        s.items = items;
                        s.scanned_at = Some(now_secs());
                        s.error = None;
                    }
                    Err(e) => s.error = Some(e),
                }
            });
            if ok {
                installed.save();
                queue.set_installed_bases(installed.state().base_title_ids());
                due = Instant::now() + config.refresh_every;
            } else {
                due = Instant::now() + config.retry_after;
            }
            // Pedidos feitos durante a varredura já foram atendidos por ela.
            installed.take_request();
            continue;
        }
        installed.update(|s| s.waiting_queue = pending);

        tokio::select! {
            _ = tokio::time::sleep_until(due) => pending = true,
            _ = installed.wake.notified() => {}
            ev = events.recv() => match ev {
                Ok(Event::Job { job }) if job.state == JobState::Done => {
                    // Item novo concluído: o console mudou.
                    if done_seen.insert(job.id.clone()) {
                        pending = true;
                    }
                }
                Ok(_) | Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => return,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::{NewJob, Role, Save};
    use parking_lot::Mutex;
    use pkg2ps4_ps4::installed::Storage;

    fn item(kind: InstalledKind, tid: &str) -> InstalledItem {
        InstalledItem {
            kind,
            storage: Storage::Internal,
            title_id: tid.into(),
            dlc_label: None,
            content_id: Some(format!("UP0001-{tid}_00-GAME000000000001")),
            title: Some("Jogo".into()),
            version: Some("01.00".into()),
            size: 1000,
            pkg_path: format!("/user/app/{tid}/app.pkg"),
            icon_path: None,
            error: None,
        }
    }

    /// Fonte simulada: devolve o que estiver em `next` e conta as varreduras.
    #[derive(Clone)]
    struct Fake {
        next: Arc<Mutex<Result<Vec<InstalledItem>, String>>>,
        scans: Arc<Mutex<Vec<usize>>>,
    }

    impl InstalledSource for Fake {
        async fn scan(&self, cache: &mut MetaCache) -> Result<Vec<InstalledItem>, String> {
            self.scans.lock().push(cache.len());
            self.next.lock().clone()
        }
    }

    impl Fake {
        fn returning(items: Vec<InstalledItem>) -> Self {
            Self {
                next: Arc::new(Mutex::new(Ok(items))),
                scans: Arc::default(),
            }
        }
        fn count(&self) -> usize {
            self.scans.lock().len()
        }
    }

    fn patch_job(q: &Queue) -> String {
        q.add(NewJob {
            path: PathBuf::from("/pkgs/patch.pkg"),
            content_id: "UP0001-CUSA00001_00-GAME000000000001".into(),
            title_id: Some("CUSA00001".into()),
            title: "Jogo".into(),
            kind: "update".into(),
            role: Role::Patch,
            version: None,
            size: 10,
        })
        .unwrap()
        .id
    }

    async fn wait_for(mut f: impl FnMut() -> bool) {
        for _ in 0..200 {
            if f() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("condição não chegou");
    }

    fn spawn(installed: &Arc<Installed>, q: &Arc<Queue>, fake: &Fake, config: ScanConfig) {
        tokio::spawn(run_scanner(
            installed.clone(),
            q.clone(),
            fake.clone(),
            config,
        ));
    }

    fn slow() -> ScanConfig {
        ScanConfig {
            refresh_every: Duration::from_secs(3600),
            retry_after: Duration::from_secs(3600),
        }
    }

    #[tokio::test]
    async fn scan_on_start_feeds_base_missing() {
        let q = Arc::new(Queue::in_memory());
        let id = patch_job(&q);
        assert!(q.get(&id).unwrap().base_missing);

        let installed = Arc::new(Installed::in_memory());
        let fake = Fake::returning(vec![item(InstalledKind::Game, "CUSA00001")]);
        spawn(&installed, &q, &fake, slow());
        wait_for(|| installed.state().scanned_at.is_some()).await;
        assert_eq!(installed.state().items.len(), 1);
        assert!(!q.get(&id).unwrap().base_missing);
    }

    #[tokio::test]
    async fn waits_while_queue_busy_then_scans_on_done() {
        let q = Arc::new(Queue::in_memory());
        let id = patch_job(&q);
        q.update(&id, Save::Now, |j| j.state = JobState::Transferring);

        let installed = Arc::new(Installed::in_memory());
        let fake = Fake::returning(vec![]);
        spawn(&installed, &q, &fake, slow());
        wait_for(|| installed.state().waiting_queue).await;
        assert_eq!(fake.count(), 0);

        q.update(&id, Save::Now, |j| j.state = JobState::Done);
        wait_for(|| fake.count() == 1).await;
        wait_for(|| !installed.state().waiting_queue && !installed.state().scanning).await;

        // Pedido manual com a fila livre varre de novo, usando o cache.
        installed.request_scan();
        wait_for(|| fake.count() == 2).await;
    }

    #[tokio::test]
    async fn failure_keeps_last_items_and_retries() {
        let q = Arc::new(Queue::in_memory());
        let installed = Arc::new(Installed::in_memory());
        let fake = Fake::returning(vec![item(InstalledKind::Game, "CUSA00001")]);
        spawn(
            &installed,
            &q,
            &fake,
            ScanConfig {
                refresh_every: Duration::from_millis(50),
                retry_after: Duration::from_millis(50),
            },
        );
        wait_for(|| installed.state().scanned_at.is_some()).await;
        *fake.next.lock() = Err("console fora".into());
        wait_for(|| installed.state().error.is_some()).await;
        let s = installed.state();
        assert_eq!(s.items.len(), 1, "mantém o último resultado");
        // Volta a tentar sozinho.
        *fake.next.lock() = Ok(vec![]);
        wait_for(|| installed.state().error.is_none() && installed.state().items.is_empty()).await;
    }

    #[tokio::test]
    async fn saved_state_reloads_with_cache() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("installed.json");
        let q = Arc::new(Queue::in_memory());
        {
            let installed = Arc::new(Installed::open(&path));
            let fake = Fake::returning(vec![
                item(InstalledKind::Game, "CUSA00001"),
                item(InstalledKind::Patch, "CUSA00002"),
            ]);
            spawn(&installed, &q, &fake, slow());
            wait_for(|| installed.state().scanned_at.is_some()).await;
        }
        let reopened = Installed::open(&path);
        let s = reopened.state();
        assert_eq!(s.items.len(), 2);
        assert!(s.scanned_at.is_some());
        assert_eq!(s.base_title_ids().collect::<Vec<_>>(), ["CUSA00001"]);

        // A próxima varredura já começa com os metadados no cache, e a fila já sabe dos bases antes dela.
        let q2 = Arc::new(Queue::in_memory());
        let id = patch_job(&q2);
        let reopened = Arc::new(reopened);
        let fake = Fake::returning(vec![item(InstalledKind::Game, "CUSA00001")]);
        *fake.next.lock() = Err("console fora".into());
        spawn(&reopened, &q2, &fake, slow());
        wait_for(|| fake.count() == 1).await;
        assert_eq!(fake.scans.lock()[0], 2);
        assert!(!q2.get(&id).unwrap().base_missing);
    }
}
