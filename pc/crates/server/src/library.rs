//! Biblioteca de PKGs do PC (T040).
//!
//! O usuário cadastra pastas (varridas recursivamente) e arquivos avulsos. A varredura lista os `.pkg`
//! (PKG dividido aparece uma vez, pela parte `_0`), lê cabeçalho, PARAM.SFO e icon0.png e guarda tudo
//! em cache com a chave caminho + tamanho + data de modificação de cada parte: um PKG só é lido de novo
//! se mudar. Os ícones ficam em arquivos na pasta de dados, nomeados pelo hash do conteúdo (ícones
//! iguais viram um arquivo só), e a interface os pede por esse nome.
//!
//! Quando varre: ao abrir o servidor, quando as pastas ou os arquivos mudam, quando o usuário pede e
//! quando uma página se conecta (se a última varredura tiver mais de [`PAGE_STALE_AFTER`]).
//! Não há varredura periódica: ela acordaria HDs externos parados à toa.

use pkg2ps4_text::{Localized, Text, text};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, UNIX_EPOCH};

use parking_lot::Mutex;
use pkg2ps4_pkg::{PkgFile, is_secondary_part};
use serde::{Deserialize, Serialize};
use tokio::sync::{Notify, watch};

use crate::icons;
use crate::jobs::{Role, clean_title, now_secs};

/// 2: itens ganharam `addcont` (cache da versão 1 é relido).
/// 3: mensagens em duas línguas e campo `license` (T056).
const STATE_VERSION: u32 = 3;
/// Uma página que se conecta só dispara varredura se a última for mais velha que isto.
pub const PAGE_STALE_AFTER: Duration = Duration::from_secs(30);
/// Intervalo mínimo entre duas publicações do progresso da varredura.
const PROGRESS_EVERY: Duration = Duration::from_millis(250);

/// Um PKG da biblioteca.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LibraryItem {
    /// Identificador estável, derivado do caminho.
    pub id: String,
    /// Caminho do arquivo (para PKG dividido, a parte `_0`).
    pub path: PathBuf,
    /// Quantidade de partes (1 = arquivo único).
    pub parts: usize,
    /// Tamanho total, somando as partes.
    pub size: u64,
    /// Data de modificação da primeira parte (ms desde 1970).
    pub modified: u64,
    pub content_id: Option<String>,
    pub title_id: Option<String>,
    pub title: Option<String>,
    /// Tipo para mostrar ("Jogo", "Atualização", "DLC"…), em português (CLI).
    pub kind: Option<String>,
    /// DLC só de licença (instala como DLC comum, T035).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub license: bool,
    pub role: Role,
    /// APP_VER (jogo/update) ou VERSION (DLC).
    pub version: Option<String>,
    /// Firmware mínimo, como "5.05".
    pub required_firmware: Option<String>,
    /// Nome do ícone (servido em `/api/library/icons/<nome>.png`).
    pub icon: Option<String>,
    /// Arquivo que não pôde ser lido (o item aparece com o erro).
    pub error: Option<Text>,
    /// Jogo/atualização: Title IDs de outras edições cujas DLCs ele aceita (PARAM.SFO
    /// `SERVICE_ID_ADDCONT_ADD_*`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub addcont: Vec<String>,
}

/// Uma pasta cadastrada e o resultado da última varredura dela.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FolderState {
    pub path: PathBuf,
    /// PKGs encontrados; `None` = ainda não varrida.
    pub count: Option<usize>,
    pub error: Option<Text>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct ScanProgress {
    pub done: usize,
    pub total: usize,
}

/// Estado mostrado na interface.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LibraryState {
    pub folders: Vec<FolderState>,
    /// Arquivos avulsos (adicionados um a um, fora das pastas).
    pub files: Vec<PathBuf>,
    pub items: Vec<LibraryItem>,
    /// Quando a última varredura terminou (segundos Unix); `None` = nunca.
    pub scanned_at: Option<u64>,
    pub scanning: bool,
    /// Progresso da varredura em andamento.
    pub progress: Option<ScanProgress>,
}

/// Resumo de uma varredura (para a CLI e os testes).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ScanStats {
    pub total: usize,
    /// PKGs abertos e lidos nesta varredura.
    pub read: usize,
    /// PKGs que vieram do cache.
    pub cached: usize,
    pub errors: usize,
    pub elapsed: Duration,
}

