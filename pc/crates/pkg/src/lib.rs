//! Leitura de PKG do PS4: cabeçalho, entry table, PARAM.SFO e ícone.
//!
//! Só lê os metadados em claro que ficam antes do conteúdo do jogo, por seek; nunca o arquivo inteiro.

pub mod header;
pub mod sfo;
#[cfg(any(test, feature = "testing"))]
pub mod testing;

use std::fs::File;
use std::io::{BufReader, Read, Seek};
use std::path::{Path, PathBuf};

use pkg2ps4_text::{Localized, Text, text};

pub use header::{Entry, PkgHeader};
pub use sfo::{ParamSfo, SfoValue};

/// Tamanho máximo aceito para o PARAM.SFO.
pub const MAX_SFO_LEN: u32 = 64 * 1024;
/// Tamanho máximo aceito para o icon0.png.
pub const MAX_ICON_LEN: u32 = 8 * 1024 * 1024;

/// Erro de leitura de PKG. `Display` em português; [`Localized::text`] nas duas línguas.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    NotPkg,
    Truncated,
    /// Detalhe em (português, inglês).
    InvalidPkg((&'static str, &'static str)),
    /// Detalhe em (português, inglês).
    InvalidSfo((&'static str, &'static str)),
    Encrypted(u32),
    NotDownloaded,
    Incomplete {
        found: u64,
        expected: u64,
    },
    IncompleteSplit {
        found: u64,
        expected: u64,
    },
    Io(#[from] std::io::Error),
}

impl Localized for Error {
    fn text(&self) -> Text {
        match self {
            Self::NotPkg => text!("não é um PKG do PS4", "not a PS4 PKG"),
            Self::Truncated => text!("PKG truncado", "truncated PKG"),
            Self::InvalidPkg((pt, en)) => text!("PKG inválido: {pt}", "invalid PKG: {en}"),
            Self::InvalidSfo((pt, en)) => {
                text!("PARAM.SFO inválido: {pt}", "invalid PARAM.SFO: {en}")
            }
            Self::Encrypted(id) => text!(
                "entrada 0x{id:04X} criptografada",
                "entry 0x{id:04X} is encrypted"
            ),
            Self::NotDownloaded => text!(
                "arquivo ainda vazio no início; download em andamento?",
                "file still empty at the start; download in progress?"
            ),
            Self::Incomplete { found, expected } => text!(
                "arquivo incompleto ({found} de {expected} bytes); download em andamento?",
                "incomplete file ({found} of {expected} bytes); download in progress?"
            ),
            Self::IncompleteSplit { found, expected } => text!(
                "PKG dividido incompleto: partes somam {found} bytes, esperado {expected}",
                "incomplete split PKG: parts add up to {found} bytes, expected {expected}"
            ),
            Self::Io(e) => pkg2ps4_text::io(e),
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            // texto do sistema completo para a CLI e os logs
            Self::Io(e) => e.fmt(f),
            _ => f.write_str(&self.text().pt),
        }
    }
}

/// O que o PKG instala.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PkgKind {
    /// Jogo (aplicativo base).
    Game,
    /// Atualização (patch), incluindo backports.
    Patch,
    /// DLC com dados.
    Dlc,
    /// DLC só com licença (desbloqueia conteúdo que já vem no jogo).
    DlcLicense,
    /// Aplicativo que não é jogo.
    App,
    /// Outro / desconhecido.
    Other,
}

impl PkgKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Game => "Jogo",
            Self::Patch => "Atualização",
            Self::Dlc => "DLC",
            Self::DlcLicense => "DLC (licença)",
            Self::App => "Aplicativo",
            Self::Other => "Outro",
        }
    }

    fn detect(category: Option<&str>, header: &PkgHeader) -> Self {
        match category {
            Some("gd") => return Self::Game,
            Some(c) if c.starts_with("gp") => return Self::Patch,
            Some("ac") => {
                return if header.content_type == header::CONTENT_TYPE_AL {
                    Self::DlcLicense
                } else {
                    Self::Dlc
                };
            }
            Some(c) if c.starts_with("gd") => return Self::App,
            _ => {}
        }
        match header.content_type {
            header::CONTENT_TYPE_GD if header.has_patch_flags() => Self::Patch,
            header::CONTENT_TYPE_GD => Self::Game,
            header::CONTENT_TYPE_DP => Self::Patch,
            header::CONTENT_TYPE_AC => Self::Dlc,
            header::CONTENT_TYPE_AL => Self::DlcLicense,
            _ => Self::Other,
        }
    }
}

