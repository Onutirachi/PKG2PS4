//! O que está instalado no console (armazenamento interno e HD externo), lido pelo FTP do GoldHEN.
//!
//! Cada jogo, update e DLC instalado tem o .pkg original na pasta dele (`app.pkg`, `patch.pkg`,
//! `ac.pkg`). Dele lemos só o cabeçalho e o PARAM.SFO (duas leituras pequenas), que dão content ID,
//! nome e versão, os mesmos campos que lemos dos PKGs do PC, para comparar.

use std::collections::{HashMap, HashSet};
use std::io::Cursor;

use pkg2ps4_pkg::header::{self, ENTRY_LEN, HEADER_READ_LEN, PkgHeader};
use pkg2ps4_pkg::{MAX_SFO_LEN, ParamSfo, PkgInfo, PkgKind};
use pkg2ps4_text::{Localized, Text, text};
use serde::{Deserialize, Serialize};

use crate::ftp::{self, DirEntry, FtpClient};

/// Quanto ler do começo do .pkg de uma vez (cabeçalho e, quase sempre, a tabela de entradas).
const HEAD_LEN: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstalledKind {
    Game,
    Patch,
    Dlc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Storage {
    Internal,
    External,
}

/// Onde procurar: interno e o HD externo (estendido).
pub const ROOTS: [(&str, Storage); 2] = [
    ("/user", Storage::Internal),
    ("/mnt/ext0/user", Storage::External),
];
/// Ícones dos jogos (sempre no interno).
pub const APPMETA: &str = "/user/appmeta";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InstalledItem {
    pub kind: InstalledKind,
    pub storage: Storage,
    pub title_id: String,
    /// Pasta da DLC (o rótulo do content ID).
    pub dlc_label: Option<String>,
    pub content_id: Option<String>,
    pub title: Option<String>,
    /// APP_VER do jogo/update, VERSION da DLC.
    pub version: Option<String>,
    pub size: u64,
    pub pkg_path: String,
    /// Caminho no console do icon0.png, se houver.
    pub icon_path: Option<String>,
    /// Problema ao ler os metadados (o item aparece mesmo assim).
    pub error: Option<Text>,
    /// Jogo: Title IDs de outras edições cujas DLCs ele aceita (PARAM.SFO
    /// `SERVICE_ID_ADDCONT_ADD_*`). `None` = ainda não lido (estado salvo por versão antiga).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub addcont: Option<Vec<String>>,
}

/// Metadados de um .pkg instalado.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PkgMeta {
    pub content_id: String,
    pub title: Option<String>,
    pub version: Option<String>,
    #[serde(default)]
    pub addcont: Vec<String>,
}

/// Metadados já lidos, por caminho e tamanho, para uma nova varredura não reler tudo.
pub type MetaCache = HashMap<String, (u64, PkgMeta)>;

/// Erro ao ler um PKG instalado. `Display` em português; [`Localized::text`] nas duas línguas.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    Ftp(#[from] ftp::Error),
    Pkg(#[from] pkg2ps4_pkg::Error),
}

impl Localized for Error {
    fn text(&self) -> Text {
        match self {
            Self::Ftp(e) => e.text(),
            Self::Pkg(e) => {
                text!("PKG instalado ilegível", "unreadable installed PKG").colon(&e.text())
            }
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Ftp(e) => e.fmt(f),
            Self::Pkg(e) => write!(f, "PKG instalado ilegível: {e}"),
        }
    }
}