/// `Display` em português; [`Localized::text`] nas duas línguas.
#[derive(Debug, thiserror::Error)]
pub enum LibraryError {
    FolderNotFound,
    AlreadyAdded,
    NotInLibrary,
    InvalidPath(Text),
}

impl Localized for LibraryError {
    fn text(&self) -> Text {
        match self {
            Self::FolderNotFound => folder_not_found(),
            Self::AlreadyAdded => text!(
                "esta pasta já está na biblioteca",
                "this folder is already in the library"
            ),
            Self::NotInLibrary => text!(
                "esta pasta não está na biblioteca",
                "this folder is not in the library"
            ),
            Self::InvalidPath(e) => text!("caminho inválido", "invalid path").colon(e),
        }
    }
}

impl std::fmt::Display for LibraryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text().pt)
    }
}

fn folder_not_found() -> Text {
    text!("pasta não encontrada", "folder not found")
}

pub(crate) fn file_not_found() -> Text {
    text!("arquivo não encontrado", "file not found")
}

pub(crate) fn secondary_part() -> Text {
    text!(
        "é uma parte de um PKG dividido; adicione a primeira parte",
        "this is one part of a split PKG; add the first part"
    )
}

/// Data e tamanho de uma parte, para saber se o arquivo mudou.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Stamp {
    path: PathBuf,
    size: u64,
    modified: u64,
}