/// Metadados de um PKG.
#[derive(Debug, Clone)]
pub struct PkgInfo {
    pub header: PkgHeader,
    pub sfo: Option<ParamSfo>,
    pub icon: Option<Vec<u8>>,
    pub kind: PkgKind,
}

impl PkgInfo {
    /// Monta a partir de partes já lidas (ex.: pelo FTP do console), detectando o tipo.
    pub fn from_parts(header: PkgHeader, sfo: Option<ParamSfo>, icon: Option<Vec<u8>>) -> Self {
        let kind = PkgKind::detect(sfo.as_ref().and_then(|s| s.text("CATEGORY")), &header);
        Self {
            header,
            sfo,
            icon,
            kind,
        }
    }

    pub fn content_id(&self) -> &str {
        self.sfo
            .as_ref()
            .and_then(|s| s.text("CONTENT_ID"))
            .unwrap_or(&self.header.content_id)
    }

    pub fn title_id(&self) -> Option<&str> {
        self.sfo
            .as_ref()
            .and_then(|s| s.text("TITLE_ID"))
            .or_else(|| self.header.title_id())
    }

    pub fn title(&self, language: Option<u8>) -> Option<&str> {
        self.sfo.as_ref().and_then(|s| s.title(language))
    }

    pub fn category(&self) -> Option<&str> {
        self.sfo.as_ref().and_then(|s| s.text("CATEGORY"))
    }

    /// Versão relevante para o tipo: APP_VER para jogo/patch, VERSION para DLC.
    pub fn version(&self) -> Option<&str> {
        let sfo = self.sfo.as_ref()?;
        match self.kind {
            PkgKind::Dlc | PkgKind::DlcLicense => sfo.text("VERSION"),
            _ => sfo.text("APP_VER").or_else(|| sfo.text("VERSION")),
        }
    }

    /// Title IDs de outras edições cujas DLCs este jogo aceita (`SERVICE_ID_ADDCONT_ADD_1..7`, como
    /// "EP9000-CUSA11993_00" → "CUSA11993"). O próprio Title ID fica de fora.
    pub fn addcont_title_ids(&self) -> Vec<String> {
        let Some(sfo) = self.sfo.as_ref() else {
            return Vec::new();
        };
        let own = self.title_id();
        let mut out: Vec<String> = Vec::new();
        for n in 1..=7 {
            let Some(service) = sfo.text(&format!("SERVICE_ID_ADDCONT_ADD_{n}")) else {
                continue;
            };
            // "XX0000-CUSA11993_00": o Title ID vem entre o hífen e o sublinhado.
            let Some(tid) = service
                .split_once('-')
                .map(|(_, rest)| rest.split('_').next().unwrap_or(rest))
            else {
                continue;
            };
            let b = tid.as_bytes();
            let valid = b.len() == 9
                && b[..4].iter().all(u8::is_ascii_uppercase)
                && b[4..].iter().all(u8::is_ascii_digit);
            if valid && Some(tid) != own && !out.iter().any(|t| t == tid) {
                out.push(tid.to_owned());
            }
        }
        out
    }

    /// Firmware mínimo (SYSTEM_VER), como "5.05".
    pub fn required_firmware(&self) -> Option<String> {
        let v = self.sfo.as_ref()?.int("SYSTEM_VER")?;
        if v == 0 {
            return None;
        }
        // 0x05050000 → "5.05" (BCD)
        let major = (v >> 24) & 0xFF;
        let minor = (v >> 16) & 0xFF;
        Some(format!("{:x}.{:02x}", major, minor))
    }
}