/// Lê cabeçalho e PARAM.SFO de um .pkg no console.
pub async fn read_pkg_meta(ftp: &mut FtpClient, path: &str) -> Result<PkgMeta, Error> {
    let mut head = ftp.read_range(path, 0, HEAD_LEN).await?;
    if head.len() < HEADER_READ_LEN {
        return Err(pkg2ps4_pkg::Error::Truncated.into());
    }
    let header = PkgHeader::parse(&head)?;
    let table_end = header.entry_table_offset as usize + header.entry_count as usize * ENTRY_LEN;
    if table_end > head.len() {
        head = ftp.read_range(path, 0, table_end).await?;
    }
    let entries = header::read_entries(&mut Cursor::new(&head), &header)?;
    let sfo = match entries.iter().find(|e| e.id == header::ENTRY_PARAM_SFO) {
        Some(e) if !e.is_encrypted() && e.size <= MAX_SFO_LEN => {
            let data = ftp
                .read_range(path, u64::from(e.offset), e.size as usize)
                .await?;
            Some(ParamSfo::parse(&data)?)
        }
        _ => None,
    };
    let info = PkgInfo::from_parts(header, sfo, None);
    Ok(PkgMeta {
        content_id: info.content_id().to_owned(),
        title: info
            .title(None)
            .map(|t| t.split_whitespace().collect::<Vec<_>>().join(" ")),
        version: info.version().map(str::to_owned),
        addcont: info.addcont_title_ids(),
    })
}

/// TITLE_ID de jogo: 4 letras maiúsculas + 5 dígitos (CUSA12345, SLUS21351…).
fn is_title_id(name: &str) -> bool {
    let b = name.as_bytes();
    b.len() == 9
        && b[..4].iter().all(u8::is_ascii_uppercase)
        && b[4..].iter().all(u8::is_ascii_digit)
}

/// Lista uma pasta; se ela não existir, devolve vazio.
async fn list_or_empty(ftp: &mut FtpClient, path: &str) -> Result<Vec<DirEntry>, ftp::Error> {
    match ftp.list(path).await {
        Err(e) if e.is_not_found() => Ok(Vec::new()),
        r => r,
    }
}

struct Found {
    kind: InstalledKind,
    storage: Storage,
    title_id: String,
    dlc_label: Option<String>,
    pkg_path: String,
    size: u64,
    icon_path: Option<String>,
}

/// Varre o console. Erros de FTP param a varredura (sem conexão não há o que mostrar); um .pkg
/// ilegível só marca o item.
pub async fn scan(
    ftp: &mut FtpClient,
    cache: &mut MetaCache,
) -> Result<Vec<InstalledItem>, ftp::Error> {
    let appmeta: HashSet<String> = list_or_empty(ftp, APPMETA)
        .await?
        .into_iter()
        .filter(|e| e.is_dir)
        .map(|e| e.name)
        .collect();
    let game_icon = |tid: &str| {
        appmeta
            .contains(tid)
            .then(|| format!("{APPMETA}/{tid}/icon0.png"))
    };

    let mut found = Vec::new();
    for (root, storage) in ROOTS {
        for (dir, file, kind) in [
            ("app", "app.pkg", InstalledKind::Game),
            ("patch", "patch.pkg", InstalledKind::Patch),
        ] {
            let base = format!("{root}/{dir}");
            for tid in list_or_empty(ftp, &base).await? {
                if !tid.is_dir || !is_title_id(&tid.name) {
                    continue;
                }
                let folder = format!("{base}/{}", tid.name);
                let files = list_or_empty(ftp, &folder).await?;
                if let Some(pkg) = files.iter().find(|f| !f.is_dir && f.name == file) {
                    found.push(Found {
                        kind,
                        storage,
                        title_id: tid.name.clone(),
                        dlc_label: None,
                        pkg_path: format!("{folder}/{file}"),
                        size: pkg.size,
                        icon_path: game_icon(&tid.name),
                    });
                }
            }
        }

        let base = format!("{root}/addcont");
        for tid in list_or_empty(ftp, &base).await? {
            if !tid.is_dir || !is_title_id(&tid.name) {
                continue;
            }
            let tid_dir = format!("{base}/{}", tid.name);
            for label in list_or_empty(ftp, &tid_dir).await? {
                if !label.is_dir {
                    continue;
                }
                let folder = format!("{tid_dir}/{}", label.name);
                let files = list_or_empty(ftp, &folder).await?;
                let Some(pkg) = files.iter().find(|f| !f.is_dir && f.name == "ac.pkg") else {
                    continue;
                };
                let icon = files
                    .iter()
                    .any(|f| f.name == "icon0.png")
                    .then(|| format!("{folder}/icon0.png"))
                    .or_else(|| game_icon(&tid.name));
                found.push(Found {
                    kind: InstalledKind::Dlc,
                    storage,
                    title_id: tid.name.clone(),
                    dlc_label: Some(label.name.clone()),
                    pkg_path: format!("{folder}/ac.pkg"),
                    size: pkg.size,
                    icon_path: icon,
                });
            }
        }
    }

    let mut items = Vec::with_capacity(found.len());
    for f in found {
        let cached = cache
            .get(&f.pkg_path)
            .filter(|(size, _)| *size == f.size)
            .map(|(_, m)| m.clone());
        let meta = match cached {
            Some(m) => Ok(m),
            None => match read_pkg_meta(ftp, &f.pkg_path).await {
                Ok(m) => {
                    cache.insert(f.pkg_path.clone(), (f.size, m.clone()));
                    Ok(m)
                }
                // Conexão caiu: não adianta seguir.
                Err(Error::Ftp(e)) if !matches!(e, ftp::Error::Reply { .. }) => return Err(e),
                Err(e) => Err(e.text()),
            },
        };
        let (content_id, title, version, addcont, error) = match meta {
            Ok(m) => (
                Some(m.content_id),
                m.title,
                m.version,
                Some(m.addcont),
                None,
            ),
            Err(e) => (None, None, None, None, Some(e)),
        };
        items.push(InstalledItem {
            kind: f.kind,
            storage: f.storage,
            title_id: f.title_id,
            dlc_label: f.dlc_label,
            content_id,
            title,
            version,
            size: f.size,
            pkg_path: f.pkg_path,
            icon_path: f.icon_path,
            error,
            addcont,
        });
    }
    // Some do cache o que não está mais no console.
    let present: HashSet<&str> = items.iter().map(|i| i.pkg_path.as_str()).collect();
    cache.retain(|path, _| present.contains(path.as_str()));
    Ok(items)
}

