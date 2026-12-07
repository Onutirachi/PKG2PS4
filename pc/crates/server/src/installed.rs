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
//!
//! Ícones (T050): depois de uma varredura que deu certo, a mesma tarefa baixa pelo FTP os ícones que
//! ainda não estão no cache (`installed-icons/` na pasta de dados, nomeados pelo hash do conteúdo,
//! como os da biblioteca). Cada ícone do console guarda um carimbo com as versões dos itens que o
//! usam: instalar um update (que pode trocar o ícone em `appmeta`) muda o carimbo e o ícone é baixado
//! de novo. Para no meio se a fila começar um item; o que faltou fica para a próxima varredura.
//!
//! Espaço no console: depois de uma varredura que deu certo, pergunta ao payload (se algum estiver
//! respondendo; não envia o payload só para isso) o total e o livre do interno e do externo. Sem
//! resposta, fica o da última vez.

use pkg2ps4_text::{Localized, Text, text};
use std::collections::{BTreeMap, HashSet};
use std::future::Future;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use pkg2ps4_ps4::ftp::{FTP_PORT, FtpClient};
use pkg2ps4_ps4::installed::{InstalledItem, InstalledKind, MetaCache, PkgMeta};
use pkg2ps4_ps4::payload::{DiskSpace, PayloadClient};
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{Notify, watch};
use tokio::time::Instant;

use crate::icons;
use crate::jobs::{Event, JobState, Queue, now_secs};
use crate::settings::Settings;

const STATE_VERSION: u32 = 1;
/// Maior ícone aceito (o icon0.png do PS4 tem 512×512 e costuma ficar abaixo de 1 MB).
const MAX_ICON: usize = 4 * 1024 * 1024;

/// Ícone do console já baixado.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IconRef {
    /// Nome no cache (servido em `/api/installed/icons/<nome>.png`).
    pub name: String,
    /// Versões dos itens que usam o ícone quando foi baixado; se mudar, baixa de novo.
    pub stamp: String,
}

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
    pub error: Option<Text>,
    /// Ícones já baixados, pelo caminho no console ([`InstalledItem::icon_path`]).
    pub icons: BTreeMap<String, IconRef>,
    /// Espaço no console da última vez que o payload respondeu.
    pub storage: Option<DiskSpace>,
}

impl InstalledState {
    /// Title IDs com o jogo base instalado, mais os das outras edições cujas DLCs esses jogos aceitam
    /// (para a DLC de outra edição, o jogo instalado conta como base).
    pub fn base_title_ids(&self) -> impl Iterator<Item = String> + '_ {
        self.items
            .iter()
            .filter(|i| i.kind == InstalledKind::Game)
            .flat_map(|i| {
                std::iter::once(i.title_id.clone()).chain(i.addcont.iter().flatten().cloned())
            })
    }

    /// Metadados já lidos, para a próxima varredura não reler os .pkg que não mudaram.
    fn meta_cache(&self) -> MetaCache {
        self.items
            .iter()
            .filter_map(|i| {
                // Jogo lido por versão antiga (sem `addcont`): relê.
                if i.kind == InstalledKind::Game && i.addcont.is_none() {
                    return None;
                }
                let meta = PkgMeta {
                    content_id: i.content_id.clone()?,
                    title: i.title.clone(),
                    version: i.version.clone(),
                    addcont: i.addcont.clone().unwrap_or_default(),
                };
                Some((i.pkg_path.clone(), (i.size, meta)))
            })
            .collect()
    }

    /// Carimbo de cada ícone usado pelos itens: as versões dos itens que o usam.
    fn icon_stamps(&self) -> BTreeMap<String, String> {
        let mut out: BTreeMap<String, Vec<&str>> = BTreeMap::new();
        for i in &self.items {
            if let Some(p) = &i.icon_path {
                out.entry(p.clone())
                    .or_default()
                    .push(i.version.as_deref().unwrap_or("?"));
            }
        }
        out.into_iter()
            .map(|(p, mut v)| {
                v.sort_unstable();
                v.dedup();
                (p, v.join(","))
            })
            .collect()
    }
}