impl Stamp {
    fn of(path: &Path) -> Option<Self> {
        let meta = std::fs::metadata(path).ok()?;
        Some(Self {
            path: path.to_owned(),
            size: meta.len(),
            modified: meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_millis() as u64),
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CacheEntry {
    item: LibraryItem,
    /// Vazio = não reaproveitar (erro que pode passar sozinho, como PKG dividido incompleto).
    stamps: Vec<Stamp>,
}

impl CacheEntry {
    fn still_valid(&self) -> bool {
        !self.stamps.is_empty()
            && self
                .stamps
                .iter()
                .all(|s| Stamp::of(&s.path).as_ref() == Some(s))
    }
}

#[derive(Serialize, Deserialize)]
struct StateFile {
    version: u32,
    folders: Vec<PathBuf>,
    files: Vec<PathBuf>,
    scanned_at: Option<u64>,
    entries: Vec<CacheEntry>,
}

/// Resultado de [`Library::add_files`].
#[derive(Debug, Default, Serialize)]
pub struct AddFiles {
    pub added: Vec<PathBuf>,
    /// Já estavam na lista de avulsos.
    pub ignored: Vec<PathBuf>,
    pub errors: Vec<PathError>,
}

#[derive(Debug, Serialize)]
pub struct PathError {
    pub path: PathBuf,
    pub error: Text,
}

/// Biblioteca compartilhada entre a varredura, a API e os eventos.
pub struct Library {
    state: watch::Sender<LibraryState>,
    /// Último resultado lido de cada PKG, por caminho.
    cache: Mutex<HashMap<PathBuf, CacheEntry>>,
    requested: AtomicBool,
    wake: Notify,
    last_scan: Mutex<Option<Instant>>,
    path: Option<PathBuf>,
    icons: PathBuf,
}

impl Library {
    /// Sem arquivo de estado (testes e CLI); os ícones vão para `icons`.
    pub fn in_memory(icons: &Path) -> Self {
        Self::with_state(None, icons, LibraryState::default(), HashMap::new())
    }

    /// Abre o estado salvo em `path` (pastas, arquivos e cache). Arquivo ilegível é movido para
    /// `library.bad-<ts>` e a biblioteca começa vazia.
    pub fn open(path: &Path, icons: &Path) -> Self {
        let file = match std::fs::read(path) {
            Ok(data) => match serde_json::from_slice::<StateFile>(&data) {
                Ok(f) => Some(f),
                Err(e) => {
                    let bad = path.with_extension(format!("bad-{}", now_secs()));
                    tracing::warn!(
                        "biblioteca ilegível ({e}); movida para {} e começando vazia",
                        bad.display()
                    );
                    let _ = std::fs::rename(path, &bad);
                    None
                }
            },
            Err(_) => None,
        };
        let (state, cache) = match file {
            Some(f) => {
                let state = LibraryState {
                    folders: f
                        .folders
                        .into_iter()
                        .map(|path| FolderState {
                            path,
                            count: None,
                            error: None,
                        })
                        .collect(),
                    files: f.files,
                    items: sorted(f.entries.iter().map(|e| e.item.clone()).collect()),
                    scanned_at: f.scanned_at,
                    ..LibraryState::default()
                };
                // Cache de versão antiga não tem os campos novos: tudo é relido na próxima varredura.
                let cache = if f.version < STATE_VERSION {
                    HashMap::new()
                } else {
                    f.entries
                        .into_iter()
                        .map(|e| (e.item.path.clone(), e))
                        .collect()
                };
                (state, cache)
            }
            None => (LibraryState::default(), HashMap::new()),
        };
        Self::with_state(Some(path.to_owned()), icons, state, cache)
    }

    fn with_state(
        path: Option<PathBuf>,
        icons: &Path,
        state: LibraryState,
        cache: HashMap<PathBuf, CacheEntry>,
    ) -> Self {
        Self {
            state: watch::channel(state).0,
            cache: Mutex::new(cache),
            requested: AtomicBool::new(false),
            wake: Notify::new(),
            last_scan: Mutex::new(None),
            path,
            icons: icons.to_owned(),
        }
    }

    pub fn state(&self) -> LibraryState {
        self.state.borrow().clone()
    }

    /// Avisa a cada mudança do estado.
    pub fn subscribe(&self) -> watch::Receiver<LibraryState> {
        self.state.subscribe()
    }

    /// Pede uma varredura.
    pub fn request_scan(&self) {
        self.requested.store(true, Ordering::SeqCst);
        self.wake.notify_one();
    }

    /// Pede uma varredura se a última terminou há mais de `stale_after` (ou nunca rodou).
    pub fn request_if_stale(&self, stale_after: Duration) {
        let fresh = self
            .last_scan
            .lock()
            .is_some_and(|t| t.elapsed() < stale_after);
        if !fresh && !self.state.borrow().scanning {
            self.request_scan();
        }
    }

    fn take_request(&self) -> bool {
        self.requested.swap(false, Ordering::SeqCst)
    }

    pub(crate) fn update(&self, f: impl FnOnce(&mut LibraryState)) {
        self.state.send_if_modified(|s| {
            let before = s.clone();
            f(s);
            *s != before
        });
    }

    /// Cadastra uma pasta (varrida em seguida).
    pub fn add_folder(&self, path: &Path) -> Result<LibraryState, LibraryError> {
        let path = absolute(path)?;
        if !path.is_dir() {
            return Err(LibraryError::FolderNotFound);
        }
        let mut result = Ok(());
        self.state.send_if_modified(|s| {
            if s.folders.iter().any(|f| f.path == path) {
                result = Err(LibraryError::AlreadyAdded);
                return false;
            }
            s.folders.push(FolderState {
                path: path.clone(),
                count: None,
                error: None,
            });
            true
        });
        result?;
        self.save();
        self.request_scan();
        Ok(self.state())
    }

    /// Tira uma pasta da biblioteca (os arquivos continuam no disco).
    pub fn remove_folder(&self, path: &Path) -> Result<LibraryState, LibraryError> {
        let path = absolute(path)?;
        let mut found = false;
        self.state.send_if_modified(|s| {
            let before = s.folders.len();
            s.folders.retain(|f| f.path != path);
            found = s.folders.len() != before;
            found
        });
        if !found {
            return Err(LibraryError::NotInLibrary);
        }
        self.save();
        self.request_scan();
        Ok(self.state())
    }

    /// Acrescenta arquivos avulsos; os que já estão na lista são ignorados.
    pub fn add_files(&self, paths: &[PathBuf]) -> AddFiles {
        let mut out = AddFiles::default();
        for p in paths {
            let checked = absolute(p)
                .map_err(|e| e.text())
                .and_then(|path| check_pkg_file(&path).map(|()| path));
            match checked {
                Ok(path) => {
                    let mut added = false;
                    self.state.send_if_modified(|s| {
                        added = !s.files.contains(&path);
                        if added {
                            s.files.push(path.clone());
                        }
                        added
                    });
                    if added {
                        out.added.push(path);
                    } else {
                        out.ignored.push(path);
                    }
                }
                Err(error) => out.errors.push(PathError {
                    path: p.clone(),
                    error,
                }),
            }
        }
        if !out.added.is_empty() {
            self.save();
            self.request_scan();
        }
        out
    }

    /// Tira arquivos avulsos da lista; devolve quantos saíram.
    pub fn remove_files(&self, paths: &[PathBuf]) -> usize {
        let remove: HashSet<PathBuf> = paths.iter().filter_map(|p| absolute(p).ok()).collect();
        let mut removed = 0;
        self.state.send_if_modified(|s| {
            let before = s.files.len();
            s.files.retain(|f| !remove.contains(f));
            removed = before - s.files.len();
            removed > 0
        });
        if removed > 0 {
            self.save();
            self.request_scan();
        }
        removed
    }

    /// Caminho do ícone pelo nome publicado em [`LibraryItem::icon`] (com ou sem `.png`).
    pub fn icon_path(&self, name: &str) -> Option<PathBuf> {
        icons::find(&self.icons, name)
    }

    /// Varre as pastas e os arquivos agora (bloqueia; no servidor roda em `spawn_blocking`).
    pub fn scan_blocking(&self) -> ScanStats {
        let started = Instant::now();
        let (folders, files) = {
            let s = self.state.borrow();
            let folders: Vec<PathBuf> = s.folders.iter().map(|f| f.path.clone()).collect();
            (folders, s.files.clone())
        };
        self.update(|s| {
            s.scanning = true;
            s.progress = Some(ScanProgress::default());
        });

        // 1. Lista os PKGs. BTreeMap: sem duplicados (pastas aninhadas, avulso dentro de pasta).
        let mut candidates: BTreeMap<PathBuf, ()> = BTreeMap::new();
        let mut folder_results = Vec::new();
        for folder in &folders {
            match walk(folder) {
                Ok(found) => {
                    folder_results.push((folder.clone(), Some(found.len()), None));
                    candidates.extend(found.into_iter().map(|p| (p, ())));
                }
                Err(e) => {
                    let msg = if e.kind() == ErrorKind::NotFound {
                        folder_not_found()
                    } else {
                        pkg2ps4_text::io(&e)
                    };
                    folder_results.push((folder.clone(), None, Some(msg)));
                }
            }
        }
        let mut missing_files = Vec::new();
        for f in &files {
            if f.is_file() {
                candidates.insert(f.clone(), ());
            } else {
                missing_files.push(f.clone());
            }
        }

        // 2. Lê o que mudou; o resto vem do cache.
        let old = self.cache.lock().clone();
        let total = candidates.len();
        let mut stats = ScanStats {
            total: total + missing_files.len(),
            ..ScanStats::default()
        };
        let mut fresh = HashMap::with_capacity(total);
        let mut last_progress = Instant::now();
        for (done, path) in candidates.into_keys().enumerate() {
            let entry = match old.get(&path) {
                Some(e) if e.still_valid() => {
                    stats.cached += 1;
                    e.clone()
                }
                _ => {
                    stats.read += 1;
                    read_entry(&path, &self.icons)
                }
            };
            fresh.insert(path, entry);
            if last_progress.elapsed() >= PROGRESS_EVERY {
                last_progress = Instant::now();
                self.update(|s| {
                    s.progress = Some(ScanProgress {
                        done: done + 1,
                        total,
                    });
                });
            }
        }

        let mut items: Vec<LibraryItem> = fresh.values().map(|e| e.item.clone()).collect();
        items.extend(missing_files.iter().map(|p| {
            let mut item = error_item(p, None, file_not_found());
            item.parts = 0;
            item
        }));
        stats.errors = items.iter().filter(|i| i.error.is_some()).count();
        let items = sorted(items);

        // 3. Ícones que ninguém usa mais saem do disco.
        let used: HashSet<&str> = items.iter().filter_map(|i| i.icon.as_deref()).collect();
        icons::remove_unused(&self.icons, &used);

        *self.cache.lock() = fresh;
        self.update(|s| {
            for (path, count, error) in folder_results {
                if let Some(f) = s.folders.iter_mut().find(|f| f.path == path) {
                    f.count = count;
                    f.error = error;
                }
            }
            s.items = items;
            s.scanned_at = Some(now_secs());
            s.scanning = false;
            s.progress = None;
        });
        *self.last_scan.lock() = Some(Instant::now());
        self.save();
        stats.elapsed = started.elapsed();
        stats
    }

    fn save(&self) {
        let Some(path) = &self.path else { return };
        let data = {
            let s = self.state.borrow();
            let cache = self.cache.lock();
            let mut entries: Vec<&CacheEntry> = cache.values().collect();
            entries.sort_by(|a, b| a.item.path.cmp(&b.item.path));
            serde_json::to_vec_pretty(&serde_json::json!({
                "version": STATE_VERSION,
                "folders": s.folders.iter().map(|f| &f.path).collect::<Vec<_>>(),
                "files": s.files,
                "scanned_at": s.scanned_at,
                "entries": entries,
            }))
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

/// Roda para sempre: varre ao começar e a cada pedido (pedidos feitos durante uma varredura geram
/// outra logo depois, para pegar pastas e arquivos que mudaram no meio).
pub async fn run_library(library: Arc<Library>) {
    let mut pending = true;
    loop {
        pending |= library.take_request();
        if pending {
            pending = false;
            let lib = library.clone();
            if let Err(e) = tokio::task::spawn_blocking(move || lib.scan_blocking()).await {
                tracing::error!("varredura da biblioteca falhou: {e}");
                library.update(|s| {
                    s.scanning = false;
                    s.progress = None;
                });
            }
            continue;
        }
        library.wake.notified().await;
    }
}

fn absolute(path: &Path) -> Result<PathBuf, LibraryError> {
    if path.as_os_str().is_empty() {
        return Err(LibraryError::InvalidPath(text!("vazio", "empty")));
    }
    std::path::absolute(path).map_err(|e| LibraryError::InvalidPath(pkg2ps4_text::io(&e)))
}

fn is_pkg_name(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("pkg"))
}

fn check_pkg_file(path: &Path) -> Result<(), Text> {
    if !path.is_file() {
        return Err(file_not_found());
    }
    if !is_pkg_name(path) {
        return Err(text!("não é um arquivo .pkg", "not a .pkg file"));
    }
    if is_secondary_part(path) {
        return Err(secondary_part());
    }
    Ok(())
}

/// `.pkg` de uma pasta e subpastas, sem as partes 1, 2… de PKG dividido. Só a pasta raiz ilegível é
/// erro; subpastas sem permissão são puladas. Não segue links simbólicos de pasta.
fn walk(root: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_owned()];
    let mut first = true;
    while let Some(dir) = stack.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) if first => return Err(e),
            Err(_) => continue,
        };
        first = false;
        for entry in entries.flatten() {
            let Ok(ft) = entry.file_type() else { continue };
            let path = entry.path();
            if ft.is_dir() {
                stack.push(path);
            } else if is_pkg_name(&path) && !is_secondary_part(&path) {
                out.push(path);
            }
        }
    }
    Ok(out)
}

fn item_id(path: &Path) -> String {
    icons::short_hash(path.to_string_lossy().as_bytes())
}

fn error_item(path: &Path, stamp: Option<&Stamp>, error: Text) -> LibraryItem {
    LibraryItem {
        id: item_id(path),
        path: path.to_owned(),
        parts: 1,
        size: stamp.map_or(0, |s| s.size),
        modified: stamp.map_or(0, |s| s.modified),
        content_id: None,
        title_id: None,
        title: None,
        kind: None,
        license: false,
        role: Role::Other,
        version: None,
        required_firmware: None,
        icon: None,
        error: Some(error),
        addcont: Vec::new(),
    }
}

/// Abre o PKG e monta a entrada do cache (com o ícone já gravado em disco).
fn read_entry(path: &Path, icons: &Path) -> CacheEntry {
    let first = Stamp::of(path);
    match PkgFile::open(path) {
        Ok(file) => {
            let info = &file.info;
            let icon = info.icon.as_deref().and_then(|png| {
                icons::store(icons, png)
                    .inspect_err(|e| {
                        tracing::warn!("falha ao gravar ícone de {}: {e}", path.display())
                    })
                    .ok()
            });
            let stamps: Option<Vec<Stamp>> =
                file.parts.iter().map(|p| Stamp::of(&p.path)).collect();
            CacheEntry {
                item: LibraryItem {
                    id: item_id(path),
                    path: path.to_owned(),
                    parts: file.parts.len(),
                    size: file.total_size(),
                    modified: first.as_ref().map_or(0, |s| s.modified),
                    content_id: Some(info.content_id().to_owned()).filter(|c| !c.is_empty()),
                    title_id: info.title_id().map(str::to_owned),
                    title: info.title(None).and_then(clean_title),
                    kind: Some(info.kind.label().to_owned()),
                    license: info.kind == pkg2ps4_pkg::PkgKind::DlcLicense,
                    role: Role::from_kind(info.kind),
                    version: info.version().map(str::to_owned),
                    required_firmware: info.required_firmware(),
                    icon,
                    error: None,
                    addcont: info.addcont_title_ids(),
                },
                stamps: stamps.unwrap_or_default(),
            }
        }
        Err(e) => {
            // Erro de leitura, download incompleto ou PKG dividido ainda sem todas as partes pode
            // passar sozinho: não fica em cache. PKG inválido só é relido se o arquivo mudar.
            use pkg2ps4_pkg::Error as E;
            let retry = matches!(
                e,
                E::Io(_) | E::IncompleteSplit { .. } | E::Incomplete { .. } | E::NotDownloaded
            );
            let stamps = match (&first, retry) {
                (Some(s), false) => vec![s.clone()],
                _ => Vec::new(),
            };
            CacheEntry {
                item: error_item(path, first.as_ref(), e.text()),
                stamps,
            }
        }
    }
}

/// Ordem estável: por Title ID (sem Title ID no fim), base → patch → DLC, versão, caminho.
fn sorted(mut items: Vec<LibraryItem>) -> Vec<LibraryItem> {
    items.sort_by(|a, b| {
        let key = |i: &LibraryItem| (i.title_id.is_none(), i.title_id.clone(), i.role);
        key(a)
            .cmp(&key(b))
            .then_with(|| a.version.cmp(&b.version))
            .then_with(|| a.path.cmp(&b.path))
    });
    items
}

#[cfg(test)]
mod tests {
    use super::*;
    use pkg2ps4_pkg::testing::{PkgBuilder, SfoBuilder};

