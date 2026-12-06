//! Geradores de PARAM.SFO e PKG sintéticos para testes (deste e de outros crates).

use crate::header::{CONTENT_TYPE_GD, ENTRY_ICON0, ENTRY_PARAM_SFO, MAGIC};
use crate::sfo::{FMT_INT32, FMT_UTF8, FMT_UTF8_SPECIAL};

/// Monta um PARAM.SFO.
#[derive(Default)]
pub struct SfoBuilder {
    entries: Vec<(String, u16, Vec<u8>)>,
}

impl SfoBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn text(mut self, key: &str, value: &str) -> Self {
        let mut data = value.as_bytes().to_vec();
        data.push(0);
        self.entries.push((key.into(), FMT_UTF8, data));
        self
    }

    pub fn special(mut self, key: &str, value: &str) -> Self {
        self.entries
            .push((key.into(), FMT_UTF8_SPECIAL, value.as_bytes().to_vec()));
        self
    }

    pub fn int(mut self, key: &str, value: u32) -> Self {
        self.entries
            .push((key.into(), FMT_INT32, value.to_le_bytes().to_vec()));
        self
    }

    pub fn build(mut self) -> Vec<u8> {
        self.entries.sort_by(|a, b| a.0.cmp(&b.0));
        let count = self.entries.len();
        let mut keys = Vec::new();
        let mut data = Vec::new();
        let mut index = Vec::new();
        for (key, fmt, value) in &self.entries {
            let max_len = value.len().next_multiple_of(4);
            index.extend_from_slice(&(keys.len() as u16).to_le_bytes());
            index.extend_from_slice(&fmt.to_le_bytes());
            index.extend_from_slice(&(value.len() as u32).to_le_bytes());
            index.extend_from_slice(&(max_len as u32).to_le_bytes());
            index.extend_from_slice(&(data.len() as u32).to_le_bytes());
            keys.extend_from_slice(key.as_bytes());
            keys.push(0);
            data.extend_from_slice(value);
            data.resize(data.len() + (max_len - value.len()), 0);
        }
        keys.resize(keys.len().next_multiple_of(4), 0);
        let key_table = 0x14 + count * 0x10;
        let data_table = key_table + keys.len();

        let mut out = Vec::new();
        out.extend_from_slice(b"\0PSF");
        out.extend_from_slice(&0x0101u32.to_le_bytes());
        out.extend_from_slice(&(key_table as u32).to_le_bytes());
        out.extend_from_slice(&(data_table as u32).to_le_bytes());
        out.extend_from_slice(&(count as u32).to_le_bytes());
        out.extend_from_slice(&index);
        out.extend_from_slice(&keys);
        out.extend_from_slice(&data);
        out
    }
}

/// Monta um PKG mínimo: cabeçalho, tabela de entradas, PARAM.SFO e ícone.
pub struct PkgBuilder {
    content_id: String,
    content_type: u32,
    content_flags: u32,
    sfo: Option<Vec<u8>>,
    icon: Option<Vec<u8>>,
    encrypt_sfo: bool,
    body: usize,
}

impl PkgBuilder {
    pub fn new(content_id: &str) -> Self {
        Self {
            content_id: content_id.into(),
            content_type: CONTENT_TYPE_GD,
            content_flags: 0,
            sfo: None,
            icon: None,
            encrypt_sfo: false,
            body: 0,
        }
    }

    pub fn content_type(mut self, value: u32) -> Self {
        self.content_type = value;
        self
    }

    pub fn content_flags(mut self, value: u32) -> Self {
        self.content_flags = value;
        self
    }

    pub fn sfo(mut self, data: Vec<u8>) -> Self {
        self.sfo = Some(data);
        self
    }

    pub fn icon(mut self, data: Vec<u8>) -> Self {
        self.icon = Some(data);
        self
    }

    pub fn encrypt_sfo(mut self) -> Self {
        self.encrypt_sfo = true;
        self
    }

    /// Bytes extras depois dos metadados (simula o conteúdo do jogo).
    pub fn body(mut self, len: usize) -> Self {
        self.body = len;
        self
    }

    pub fn build(self) -> Vec<u8> {
        const TABLE_OFFSET: usize = 0x2000;
        let mut files: Vec<(u32, u32, Vec<u8>)> = Vec::new();
        if let Some(sfo) = self.sfo {
            let flags1 = if self.encrypt_sfo { 0x8000_0000 } else { 0 };
            files.push((ENTRY_PARAM_SFO, flags1, sfo));
        }
        if let Some(icon) = self.icon {
            files.push((ENTRY_ICON0, 0, icon));
        }
        let mut out = vec![0u8; TABLE_OFFSET + files.len() * 0x20];
        out[..4].copy_from_slice(&MAGIC);
        out[0x10..0x14].copy_from_slice(&(files.len() as u32).to_be_bytes());
        out[0x18..0x1C].copy_from_slice(&(TABLE_OFFSET as u32).to_be_bytes());
        let cid = self.content_id.as_bytes();
        out[0x40..0x40 + cid.len().min(0x24)].copy_from_slice(&cid[..cid.len().min(0x24)]);
        out[0x70..0x74].copy_from_slice(&0xFu32.to_be_bytes());
        out[0x74..0x78].copy_from_slice(&self.content_type.to_be_bytes());
        out[0x78..0x7C].copy_from_slice(&self.content_flags.to_be_bytes());

        for (i, (id, flags1, data)) in files.iter().enumerate() {
            let offset = out.len().next_multiple_of(16);
            out.resize(offset, 0);
            out.extend_from_slice(data);
            let e = TABLE_OFFSET + i * 0x20;
            out[e..e + 4].copy_from_slice(&id.to_be_bytes());
            out[e + 8..e + 12].copy_from_slice(&flags1.to_be_bytes());
            out[e + 0x10..e + 0x14].copy_from_slice(&(offset as u32).to_be_bytes());
            out[e + 0x14..e + 0x18].copy_from_slice(&(data.len() as u32).to_be_bytes());
        }
        out.resize(out.len() + self.body, 0);
        let total = out.len() as u64;
        out[0x430..0x438].copy_from_slice(&total.to_be_bytes());
        out
    }
}