#[derive(Serialize, Deserialize)]
struct StateFile {
    version: u32,
    scanned_at: Option<u64>,
    items: Vec<InstalledItem>,
    #[serde(default)]
    icons: BTreeMap<String, IconRef>,
    #[serde(default)]
    storage: Option<DiskSpace>,
}

/// Estado do instalado, compartilhado entre a varredura, a API e os eventos.
pub struct Installed {
    state: watch::Sender<InstalledState>,
    requested: AtomicBool,
    wake: Notify,
    path: Option<PathBuf>,
    /// Pasta dos ícones; `None` (testes) não baixa ícones.
    icons: Option<PathBuf>,
}

impl Installed {
    /// Só em memória (testes).
    pub fn in_memory() -> Self {
        Self::with_state(None, None, InstalledState::default())
    }

    /// Abre o último resultado salvo em `path`; arquivo ausente ou ilegível começa vazio. Os ícones
    /// do console ficam em `icons`.
    pub fn open(path: &Path, icons: &Path) -> Self {
        let state = match std::fs::read(path) {
            Ok(data) => match serde_json::from_slice::<StateFile>(&data) {
                Ok(f) => InstalledState {
                    items: f.items,
                    scanned_at: f.scanned_at,
                    icons: f.icons,
                    storage: f.storage,
                    ..InstalledState::default()
                },
                Err(e) => {
                    tracing::warn!("{} ilegível ({e}); começando vazio", path.display());
                    InstalledState::default()
                }
            },
            Err(_) => InstalledState::default(),
        };
        Self::with_state(Some(path.to_owned()), Some(icons.to_owned()), state)
    }

    fn with_state(path: Option<PathBuf>, icons: Option<PathBuf>, state: InstalledState) -> Self {
        Self {
            state: watch::channel(state).0,
            requested: AtomicBool::new(false),
            wake: Notify::new(),
            path,
            icons,
        }
    }

    /// Arquivo do ícone pelo nome publicado em [`IconRef::name`] (com ou sem `.png`).
    pub fn icon_path(&self, name: &str) -> Option<PathBuf> {
        icons::find(self.icons.as_deref()?, name)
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

    pub(crate) fn take_request(&self) -> bool {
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
                icons: s.icons.clone(),
                storage: s.storage,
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
    ) -> impl Future<Output = Result<Vec<InstalledItem>, Text>> + Send;

    /// Lê arquivos pequenos do console (ícones), na ordem pedida. Para ao primeiro erro de conexão;
    /// `keep_going` é consultado antes de cada arquivo.
    fn fetch(
        &self,
        paths: Vec<String>,
        keep_going: impl Fn() -> bool + Send,
    ) -> impl Future<Output = Vec<(String, Result<Vec<u8>, String>)>> + Send;

    /// Espaço no console; `None` se não deu para saber agora.
    fn space(&self) -> impl Future<Output = Option<DiskSpace>> + Send;
}

/// FTP do GoldHEN no console do IP das configurações (lido a cada varredura).
pub struct FtpSource {
    pub settings: Arc<Settings>,
}

impl FtpSource {
    fn addr(&self) -> Option<SocketAddr> {
        Some(SocketAddr::new(self.settings.ps4_ip()?, FTP_PORT))
    }
}

impl InstalledSource for FtpSource {
    async fn scan(&self, cache: &mut MetaCache) -> Result<Vec<InstalledItem>, Text> {
        let addr = self.addr().ok_or_else(|| {
            text!(
                "IP do PS4 não configurado: informe em Configurações",
                "PS4 IP address not set: enter it in Settings"
            )
        })?;
        let mut ftp = FtpClient::connect(addr).await.map_err(|e| {
            // Pode ter mudado de IP (T054): a descoberta confere.
            self.settings.console_unreachable();
            text!(
                "o FTP do GoldHEN não respondeu (porta {FTP_PORT})",
                "GoldHEN's FTP did not respond (port {FTP_PORT})"
            )
            .colon(&e.text())
        })?;
        let result = pkg2ps4_ps4::installed::scan(&mut ftp, cache).await;
        ftp.quit().await;
        result.map_err(|e| {
            text!(
                "falha ao ler o console pelo FTP",
                "failed to read the console over FTP"
            )
            .colon(&e.text())
        })
    }