    const ICON: &[u8] = b"\x89PNG\r\n\x1a\nicone";

    fn write_pkg(dir: &Path, name: &str, tid: &str, category: &str, version: &str) -> PathBuf {
        let cid = format!("UP0001-{tid}_00-{:0>16}", name.to_uppercase());
        let sfo = SfoBuilder::new()
            .text("TITLE", &format!("Jogo  {name}\n"))
            .text("TITLE_ID", tid)
            .text("CONTENT_ID", &cid)
            .text("CATEGORY", category)
            .text("APP_VER", version)
            .text("VERSION", version)
            .build();
        let path = dir.join(format!("{name}.pkg"));
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(
            &path,
            PkgBuilder::new(&cid)
                .sfo(sfo)
                .icon(ICON.to_vec())
                .body(512)
                .build(),
        )
        .unwrap();
        path
    }

    struct Env {
        _tmp: tempfile::TempDir,
        pkgs: PathBuf,
        data: PathBuf,
    }

    fn env() -> Env {
        let tmp = tempfile::tempdir().unwrap();
        let pkgs = tmp.path().join("pkgs");
        let data = tmp.path().join("data");
        std::fs::create_dir_all(&pkgs).unwrap();
        Env {
            pkgs,
            data,
            _tmp: tmp,
        }
    }