/// Tipo do PKG do PC equivalente ao instalado (para comparar).
pub fn kind_matches(installed: InstalledKind, pkg: PkgKind) -> bool {
    matches!(
        (installed, pkg),
        (InstalledKind::Game, PkgKind::Game | PkgKind::App)
            | (InstalledKind::Patch, PkgKind::Patch)
            | (InstalledKind::Dlc, PkgKind::Dlc | PkgKind::DlcLicense)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ftp_fake;
    use pkg2ps4_pkg::header::{CONTENT_TYPE_AC, FLAG_CUMULATIVE_PATCH};
    use pkg2ps4_pkg::testing::{PkgBuilder, SfoBuilder};

    fn pkg(cid: &str, category: &str, app_ver: &str, body: usize) -> Vec<u8> {
        let sfo = SfoBuilder::new()
            .text("TITLE", "Jogo\nde  Teste")
            .text("CONTENT_ID", cid)
            .text("CATEGORY", category)
            .text("APP_VER", app_ver)
            .text("VERSION", "01.00")
            .build();
        let mut b = PkgBuilder::new(cid).sfo(sfo).body(body);
        if category == "ac" {
            b = b.content_type(CONTENT_TYPE_AC);
        }
        if category == "gp" {
            b = b.content_flags(FLAG_CUMULATIVE_PATCH);
        }
        b.build()
    }

    const GAME: &str = "UP0001-CUSA00001_00-GAME000000000001";

    #[tokio::test]
    async fn scans_internal_and_external() {
        let files = vec![
            // Interno: jogo + update + DLC, e uma pasta de sistema sem app.pkg.
            (
                "/user/app/CUSA00001/app.pkg".into(),
                pkg(GAME, "gd", "01.00", 100_000),
            ),
            ("/user/app/CUSA00001/app.json".into(), vec![0; 10]),
            ("/user/app/NPXS39041/x".into(), vec![0; 1]),
            ("/user/app/gbt/x".into(), vec![0; 1]),
            (
                "/user/patch/CUSA00001/patch.pkg".into(),
                pkg(GAME, "gp", "01.10", 0),
            ),
            (
                "/user/addcont/CUSA00001/BONUS/ac.pkg".into(),
                pkg("UP0001-CUSA00001_00-BONUS00000000000", "ac", "", 0),
            ),
            ("/user/addcont/CUSA00001/BONUS/icon0.png".into(), vec![0; 3]),
            ("/user/appmeta/CUSA00001/icon0.png".into(), vec![0; 3]),
            // Externo: um jogo com PKG estragado.
            (
                "/mnt/ext0/user/app/CUSA00002/app.pkg".into(),
                b"lixo".to_vec(),
            ),
        ];
        let addr = ftp_fake::serve(files).await;
        let mut ftp = FtpClient::connect(addr).await.unwrap();
        let mut cache = MetaCache::new();
        let items = scan(&mut ftp, &mut cache).await.unwrap();

        assert_eq!(items.len(), 4, "{items:#?}");
        let game = &items[0];
        assert_eq!(game.kind, InstalledKind::Game);
        assert_eq!(game.storage, Storage::Internal);
        assert_eq!(game.content_id.as_deref(), Some(GAME));
        assert_eq!(game.title.as_deref(), Some("Jogo de Teste"));
        assert_eq!(game.version.as_deref(), Some("01.00"));
        assert_eq!(
            game.icon_path.as_deref(),
            Some("/user/appmeta/CUSA00001/icon0.png")
        );

        let patch = &items[1];
        assert_eq!(patch.kind, InstalledKind::Patch);
        assert_eq!(patch.version.as_deref(), Some("01.10"));

        let ext = items
            .iter()
            .find(|i| i.storage == Storage::External)
            .unwrap();
        assert_eq!(ext.storage, Storage::External);
        assert!(ext.error.is_some());
        assert_eq!(ext.icon_path, None);

        let dlc = items.iter().find(|i| i.kind == InstalledKind::Dlc).unwrap();
        assert_eq!(dlc.kind, InstalledKind::Dlc);
        assert_eq!(dlc.dlc_label.as_deref(), Some("BONUS"));
        assert_eq!(dlc.version.as_deref(), Some("01.00"));
        assert_eq!(
            dlc.icon_path.as_deref(),
            Some("/user/addcont/CUSA00001/BONUS/icon0.png")
        );

        // Segunda varredura usa o cache (mesmo resultado).
        assert_eq!(cache.len(), 3);
        let again = scan(&mut ftp, &mut cache).await.unwrap();
        assert_eq!(again, items);
    }

    #[tokio::test]
    async fn entry_table_beyond_first_read() {
        // Tabela de entradas depois dos primeiros 64 KB: precisa de uma segunda leitura.
        let mut data = pkg(GAME, "gd", "02.00", 0);
        let table = 0x2_0000usize;
        let count = u32::from_be_bytes(data[0x10..0x14].try_into().unwrap()) as usize;
        let old_table = u32::from_be_bytes(data[0x18..0x1C].try_into().unwrap()) as usize;
        let entries = data[old_table..old_table + count * ENTRY_LEN].to_vec();
        data.resize(table, 0);
        data[0x18..0x1C].copy_from_slice(&(table as u32).to_be_bytes());
        data.extend_from_slice(&entries);
        let addr = ftp_fake::serve(vec![("/a.pkg".into(), data)]).await;
        let mut ftp = FtpClient::connect(addr).await.unwrap();
        let meta = read_pkg_meta(&mut ftp, "/a.pkg").await.unwrap();
        assert_eq!(meta.version.as_deref(), Some("02.00"));
    }

    #[test]
    fn title_ids() {
        assert!(is_title_id("CUSA00411"));
        assert!(is_title_id("SLUS21351"));
        assert!(!is_title_id("gbt"));
        assert!(!is_title_id("CUSA0041"));
        assert!(!is_title_id("cusa00411"));
    }
}
