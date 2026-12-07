//! Cabeçalho e tabela de entradas do PKG (big-endian).

use std::io::{Read, Seek, SeekFrom};

use crate::Error;

pub const MAGIC: [u8; 4] = [0x7F, b'C', b'N', b'T'];
/// Bytes do cabeçalho que lemos (os campos usados ficam todos antes de 0x440).
pub const HEADER_READ_LEN: usize = 0x440;
pub const ENTRY_LEN: usize = 0x20;
/// Limite de sanidade para a tabela de entradas.
pub const MAX_ENTRIES: u32 = 10_000;

pub const CONTENT_TYPE_GD: u32 = 0x1A;
pub const CONTENT_TYPE_AC: u32 = 0x1B;
pub const CONTENT_TYPE_AL: u32 = 0x1C;
pub const CONTENT_TYPE_DP: u32 = 0x1E;

/// Bits de `content_flags` que indicam patch.
pub const FLAG_FIRST_PATCH: u32 = 0x0010_0000;
pub const FLAG_SUBSEQUENT_PATCH: u32 = 0x4000_0000;
pub const FLAG_CUMULATIVE_PATCH: u32 = 0x2000_0000;

/// IDs de entradas que usamos.
pub const ENTRY_PARAM_SFO: u32 = 0x1000;
pub const ENTRY_PIC1: u32 = 0x1006;
pub const ENTRY_ICON0: u32 = 0x1200;
pub const ENTRY_PIC0: u32 = 0x1220;

/// Campos do cabeçalho que interessam.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PkgHeader {
    pub entry_count: u32,
    pub entry_table_offset: u32,
    pub content_id: String,
    pub drm_type: u32,
    pub content_type: u32,
    pub content_flags: u32,
    pub package_size: u64,
}

impl PkgHeader {
    pub fn parse(buf: &[u8]) -> Result<Self, Error> {
        if buf.len() < HEADER_READ_LEN {
            return Err(Error::Truncated);
        }
        if buf[..4] != MAGIC {
            // Arquivo pré-alocado por um download que ainda não chegou ao começo.
            if buf.iter().all(|&b| b == 0) {
                return Err(Error::NotDownloaded);
            }
            return Err(Error::NotPkg);
        }
        let content_id_raw = &buf[0x40..0x40 + 0x24];
        let content_id_len = content_id_raw
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(content_id_raw.len());
        let content_id = String::from_utf8_lossy(&content_id_raw[..content_id_len]).into_owned();

        let header = Self {
            entry_count: be_u32(buf, 0x10),
            entry_table_offset: be_u32(buf, 0x18),
            content_id,
            drm_type: be_u32(buf, 0x70),
            content_type: be_u32(buf, 0x74),
            content_flags: be_u32(buf, 0x78),
            package_size: be_u64(buf, 0x430),
        };
        if header.entry_count > MAX_ENTRIES {
            return Err(Error::InvalidPkg((
                "quantidade de entradas absurda",
                "absurd number of entries",
            )));
        }
        Ok(header)
    }

    /// TITLE_ID tirado do CONTENT_ID (`UP0001-CUSA09311_00-...` → `CUSA09311`).
    pub fn title_id(&self) -> Option<&str> {
        self.content_id.get(7..16).filter(|s| s.is_ascii())
    }

    pub fn has_patch_flags(&self) -> bool {
        self.content_flags & (FLAG_FIRST_PATCH | FLAG_SUBSEQUENT_PATCH | FLAG_CUMULATIVE_PATCH) != 0
    }
}

/// Uma entrada da tabela (arquivo de metadados dentro do PKG).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    pub id: u32,
    pub flags1: u32,
    pub flags2: u32,
    pub offset: u32,
    pub size: u32,
}

impl Entry {
    pub fn is_encrypted(&self) -> bool {
        self.flags1 & 0x8000_0000 != 0
    }
}

/// Lê o cabeçalho.
pub fn read_header<R: Read + Seek>(r: &mut R) -> Result<PkgHeader, Error> {
    let mut buf = vec![0u8; HEADER_READ_LEN];
    r.seek(SeekFrom::Start(0))?;
    read_exact_or_truncated(r, &mut buf)?;
    PkgHeader::parse(&buf)
}

/// Lê a tabela de entradas.
pub fn read_entries<R: Read + Seek>(r: &mut R, header: &PkgHeader) -> Result<Vec<Entry>, Error> {
    let len = header.entry_count as usize * ENTRY_LEN;
    let mut buf = vec![0u8; len];
    r.seek(SeekFrom::Start(u64::from(header.entry_table_offset)))?;
    read_exact_or_truncated(r, &mut buf)?;
    Ok(buf
        .chunks_exact(ENTRY_LEN)
        .map(|e| Entry {
            id: be_u32(e, 0x00),
            flags1: be_u32(e, 0x08),
            flags2: be_u32(e, 0x0C),
            offset: be_u32(e, 0x10),
            size: be_u32(e, 0x14),
        })
        .collect())
}

/// Lê o conteúdo de uma entrada, com limite de tamanho.
pub fn read_entry<R: Read + Seek>(
    r: &mut R,
    entry: &Entry,
    max_len: u32,
) -> Result<Vec<u8>, Error> {
    if entry.is_encrypted() {
        return Err(Error::Encrypted(entry.id));
    }
    if entry.size > max_len {
        return Err(Error::InvalidPkg((
            "entrada maior que o esperado",
            "entry larger than expected",
        )));
    }
    let mut buf = vec![0u8; entry.size as usize];
    r.seek(SeekFrom::Start(u64::from(entry.offset)))?;
    read_exact_or_truncated(r, &mut buf)?;
    Ok(buf)
}

fn read_exact_or_truncated<R: Read>(r: &mut R, buf: &mut [u8]) -> Result<(), Error> {
    r.read_exact(buf).map_err(|e| match e.kind() {
        std::io::ErrorKind::UnexpectedEof => Error::Truncated,
        _ => Error::Io(e),
    })
}

fn be_u32(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn be_u64(b: &[u8], at: usize) -> u64 {
    let mut v = [0u8; 8];
    v.copy_from_slice(&b[at..at + 8]);
    u64::from_be_bytes(v)
}