    impl Env {
        fn open(&self) -> Library {
            Library::open(&self.data.join("library.json"), &self.data.join("icons"))
        }
    }

    #[test]
    fn scans_folders_recursively_with_cache() {
        let e = env();
        write_pkg(&e.pkgs, "dlc", "CUSA00001", "ac", "01.00");
        write_pkg(&e.pkgs.join("sub/deep"), "game", "CUSA00001", "gd", "01.00");
        write_pkg(&e.pkgs, "patch", "CUSA00001", "gp", "01.05");
        std::fs::write(e.pkgs.join("leia-me.txt"), "x").unwrap();
        let lib = e.open();
        lib.add_folder(&e.pkgs).unwrap();
        assert!(matches!(
            lib.add_folder(&e.pkgs),
            Err(LibraryError::AlreadyAdded)
        ));

        let stats = lib.scan_blocking();
        assert_eq!((stats.total, stats.read, stats.cached), (3, 3, 0));
        let s = lib.state();
        let roles: Vec<Role> = s.items.iter().map(|i| i.role).collect();
        assert_eq!(roles, [Role::Base, Role::Patch, Role::Dlc]);
        let game = &s.items[0];
        assert_eq!(game.title.as_deref(), Some("Jogo game"));
        assert_eq!(game.title_id.as_deref(), Some("CUSA00001"));
        assert_eq!(game.kind.as_deref(), Some("Jogo"));
        assert_eq!(s.items[1].version.as_deref(), Some("01.05"));
        assert_eq!(s.folders[0].count, Some(3));
        assert!(!s.scanning && s.progress.is_none() && s.scanned_at.is_some());
        // Mesmo ícone nos três: um arquivo só.
        let icon = game.icon.clone().unwrap();
        assert!(
            s.items
                .iter()
                .all(|i| i.icon.as_deref() == Some(icon.as_str()))
        );
        assert_eq!(std::fs::read(lib.icon_path(&icon).unwrap()).unwrap(), ICON);
        assert!(lib.icon_path("../library.json").is_none());

        // Nada mudou: tudo do cache.
        let stats = lib.scan_blocking();
        assert_eq!((stats.read, stats.cached), (0, 3));

        // Arquivo trocado (outro tamanho) é lido de novo; arquivo apagado sai.
        write_pkg(&e.pkgs, "patch", "CUSA00001", "gp", "01.10");
        let f = std::fs::OpenOptions::new()
            .write(true)
            .open(e.pkgs.join("patch.pkg"))
            .unwrap();
        f.set_len(f.metadata().unwrap().len() + 1).unwrap();
        std::fs::remove_file(e.pkgs.join("dlc.pkg")).unwrap();
        let stats = lib.scan_blocking();
        assert_eq!((stats.total, stats.read, stats.cached), (2, 1, 1));
        let s = lib.state();
        assert_eq!(s.items[1].version.as_deref(), Some("01.10"));
    }