    async fn fetch(
        &self,
        paths: Vec<String>,
        keep_going: impl Fn() -> bool + Send,
    ) -> Vec<(String, Result<Vec<u8>, String>)> {
        let mut out = Vec::new();
        let Some(addr) = self.addr() else {
            return out;
        };
        let Ok(mut ftp) = FtpClient::connect(addr).await else {
            return out;
        };
        for path in paths {
            if !keep_going() {
                break;
            }
            let r = ftp.read_all(&path, MAX_ICON + 1).await;
            let stop = matches!(&r, Err(e) if !e.is_not_found());
            out.push((
                path,
                r.map_err(|e| e.to_string()).and_then(|data| {
                    if data.len() > MAX_ICON {
                        Err("ícone grande demais".to_owned())
                    } else {
                        Ok(data)
                    }
                }),
            ));
            if stop {
                break;
            }
        }
        ftp.quit().await;
        out
    }

    async fn space(&self) -> Option<DiskSpace> {
        let ip = self.settings.ps4_ip()?;
        for (client, _) in PayloadClient::discover(ip).await {
            // Payload anterior ao 0.3.0 não tem a rota: tenta o próximo, se houver.
            match client.storage().await {
                Ok(space) => return Some(space),
                Err(e) => tracing::debug!("espaço no console ({}): {e}", client.base()),
            }
        }
        None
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

/// Baixa os ícones que faltam ou mudaram e esquece os que nenhum item usa.
async fn update_icons<S: InstalledSource>(installed: &Installed, queue: &Queue, source: &S) {
    let Some(dir) = installed.icons.clone() else {
        return;
    };
    let state = installed.state();
    let stamps = state.icon_stamps();
    let missing: Vec<String> = stamps
        .iter()
        .filter(|(path, stamp)| {
            state
                .icons
                .get(*path)
                .is_none_or(|r| r.stamp != **stamp || icons::find(&dir, &r.name).is_none())
        })
        .map(|(path, _)| path.clone())
        .collect();
    let fetched = if missing.is_empty() {
        Vec::new()
    } else {
        source.fetch(missing, || !queue_busy(queue)).await
    };
    let mut stored = Vec::new();
    for (path, result) in fetched {
        match result.and_then(|png| icons::store(&dir, &png).map_err(|e| e.to_string())) {
            Ok(name) => stored.push((path, name)),
            Err(e) => tracing::debug!("ícone {path}: {e}"),
        }
    }
    installed.update(|s| {
        for (path, name) in stored {
            let stamp = stamps.get(&path).cloned().unwrap_or_default();
            s.icons.insert(path, IconRef { name, stamp });
        }
        s.icons.retain(|path, _| stamps.contains_key(path));
    });
    let state = installed.state();
    let used: HashSet<&str> = state.icons.values().map(|r| r.name.as_str()).collect();
    icons::remove_unused(&dir, &used);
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
                queue.set_installed_bases(installed.state().base_title_ids());
                update_icons(&installed, &queue, &source).await;
                if let Some(space) = source.space().await {
                    installed.update(|s| s.storage = Some(space));
                }
                installed.save();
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
            addcont: Some(Vec::new()),
        }
    }

    /// Fila e id de um item.
    type QueuedJob = (Arc<Queue>, String);

    /// Fonte simulada: devolve o que estiver em `next` e conta as varreduras.
    #[derive(Clone)]
    struct Fake {
        next: Arc<Mutex<Result<Vec<InstalledItem>, Text>>>,
        scans: Arc<Mutex<Vec<usize>>>,
        /// Arquivos do console (ícones) e os caminhos pedidos.
        files: Arc<Mutex<BTreeMap<String, Vec<u8>>>>,
        fetched: Arc<Mutex<Vec<String>>>,
        /// Põe este item da fila para transferir depois do primeiro arquivo lido.
        start_after_first: Arc<Mutex<Option<QueuedJob>>>,
        space: Arc<Mutex<Option<DiskSpace>>>,
    }

