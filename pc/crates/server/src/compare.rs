//! Biblioteca × instalado (T043): o selo de cada PKG da biblioteca.
//!
//! Função pura sobre a biblioteca, o último resultado da varredura do console e a fila:
//!
//! - **jogo base**: compara com o jogo instalado do mesmo Title ID;
//! - **update**: compara com o update instalado do mesmo Title ID; sem update instalado, com a versão do
//!   jogo base (o update é mais novo que o jogo → "update a aplicar");
//! - **DLC**: procura a DLC instalada pelo CONTENT_ID.
//!
//! Versão igual → `installed`; PKG mais novo que o instalado → `update`; mais velho → `older`
//! (a versão instalada é mais nova). Não instalado → `new`, ou `base_missing` quando é update/DLC e o
//! jogo base não está instalado nem na fila (mesma regra do aviso da fila, T044).
//!
//! A fila entra de dois jeitos: jogo base na fila (esperando, em andamento ou concluído) conta como
//! presente; e um item concluído depois da última varredura conta como instalado, para o selo não
//! voltar a "novo" no intervalo até a varredura seguinte. Sem nenhuma varredura do console (nem
//! `installed.json`), não há selo: não dá para saber.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashSet};

use pkg2ps4_ps4::installed::{InstalledItem, InstalledKind};
use serde::Serialize;

use crate::installed::InstalledState;
use crate::jobs::{Job, JobState, Role};
use crate::library::LibraryItem;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Badge {
    /// Não está instalado.
    New,
    /// Instalado na mesma versão.
    Installed,
    /// Instalado numa versão mais antiga (o PKG atualiza).
    Update,
    /// Instalado numa versão mais nova que a do PKG.
    Older,
    /// Update ou DLC sem o jogo base instalado nem na fila.
    BaseMissing,
}

/// Situação de um PKG da biblioteca.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ItemStatus {
    /// `None`: sem varredura do console, PKG ilegível ou de tipo desconhecido.
    pub badge: Option<Badge>,
    /// Versão instalada usada na comparação.
    pub installed_version: Option<String>,
    /// Item da fila ainda não terminado com este arquivo.
    pub job_id: Option<String>,
}

/// Selos por id do item da biblioteca.
pub type Badges = BTreeMap<String, ItemStatus>;

/// O que se sabe instalado: a varredura mais o que a fila concluiu depois dela.
struct Present<'a> {
    games: Vec<(&'a str, Option<&'a str>)>,
    patches: Vec<(&'a str, Option<&'a str>)>,
    /// (CONTENT_ID, versão).
    dlcs: Vec<(&'a str, Option<&'a str>)>,
    /// Title IDs com jogo base instalado ou na fila.
    bases: HashSet<&'a str>,
}

impl<'a> Present<'a> {
    fn new(
        installed: &'a [InstalledItem],
        scanned_at: u64,
        jobs: &'a [Job],
        library: &'a [LibraryItem],
    ) -> Self {
        let mut p = Self {
            games: Vec::new(),
            patches: Vec::new(),
            dlcs: Vec::new(),
            bases: HashSet::new(),
        };
        for i in installed {
            let version = i.version.as_deref();
            match i.kind {
                InstalledKind::Game => {
                    p.games.push((&i.title_id, version));
                    p.bases.insert(&i.title_id);
                }
                InstalledKind::Patch => p.patches.push((&i.title_id, version)),
                InstalledKind::Dlc => {
                    if let Some(cid) = i.content_id.as_deref() {
                        p.dlcs.push((cid, version));
                    }
                }
            }
        }
        for j in jobs {
            if matches!(j.state, JobState::Failed | JobState::Cancelled) {
                continue;
            }
            let done_after_scan =
                j.state == JobState::Done && j.finished_at.is_some_and(|t| t > scanned_at);
            let version = j.version.as_deref();
            match (j.role, j.title_id.as_deref()) {
                (Role::Base, Some(t)) => {
                    p.bases.insert(t);
                    if done_after_scan {
                        p.games.retain(|(g, _)| *g != t);
                        p.games.push((t, version));
                    }
                }
                (Role::Patch, Some(t)) if done_after_scan => {
                    p.patches.retain(|(g, _)| *g != t);
                    p.patches.push((t, version));
                }
                (Role::Dlc, _) if done_after_scan => {
                    p.dlcs.retain(|(c, _)| *c != j.content_id);
                    p.dlcs.push((&j.content_id, version));
                }
                _ => {}
            }
        }
        // Jogo presente aceita DLC de outras edições (SERVICE_ID_ADDCONT_ADD_*): para essas DLCs, ele
        // conta como jogo base. O vínculo vem do jogo instalado ou do PKG do jogo/atualização no PC.
        let mut aliases: Vec<(&'a str, &'a str)> = Vec::new();
        for i in installed.iter().filter(|i| i.kind == InstalledKind::Game) {
            for t in i.addcont.iter().flatten() {
                aliases.push((&i.title_id, t));
            }
        }
        for it in library.iter().filter(|it| it.role != Role::Dlc) {
            if let Some(g) = it.title_id.as_deref() {
                for t in &it.addcont {
                    aliases.push((g, t));
                }
            }
        }
        for (game, other) in aliases {
            if p.bases.contains(game) {
                p.bases.insert(other);
            }
        }
        p
    }