    #[test]
    fn state_and_cache_survive_restart() {
        let e = env();
        write_pkg(&e.pkgs, "game", "CUSA00001", "gd", "01.00");
        {
            let lib = e.open();
            lib.add_folder(&e.pkgs).unwrap();
            lib.scan_blocking();
        }
        let lib = e.open();
        let s = lib.state();
        assert_eq!(s.folders.len(), 1);
        assert_eq!(s.items.len(), 1, "itens já aparecem antes de varrer");
        let stats = lib.scan_blocking();
        assert_eq!((stats.read, stats.cached), (0, 1));

        // Estado ilegível: guardado à parte, começa vazio.
        std::fs::write(e.data.join("library.json"), "{").unwrap();
        let lib = e.open();
        assert!(lib.state().folders.is_empty());
        let names: Vec<String> = std::fs::read_dir(&e.data)
            .unwrap()
            .map(|d| d.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            names.iter().any(|n| n.starts_with("library.bad-")),
            "{names:?}"
        );
    }

    #[test]
    fn loose_files_append_and_dedupe() {
        let e = env();
        let a = write_pkg(&e.pkgs, "a", "CUSA00001", "gd", "01.00");
        let b = write_pkg(&e.pkgs, "b", "CUSA00002", "gd", "01.00");
        std::fs::write(e.pkgs.join("x.txt"), "x").unwrap();
        let lib = e.open();
        let r = lib.add_files(std::slice::from_ref(&a));
        assert_eq!(r.added.len(), 1);
        // Acrescenta sem limpar; repetido é ignorado; não-PKG e ausente dão erro.
        let r = lib.add_files(&[
            a.clone(),
            b.clone(),
            e.pkgs.join("x.txt"),
            e.pkgs.join("nada.pkg"),
        ]);
        assert_eq!((r.added.len(), r.ignored.len(), r.errors.len()), (1, 1, 2));
        assert_eq!(lib.state().files, [a.clone(), b.clone()]);

        // Avulso dentro de uma pasta cadastrada aparece uma vez só.
        lib.add_folder(&e.pkgs).unwrap();
        lib.scan_blocking();
        assert_eq!(lib.state().items.len(), 2);

        // Avulso apagado do disco aparece com erro (o usuário decide tirar).
        lib.remove_folder(&e.pkgs).unwrap();
        std::fs::remove_file(&b).unwrap();
        lib.scan_blocking();
        let s = lib.state();
        assert_eq!(s.items.len(), 2);
        let missing = s.items.iter().find(|i| i.path == b).unwrap();
        assert_eq!(missing.error, Some(file_not_found()));
        assert_eq!(lib.remove_files(&[b]), 1);
        lib.scan_blocking();
        assert_eq!(lib.state().items.len(), 1);
    }