/// Lê os metadados de um PKG. A ausência de PARAM.SFO ou ícone não é erro.
pub fn read_info<R: Read + Seek>(r: &mut R) -> Result<PkgInfo, Error> {
    let header = header::read_header(r)?;
    let entries = header::read_entries(r, &header)?;
    let find = |id| entries.iter().find(|e| e.id == id);

    let sfo = match find(header::ENTRY_PARAM_SFO) {
        Some(e) => match header::read_entry(r, e, MAX_SFO_LEN) {
            Ok(data) => Some(ParamSfo::parse(&data)?),
            Err(Error::Encrypted(_)) => None,
            Err(err) => return Err(err),
        },
        None => None,
    };
    let icon = match find(header::ENTRY_ICON0) {
        Some(e) => match header::read_entry(r, e, MAX_ICON_LEN) {
            Ok(data) if data.starts_with(b"\x89PNG") => Some(data),
            Ok(_) | Err(Error::Encrypted(_)) => None,
            Err(err) => return Err(err),
        },
        None => None,
    };
    Ok(PkgInfo::from_parts(header, sfo, icon))
}

/// Um PKG em disco: um arquivo ou várias partes (`_0.pkg`, `_1.pkg`…).
#[derive(Debug, Clone)]
pub struct PkgFile {
    pub parts: Vec<PkgPart>,
    pub info: PkgInfo,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PkgPart {
    pub path: PathBuf,
    pub size: u64,
}

impl PkgFile {
    /// Abre um PKG pelo caminho. Se for a parte 0 de um PKG dividido, junta as outras partes.
    pub fn open(path: &Path) -> Result<Self, Error> {
        let file = File::open(path)?;
        let size = file.metadata()?.len();
        let info = read_info(&mut BufReader::with_capacity(64 * 1024, file))?;
        let first = PkgPart {
            path: path.to_path_buf(),
            size,
        };
        let expected = info.header.package_size;
        let parts = parts_from(first, expected)?;
        Ok(Self { parts, info })
    }

    pub fn total_size(&self) -> u64 {
        self.parts.iter().map(|p| p.size).sum()
    }