    fn find(list: &[(&'a str, Option<&'a str>)], key: &str) -> Option<Option<&'a str>> {
        list.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
    }
}

/// Compara versões como "01.05": por números, parte a parte; `None` se alguma não for número.
pub fn compare_versions(a: &str, b: &str) -> Option<Ordering> {
    let parse = |s: &str| -> Option<Vec<u32>> {
        s.trim().split('.').map(|p| p.trim().parse().ok()).collect()
    };
    let (a, b) = (parse(a)?, parse(b)?);
    let len = a.len().max(b.len());
    let at = |v: &[u32], i: usize| v.get(i).copied().unwrap_or(0);
    Some(
        (0..len)
            .map(|i| at(&a, i).cmp(&at(&b, i)))
            .find(|o| o.is_ne())
            .unwrap_or(Ordering::Equal),
    )
}

/// Selo comparando a versão do PKG com a instalada; `unknown` quando alguma é ilegível.
fn by_version(pkg: Option<&str>, installed: Option<&str>, unknown: Badge) -> Badge {
    match pkg.zip(installed).and_then(|(p, i)| compare_versions(p, i)) {
        Some(Ordering::Greater) => Badge::Update,
        Some(Ordering::Less) => Badge::Older,
        Some(Ordering::Equal) => Badge::Installed,
        None => unknown,
    }
}

fn status_of(item: &LibraryItem, present: &Present<'_>) -> (Option<Badge>, Option<String>) {
    if item.error.is_some() {
        return (None, None);
    }
    let Some(title_id) = item.title_id.as_deref() else {
        return (None, None);
    };
    let version = item.version.as_deref();
    let base_here = present.bases.contains(title_id);
    // Versão ilegível: o mesmo conteúdo está instalado, só não se sabe se na mesma versão. Update sem
    // update instalado (comparado com o jogo) não está instalado: fica "update".
    let found = match item.role {
        Role::Base => Present::find(&present.games, title_id).map(|v| (v, Badge::Installed)),
        Role::Patch => Present::find(&present.patches, title_id)
            .map(|v| (v, Badge::Installed))
            .or_else(|| Present::find(&present.games, title_id).map(|v| (v, Badge::Update))),
        Role::Dlc => item
            .content_id
            .as_deref()
            .and_then(|cid| Present::find(&present.dlcs, cid))
            .map(|v| (v, Badge::Installed)),
        Role::Other => return (None, None),
    };
    match found {
        Some((inst, unknown)) => (
            Some(by_version(version, inst, unknown)),
            inst.map(str::to_owned),
        ),
        None if item.role.needs_base() && !base_here => (Some(Badge::BaseMissing), None),
        None => (Some(Badge::New), None),
    }
}