    #[test]
    fn invalid_and_split_pkgs() {
        let e = env();
        std::fs::write(e.pkgs.join("lixo.pkg"), vec![1u8; 0x2000]).unwrap();
        // PKG dividido: uma entrada só, pela parte 0.
        let cid = "UP0001-CUSA00009_00-SPLIT00000000001";
        let sfo = SfoBuilder::new()
            .text("TITLE", "Dividido")
            .text("CONTENT_ID", cid)
            .text("CATEGORY", "gd")
            .build();
        let mut pkg = PkgBuilder::new(cid).sfo(sfo).build();
        let real = pkg.len();
        pkg.resize(real + 1000, 0);
        let total = pkg.len() as u64;
        pkg[0x430..0x438].copy_from_slice(&total.to_be_bytes());
        let (p0, p1) = pkg.split_at(real + 10);
        std::fs::write(e.pkgs.join("JOGO_0.pkg"), p0).unwrap();
        let lib = e.open();
        lib.add_folder(&e.pkgs).unwrap();

        // Só a parte 0 por enquanto: incompleto, aparece com erro e não fica em cache.
        let stats = lib.scan_blocking();
        assert_eq!((stats.total, stats.errors), (2, 2));
        let stats = lib.scan_blocking();
        assert_eq!((stats.read, stats.cached), (1, 1), "lixo.pkg fica em cache");

        std::fs::write(e.pkgs.join("JOGO_1.pkg"), p1).unwrap();
        let stats = lib.scan_blocking();
        assert_eq!((stats.total, stats.errors), (2, 1));
        let s = lib.state();
        let split = s.items.iter().find(|i| i.error.is_none()).unwrap();
        assert_eq!(split.parts, 2);
        assert_eq!(split.size, total);
        assert_eq!(split.title.as_deref(), Some("Dividido"));
        let bad = s.items.iter().find(|i| i.error.is_some()).unwrap();
        assert_eq!(
            bad.error,
            Some(text!("não é um PKG do PS4", "not a PS4 PKG"))
        );
        assert_eq!(bad.role, Role::Other);
    }