    pub fn is_split(&self) -> bool {
        self.parts.len() > 1
    }
}

/// Se o nome termina em `_<n>.pkg`, devolve (prefixo, n).
pub fn split_part_index(path: &Path) -> Option<(String, u32)> {
    let name = path.file_name()?.to_str()?;
    let stem = name
        .strip_suffix(".pkg")
        .or_else(|| name.strip_suffix(".PKG"))?;
    let (prefix, digits) = stem.rsplit_once('_')?;
    if digits.is_empty() || digits.len() > 3 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((prefix.to_owned(), digits.parse().ok()?))
}

/// É uma parte 1, 2… de um PKG dividido (não deve aparecer sozinha na biblioteca)?
pub fn is_secondary_part(path: &Path) -> bool {
    match split_part_index(path) {
        Some((prefix, n)) if n > 0 => {
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("pkg");
            path.with_file_name(format!("{prefix}_0.{ext}")).is_file()
        }
        _ => false,
    }
}

/// Partes de um PKG de `expected` bytes cuja primeira parte é `path`, sem ler o cabeçalho (para
/// quem já sabe o tamanho, como a fila ao reabrir). Um arquivo só quando ele já tem o tamanho todo.
pub fn parts_on_disk(path: &Path, expected: u64) -> Result<Vec<PkgPart>, Error> {
    let size = std::fs::metadata(path)?.len();
    let first = PkgPart {
        path: path.to_path_buf(),
        size,
    };
    parts_from(first, expected)
}

fn parts_from(first: PkgPart, expected: u64) -> Result<Vec<PkgPart>, Error> {
    if expected > first.size {
        collect_split_parts(first, expected)
    } else {
        Ok(vec![first])
    }
}

fn collect_split_parts(first: PkgPart, expected: u64) -> Result<Vec<PkgPart>, Error> {
    let incomplete = |found| Error::IncompleteSplit { found, expected };
    let Some((prefix, 0)) = split_part_index(&first.path) else {
        // Não é a parte 0 de um PKG dividido: é um arquivo que ainda não terminou de baixar.
        return Err(Error::Incomplete {
            found: first.size,
            expected,
        });
    };
    let ext = first
        .path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("pkg")
        .to_owned();
    let mut total = first.size;
    let mut parts = vec![first];
    for n in 1.. {
        if total >= expected {
            break;
        }
        let path = parts[0].path.with_file_name(format!("{prefix}_{n}.{ext}"));
        let Ok(meta) = std::fs::metadata(&path) else {
            break;
        };
        total += meta.len();
        parts.push(PkgPart {
            path,
            size: meta.len(),
        });
    }
    if total != expected {
        return Err(incomplete(total));
    }
    Ok(parts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{PkgBuilder, SfoBuilder};
    use std::io::Cursor;

    fn game_sfo() -> Vec<u8> {
        SfoBuilder::new()
            .text("TITLE", "Jogo de Teste")
            .text("TITLE_ID", "CUSA12345")
            .text("CONTENT_ID", "UP0001-CUSA12345_00-TESTGAME00000001")
            .text("CATEGORY", "gd")
            .text("APP_VER", "01.00")
            .text("VERSION", "01.00")
            .int("SYSTEM_VER", 0x0505_0000)
            .build()
    }

    #[test]
    fn addcont_of_other_editions() {
        // Como o Spider-Man CUSA11995, que aceita as DLCs do CUSA11993.
        let sfo = SfoBuilder::new()
            .text("TITLE_ID", "CUSA11995")
            .text("CONTENT_ID", "EP9000-CUSA11995_00-MARVELSSPIDERMAN")
            .text("CATEGORY", "gd")
            .text("SERVICE_ID_ADDCONT_ADD_1", "")
            .text("SERVICE_ID_ADDCONT_ADD_2", "EP9000-CUSA11993_00")
            .text("SERVICE_ID_ADDCONT_ADD_3", "EP9000-CUSA11995_00")
            .text("SERVICE_ID_ADDCONT_ADD_4", "lixo")
            .text("SERVICE_ID_ADDCONT_ADD_5", "EP9000-CUSA11993_00")
            .build();
        let pkg = PkgBuilder::new("EP9000-CUSA11995_00-MARVELSSPIDERMAN")
            .sfo(sfo)
            .build();
        let info = read_info(&mut Cursor::new(&pkg)).unwrap();
        assert_eq!(info.addcont_title_ids(), vec!["CUSA11993".to_owned()]);
    }

    #[test]
    fn reads_game() {
        let pkg = PkgBuilder::new("UP0001-CUSA12345_00-TESTGAME00000001")
            .sfo(game_sfo())
            .icon(b"\x89PNG\r\n\x1a\nfake".to_vec())
            .build();
        let info = read_info(&mut Cursor::new(&pkg)).unwrap();
        assert_eq!(info.kind, PkgKind::Game);
        assert_eq!(info.title(None), Some("Jogo de Teste"));
        assert_eq!(info.title_id(), Some("CUSA12345"));
        assert_eq!(info.content_id(), "UP0001-CUSA12345_00-TESTGAME00000001");
        assert_eq!(info.version(), Some("01.00"));
        assert_eq!(info.required_firmware().as_deref(), Some("5.05"));
        assert!(info.icon.as_ref().unwrap().starts_with(b"\x89PNG"));
        assert_eq!(info.header.package_size, pkg.len() as u64);
    }

    #[test]
    fn detects_kinds() {
        let cases = [
            ("gp", header::CONTENT_TYPE_GD, PkgKind::Patch),
            ("ac", header::CONTENT_TYPE_AC, PkgKind::Dlc),
            ("ac", header::CONTENT_TYPE_AL, PkgKind::DlcLicense),
            ("gde", header::CONTENT_TYPE_GD, PkgKind::App),
        ];
        for (category, content_type, expected) in cases {
            let sfo = SfoBuilder::new()
                .text("CATEGORY", category)
                .text("VERSION", "01.00")
                .build();
            let pkg = PkgBuilder::new("EP0001-CUSA00001_00-X000000000000000")
                .content_type(content_type)
                .sfo(sfo)
                .build();
            let info = read_info(&mut Cursor::new(&pkg)).unwrap();
            assert_eq!(info.kind, expected, "categoria {category}");
        }
    }

    #[test]
    fn kind_without_sfo_uses_header() {
        let pkg = PkgBuilder::new("EP0001-CUSA00001_00-X000000000000000")
            .content_flags(header::FLAG_SUBSEQUENT_PATCH)
            .build();
        let info = read_info(&mut Cursor::new(&pkg)).unwrap();
        assert!(info.sfo.is_none());
        assert_eq!(info.kind, PkgKind::Patch);
        assert_eq!(info.title_id(), Some("CUSA00001"));
    }

    #[test]
    fn encrypted_entries_are_skipped() {
        let pkg = PkgBuilder::new("EP0001-CUSA00001_00-X000000000000000")
            .sfo(game_sfo())
            .encrypt_sfo()
            .build();
        let info = read_info(&mut Cursor::new(&pkg)).unwrap();
        assert!(info.sfo.is_none());
    }

    #[test]
    fn rejects_non_pkg_and_truncated() {
        assert!(matches!(
            read_info(&mut Cursor::new(vec![1u8; 0x1000])),
            Err(Error::NotPkg)
        ));
        assert!(matches!(
            read_info(&mut Cursor::new(vec![0u8; 0x1000])),
            Err(Error::NotDownloaded)
        ));
        let pkg = PkgBuilder::new("EP0001-CUSA00001_00-X000000000000000")
            .sfo(game_sfo())
            .build();
        assert!(matches!(
            read_info(&mut Cursor::new(&pkg[..0x100])),
            Err(Error::Truncated)
        ));
    }

    #[test]
    fn split_names() {
        assert_eq!(
            split_part_index(Path::new("a/UP9000-CUSA02299_00-X-A0108-V0100_1.pkg")),
            Some(("UP9000-CUSA02299_00-X-A0108-V0100".into(), 1))
        );
        assert_eq!(split_part_index(Path::new("jogo_v1.00_[5.05].pkg")), None);
        assert_eq!(
            split_part_index(Path::new("EP1004-CUSA00411_00-GTA.pkg")),
            None
        );
    }

    #[test]
    fn opens_split_pkg() {
        let dir = tempfile::tempdir().unwrap();
        let mut pkg = PkgBuilder::new("UP0001-CUSA12345_00-TESTGAME00000001")
            .sfo(game_sfo())
            .build();
        let real_len = pkg.len();
        pkg.resize(real_len + 1000, 0xAB);
        let total = pkg.len() as u64;
        // marca o tamanho total no cabeçalho e divide em 3 partes
        pkg[0x430..0x438].copy_from_slice(&total.to_be_bytes());
        let (a, rest) = pkg.split_at(real_len + 100);
        let (b, c) = rest.split_at(500);
        for (i, part) in [a, b, c].iter().enumerate() {
            std::fs::write(dir.path().join(format!("JOGO_{i}.pkg")), part).unwrap();
        }
        let file = PkgFile::open(&dir.path().join("JOGO_0.pkg")).unwrap();
        assert!(file.is_split());
        assert_eq!(file.parts.len(), 3);
        assert_eq!(file.total_size(), total);
        assert!(is_secondary_part(&dir.path().join("JOGO_2.pkg")));
        assert!(!is_secondary_part(&dir.path().join("JOGO_0.pkg")));
        assert_eq!(
            parts_on_disk(&dir.path().join("JOGO_0.pkg"), total).unwrap(),
            file.parts
        );

        // Arquivo único menor que o declarado: download incompleto, não PKG dividido.
        std::fs::copy(dir.path().join("JOGO_0.pkg"), dir.path().join("jogo.pkg")).unwrap();
        assert!(matches!(
            PkgFile::open(&dir.path().join("jogo.pkg")),
            Err(Error::Incomplete { .. })
        ));

        std::fs::remove_file(dir.path().join("JOGO_2.pkg")).unwrap();
        assert!(matches!(
            PkgFile::open(&dir.path().join("JOGO_0.pkg")),
            Err(Error::IncompleteSplit { .. })
        ));
    }
}