/// Selo de cada item da biblioteca.
pub fn badges(library: &[LibraryItem], installed: &InstalledState, jobs: &[Job]) -> Badges {
    let present = installed
        .scanned_at
        .map(|at| Present::new(&installed.items, at, jobs, library));
    library
        .iter()
        .map(|item| {
            let (badge, installed_version) = match &present {
                Some(p) => status_of(item, p),
                None => (None, None),
            };
            let job_id = jobs
                .iter()
                .rev()
                .find(|j| j.path == item.path && !j.state.is_final())
                .map(|j| j.id.clone());
            let status = ItemStatus {
                badge,
                installed_version,
                job_id,
            };
            (item.id.clone(), status)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::{NewJob, Queue, Save};
    use pkg2ps4_ps4::installed::Storage;
    use std::path::PathBuf;

    fn lib(id: &str, role: Role, title_id: &str, cid: &str, version: &str) -> LibraryItem {
        LibraryItem {
            id: id.to_owned(),
            path: PathBuf::from(format!("/pkgs/{id}.pkg")),
            parts: 1,
            size: 1,
            modified: 0,
            content_id: Some(cid.to_owned()),
            title_id: Some(title_id.to_owned()),
            title: Some("Jogo".to_owned()),
            kind: None,
            license: false,
            role,
            version: Some(version.to_owned()),
            required_firmware: None,
            icon: None,
            error: None,
            addcont: Vec::new(),
        }
    }

    fn inst(kind: InstalledKind, title_id: &str, cid: &str, version: &str) -> InstalledItem {
        InstalledItem {
            kind,
            storage: Storage::Internal,
            title_id: title_id.to_owned(),
            dlc_label: None,
            content_id: Some(cid.to_owned()),
            title: None,
            version: Some(version.to_owned()),
            size: 1,
            pkg_path: String::new(),
            icon_path: None,
            error: None,
            addcont: None,
        }
    }

    fn state(items: Vec<InstalledItem>) -> InstalledState {
        InstalledState {
            items,
            scanned_at: Some(1000),
            ..Default::default()
        }
    }

    fn badge(b: &Badges, id: &str) -> Option<Badge> {
        b[id].badge
    }

    const A: &str = "CUSA00001";
    const A_CID: &str = "EP0001-CUSA00001_00-GAME000000000000";
    const A_DLC: &str = "EP0001-CUSA00001_00-DLC0000000000001";
    const B: &str = "CUSA00002";

    #[test]
    fn dlc_of_other_edition_counts_the_game_that_accepts_it() {
        // Spider-Man CUSA11995 aceita as DLCs do CUSA11993 (SERVICE_ID_ADDCONT_ADD_2).
        let other_dlc = lib(
            "other-dlc",
            Role::Dlc,
            B,
            "EP0001-CUSA00002_00-DLC0000000000001",
            "01.00",
        );
        let mut game_pc = lib("game", Role::Base, A, A_CID, "01.00");
        game_pc.addcont = vec![B.to_owned()];

        // Sem o jogo em lugar nenhum: base ausente.
        let none = state(Vec::new());
        let b = badges(&[game_pc.clone(), other_dlc.clone()], &none, &[]);
        assert_eq!(badge(&b, "other-dlc"), Some(Badge::BaseMissing));

        // Jogo instalado e o vínculo vindo do PKG do PC.
        let installed = state(vec![inst(InstalledKind::Game, A, A_CID, "01.00")]);
        let b = badges(&[game_pc, other_dlc.clone()], &installed, &[]);
        assert_eq!(badge(&b, "other-dlc"), Some(Badge::New));

        // Só o jogo instalado (sem o PKG no PC): o vínculo vem do instalado.
        let mut game_ps4 = inst(InstalledKind::Game, A, A_CID, "01.00");
        game_ps4.addcont = Some(vec![B.to_owned()]);
        let b = badges(&[other_dlc], &state(vec![game_ps4]), &[]);
        assert_eq!(badge(&b, "other-dlc"), Some(Badge::New));
    }

    #[test]
    fn versions_compare_by_number() {
        assert_eq!(compare_versions("01.05", "01.10"), Some(Ordering::Less));
        assert_eq!(compare_versions("1.10", "01.09"), Some(Ordering::Greater));
        assert_eq!(compare_versions("01.00", "1.0"), Some(Ordering::Equal));
        assert_eq!(compare_versions("01.00", "01.00.01"), Some(Ordering::Less));
        assert_eq!(compare_versions("x", "01.00"), None);
    }

    #[test]
    fn base_patch_and_dlc_against_installed() {
        let library = vec![
            lib("game", Role::Base, A, A_CID, "01.00"),
            lib("patch-old", Role::Patch, A, A_CID, "01.02"),
            lib("patch-same", Role::Patch, A, A_CID, "01.05"),
            lib("patch-new", Role::Patch, A, A_CID, "01.10"),
            lib("dlc", Role::Dlc, A, A_DLC, "01.00"),
            lib(
                "dlc-other",
                Role::Dlc,
                A,
                "EP0001-CUSA00001_00-DLC0000000000002",
                "01.00",
            ),
            lib(
                "b-game",
                Role::Base,
                B,
                "EP0001-CUSA00002_00-GAME000000000000",
                "01.00",
            ),
            lib(
                "b-patch",
                Role::Patch,
                B,
                "EP0001-CUSA00002_00-GAME000000000000",
                "01.01",
            ),
            lib(
                "b-dlc",
                Role::Dlc,
                B,
                "EP0001-CUSA00002_00-DLC0000000000001",
                "01.00",
            ),
        ];
        let installed = state(vec![
            inst(InstalledKind::Game, A, A_CID, "01.00"),
            inst(InstalledKind::Patch, A, A_CID, "01.05"),
            inst(InstalledKind::Dlc, A, A_DLC, "01.00"),
        ]);
        let b = badges(&library, &installed, &[]);
        assert_eq!(badge(&b, "game"), Some(Badge::Installed));
        assert_eq!(badge(&b, "patch-old"), Some(Badge::Older));
        assert_eq!(b["patch-old"].installed_version.as_deref(), Some("01.05"));
        assert_eq!(badge(&b, "patch-same"), Some(Badge::Installed));
        assert_eq!(badge(&b, "patch-new"), Some(Badge::Update));
        assert_eq!(badge(&b, "dlc"), Some(Badge::Installed));
        assert_eq!(badge(&b, "dlc-other"), Some(Badge::New));
        assert_eq!(badge(&b, "b-game"), Some(Badge::New));
        assert_eq!(badge(&b, "b-patch"), Some(Badge::BaseMissing));
        assert_eq!(badge(&b, "b-dlc"), Some(Badge::BaseMissing));
    }

    #[test]
    fn patch_without_installed_patch_compares_with_game() {
        let library = vec![lib("patch", Role::Patch, A, A_CID, "01.05")];
        let b = badges(
            &library,
            &state(vec![inst(InstalledKind::Game, A, A_CID, "01.00")]),
            &[],
        );
        assert_eq!(badge(&b, "patch"), Some(Badge::Update));
        assert_eq!(b["patch"].installed_version.as_deref(), Some("01.00"));
    }

    #[test]
    fn no_scan_unknown_or_unreadable_get_no_badge() {
        let mut broken = lib("broken", Role::Base, A, A_CID, "01.00");
        broken.error = Some(pkg2ps4_text::Text::same("ilegível"));
        let library = vec![
            lib("game", Role::Base, A, A_CID, "01.00"),
            lib("other", Role::Other, A, A_CID, "01.00"),
            broken,
        ];
        let b = badges(&library, &InstalledState::default(), &[]);
        assert_eq!(badge(&b, "game"), None);
        let b = badges(&library, &state(vec![]), &[]);
        assert_eq!(badge(&b, "game"), Some(Badge::New));
        assert_eq!(badge(&b, "other"), None);
        assert_eq!(badge(&b, "broken"), None);
    }

    #[test]
    fn unreadable_installed_version_still_counts_as_installed() {
        let mut game = inst(InstalledKind::Game, A, A_CID, "");
        game.version = None;
        let library = vec![lib("game", Role::Base, A, A_CID, "01.00")];
        let b = badges(&library, &state(vec![game]), &[]);
        assert_eq!(badge(&b, "game"), Some(Badge::Installed));
    }

    fn job(q: &Queue, item: &LibraryItem) -> String {
        q.add(NewJob {
            path: item.path.clone(),
            content_id: item.content_id.clone().unwrap(),
            title_id: item.title_id.clone(),
            title: "Jogo".to_owned(),
            kind: "x".to_owned(),
            license: false,
            role: item.role,
            version: item.version.clone(),
            size: 1,
        })
        .unwrap()
        .id
    }

    #[test]
    fn queue_counts_base_and_fresh_installs() {
        let game = lib(
            "b-game",
            Role::Base,
            B,
            "EP0001-CUSA00002_00-GAME000000000000",
            "01.00",
        );
        let patch = lib(
            "b-patch",
            Role::Patch,
            B,
            "EP0001-CUSA00002_00-GAME000000000000",
            "01.01",
        );
        let library = vec![game.clone(), patch.clone()];
        let q = Queue::in_memory();
        let id = job(&q, &game);

        // Base esperando na fila: o update deixa de ser "base ausente"; o próprio item aponta o job.
        let b = badges(&library, &state(vec![]), &q.list());
        assert_eq!(badge(&b, "b-patch"), Some(Badge::New));
        assert_eq!(badge(&b, "b-game"), Some(Badge::New));
        assert_eq!(b["b-game"].job_id.as_deref(), Some(id.as_str()));
        assert_eq!(b["b-patch"].job_id, None);

        // Concluído depois da última varredura: conta como instalado; o update compara com ele.
        q.update(&id, Save::Now, |j| {
            j.state = JobState::Done;
            j.finished_at = Some(2000);
        });
        let b = badges(&library, &state(vec![]), &q.list());
        assert_eq!(badge(&b, "b-game"), Some(Badge::Installed));
        assert_eq!(b["b-game"].job_id, None);
        assert_eq!(badge(&b, "b-patch"), Some(Badge::Update));

        // A varredura seguinte manda: concluído antes dela não conta como instalado.
        let mut later = state(vec![]);
        later.scanned_at = Some(3000);
        let b = badges(&library, &later, &q.list());
        assert_eq!(badge(&b, "b-game"), Some(Badge::New));

        // Base que falhou não conta.
        q.update(&id, Save::Now, |j| j.state = JobState::Failed);
        let b = badges(&library, &state(vec![]), &q.list());
        assert_eq!(badge(&b, "b-patch"), Some(Badge::BaseMissing));
    }
}