    #[test]
    fn missing_folder_and_unused_icons() {
        let e = env();
        let gone = e.pkgs.join("sumiu");
        write_pkg(&gone, "a", "CUSA00001", "gd", "01.00");
        let lib = e.open();
        lib.add_folder(&gone).unwrap();
        lib.scan_blocking();
        let icon = lib.state().items[0].icon.clone().unwrap();
        assert!(lib.icon_path(&icon).is_some());

        // HD desconectado: a pasta continua cadastrada, com erro; os itens saem e o ícone também.
        std::fs::remove_dir_all(&gone).unwrap();
        lib.scan_blocking();
        let s = lib.state();
        assert_eq!(s.folders[0].error, Some(folder_not_found()));
        assert!(s.items.is_empty());
        assert!(lib.icon_path(&icon).is_none());
        assert!(matches!(
            lib.add_folder(&e.pkgs.join("nao-existe")),
            Err(LibraryError::FolderNotFound)
        ));
    }

    #[tokio::test]
    async fn runner_scans_on_start_and_on_change() {
        let e = env();
        write_pkg(&e.pkgs, "a", "CUSA00001", "gd", "01.00");
        let lib = Arc::new(e.open());
        tokio::spawn(run_library(lib.clone()));
        let wait = |lib: Arc<Library>, n: usize| async move {
            for _ in 0..300 {
                let s = lib.state();
                if s.scanned_at.is_some() && !s.scanning && s.items.len() == n {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            panic!("varredura não chegou a {n} itens");
        };
        wait(lib.clone(), 0).await;
        lib.add_folder(&e.pkgs).unwrap();
        wait(lib.clone(), 1).await;
        write_pkg(&e.pkgs, "b", "CUSA00002", "gd", "01.00");
        lib.request_scan();
        wait(lib.clone(), 2).await;
    }

    #[test]
    fn page_open_rescans_only_when_stale() {
        let e = env();
        let lib = e.open();
        lib.request_if_stale(Duration::from_secs(3600));
        assert!(lib.take_request(), "nunca varreu");
        lib.scan_blocking();
        lib.request_if_stale(Duration::from_secs(3600));
        assert!(!lib.take_request());
        lib.request_if_stale(Duration::ZERO);
        assert!(lib.take_request());
    }
}