    impl InstalledSource for Fake {
        async fn scan(&self, cache: &mut MetaCache) -> Result<Vec<InstalledItem>, Text> {
            self.scans.lock().push(cache.len());
            self.next.lock().clone()
        }

        async fn fetch(
            &self,
            paths: Vec<String>,
            keep_going: impl Fn() -> bool + Send,
        ) -> Vec<(String, Result<Vec<u8>, String>)> {
            let mut out = Vec::new();
            for p in paths {
                if !keep_going() {
                    break;
                }
                self.fetched.lock().push(p.clone());
                let r = self
                    .files
                    .lock()
                    .get(&p)
                    .cloned()
                    .ok_or_else(|| "não existe".to_owned());
                out.push((p, r));
                if let Some((q, id)) = self.start_after_first.lock().take() {
                    q.update(&id, Save::Now, |j| j.state = JobState::Transferring);
                }
            }
            out
        }

        async fn space(&self) -> Option<DiskSpace> {
            *self.space.lock()
        }
    }

    impl Fake {
        fn returning(items: Vec<InstalledItem>) -> Self {
            Self {
                next: Arc::new(Mutex::new(Ok(items))),
                scans: Arc::default(),
                files: Arc::default(),
                fetched: Arc::default(),
                start_after_first: Arc::default(),
                space: Arc::default(),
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
            license: false,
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
    async fn space_is_read_after_scan_and_kept_when_payload_is_silent() {
        use pkg2ps4_ps4::payload::Space;
        let q = Arc::new(Queue::in_memory());
        let installed = Arc::new(Installed::in_memory());
        let fake = Fake::returning(vec![]);
        let space = DiskSpace {
            internal: Some(Space { total: 900, free: 300 }),
            external: None,
        };
        *fake.space.lock() = Some(space);
        spawn(&installed, &q, &fake, slow());
        wait_for(|| installed.state().storage.is_some()).await;
        assert_eq!(installed.state().storage, Some(space));
        // Payload calado na próxima varredura: fica o último valor.
        *fake.space.lock() = None;
        let before = fake.count();
        installed.request_scan();
        wait_for(|| fake.count() > before && !installed.state().scanning).await;
        assert_eq!(installed.state().storage, Some(space));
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
        *fake.next.lock() = Err(Text::same("console fora"));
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
            let installed = Arc::new(Installed::open(&path, &dir.path().join("icons")));
            let fake = Fake::returning(vec![
                item(InstalledKind::Game, "CUSA00001"),
                item(InstalledKind::Patch, "CUSA00002"),
            ]);
            spawn(&installed, &q, &fake, slow());
            wait_for(|| installed.state().scanned_at.is_some()).await;
        }
        let reopened = Installed::open(&path, &dir.path().join("icons"));
        let s = reopened.state();
        assert_eq!(s.items.len(), 2);
        assert!(s.scanned_at.is_some());
        assert_eq!(s.base_title_ids().collect::<Vec<_>>(), ["CUSA00001"]);

        // A próxima varredura já começa com os metadados no cache, e a fila já sabe dos bases antes dela.
        let q2 = Arc::new(Queue::in_memory());
        let id = patch_job(&q2);
        let reopened = Arc::new(reopened);
        let fake = Fake::returning(vec![item(InstalledKind::Game, "CUSA00001")]);
        *fake.next.lock() = Err(Text::same("console fora"));
        spawn(&reopened, &q2, &fake, slow());
        wait_for(|| fake.count() == 1).await;
        assert_eq!(fake.scans.lock()[0], 2);
        assert!(!q2.get(&id).unwrap().base_missing);
    }

    #[tokio::test]
    async fn icons_are_cached_and_refetched_when_version_changes() {
        let dir = tempfile::tempdir().unwrap();
        let icons_dir = dir.path().join("icons");
        let q = Arc::new(Queue::in_memory());
        let installed = Arc::new(Installed::open(
            &dir.path().join("installed.json"),
            &icons_dir,
        ));
        let icon = "/user/appmeta/CUSA00001/icon0.png";
        let mut game = item(InstalledKind::Game, "CUSA00001");
        game.icon_path = Some(icon.into());
        let mut dlc = item(InstalledKind::Dlc, "CUSA00001");
        dlc.icon_path = Some("/user/addcont/CUSA00001/X/icon0.png".into()); // não existe
        let fake = Fake::returning(vec![game.clone(), dlc]);
        fake.files.lock().insert(icon.into(), b"png-1".to_vec());
        spawn(&installed, &q, &fake, slow());
        wait_for(|| installed.state().icons.contains_key(icon)).await;
        let first = installed.state().icons[icon].clone();
        assert_eq!(first.stamp, "01.00");
        let file = installed.icon_path(&first.name).expect("ícone no cache");
        assert_eq!(std::fs::read(file).unwrap(), b"png-1");
        assert_eq!(fake.fetched.lock().len(), 2);

        // Mesma varredura de novo: nada a baixar além do que não existe.
        installed.request_scan();
        wait_for(|| fake.count() == 2).await;
        wait_for(|| !installed.state().scanning).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(fake.fetched.lock().len(), 3, "{:?}", fake.fetched.lock());

        // Update instalado: o carimbo muda e o ícone (novo) é baixado de novo; o velho sai do cache.
        let mut patch = item(InstalledKind::Patch, "CUSA00001");
        patch.version = Some("01.05".into());
        patch.icon_path = Some(icon.into());
        *fake.next.lock() = Ok(vec![game, patch]);
        fake.files.lock().insert(icon.into(), b"png-2".to_vec());
        installed.request_scan();
        wait_for(|| {
            installed
                .state()
                .icons
                .get(icon)
                .is_some_and(|r| r.stamp == "01.00,01.05")
        })
        .await;
        let second = installed.state().icons[icon].clone();
        assert_ne!(second.name, first.name);
        assert!(installed.icon_path(&first.name).is_none());
        assert_eq!(
            installed.state().icons.len(),
            1,
            "o da DLC que sumiu sai do mapa"
        );

        // Gravado em disco.
        let reopened = Installed::open(&dir.path().join("installed.json"), &icons_dir);
        assert_eq!(reopened.state().icons[icon], second);
    }

    #[tokio::test]
    async fn icons_stop_when_queue_starts() {
        let q = Arc::new(Queue::in_memory());
        let dir = tempfile::tempdir().unwrap();
        let installed = Arc::new(Installed::open(
            &dir.path().join("i.json"),
            &dir.path().join("icons"),
        ));
        let id = patch_job(&q);
        let items: Vec<_> = ["CUSA00001", "CUSA00002"]
            .into_iter()
            .map(|tid| {
                let mut g = item(InstalledKind::Game, tid);
                g.icon_path = Some(format!("/{tid}.png"));
                g
            })
            .collect();
        let fake = Fake::returning(items);
        for tid in ["CUSA00001", "CUSA00002"] {
            fake.files
                .lock()
                .insert(format!("/{tid}.png"), tid.as_bytes().to_vec());
        }
        // O item da fila começa logo depois do primeiro ícone.
        *fake.start_after_first.lock() = Some((q.clone(), id.clone()));
        spawn(&installed, &q, &fake, slow());
        wait_for(|| installed.state().icons.len() == 1).await;
        assert_eq!(fake.fetched.lock().len(), 1);

        // O item termina: nova varredura, e o ícone que faltou chega.
        q.update(&id, Save::Now, |j| j.state = JobState::Done);
        wait_for(|| installed.state().icons.len() == 2).await;
        assert_eq!(fake.fetched.lock().len(), 2);
    }
}
