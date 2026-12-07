//! PARAM.SFO: tabela de chave/valor com os metadados do título.
//!
//! Formato (little-endian, exceto o magic):
//! - cabeçalho de 0x14 bytes: magic `\0PSF`, versão, início da tabela de chaves, início da tabela de
//!   dados, quantidade de entradas;
//! - índice com 0x10 bytes por entrada: deslocamento da chave (u16), formato (u16), tamanho usado (u32),
//!   tamanho máximo (u32), deslocamento do dado (u32).

use std::collections::BTreeMap;

use crate::Error;

const MAGIC: [u8; 4] = *b"\0PSF";
const HEADER_LEN: usize = 0x14;
const INDEX_ENTRY_LEN: usize = 0x10;

/// Texto UTF-8 sem terminador.
pub const FMT_UTF8_SPECIAL: u16 = 0x0004;
/// Texto UTF-8 terminado em NUL.
pub const FMT_UTF8: u16 = 0x0204;
/// Inteiro de 32 bits little-endian.
pub const FMT_INT32: u16 = 0x0404;

/// Valor de uma entrada do PARAM.SFO.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SfoValue {
    Text(String),
    Int(u32),
}

/// PARAM.SFO lido.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParamSfo {
    entries: BTreeMap<String, SfoValue>,
}

impl ParamSfo {
    /// Lê um PARAM.SFO a partir dos bytes. Entradas com formato desconhecido são ignoradas.
    pub fn parse(data: &[u8]) -> Result<Self, Error> {
        if data.len() < HEADER_LEN || data[..4] != MAGIC {
            return Err(Error::InvalidSfo((
                "assinatura \\0PSF ausente",
                "missing \\0PSF signature",
            )));
        }
        let key_table = le_u32(data, 0x08)? as usize;
        let data_table = le_u32(data, 0x0C)? as usize;
        let count = le_u32(data, 0x10)? as usize;
        let index_end = count
            .checked_mul(INDEX_ENTRY_LEN)
            .and_then(|n| n.checked_add(HEADER_LEN))
            .ok_or(Error::InvalidSfo((
                "quantidade de entradas inválida",
                "invalid number of entries",
            )))?;
        if index_end > data.len() || key_table > data.len() || data_table > data.len() {
            return Err(Error::InvalidSfo((
                "tabelas fora do arquivo",
                "tables outside the file",
            )));
        }

        let mut entries = BTreeMap::new();
        for i in 0..count {
            let at = HEADER_LEN + i * INDEX_ENTRY_LEN;
            let key_off = le_u16(data, at)? as usize;
            let fmt = le_u16(data, at + 2)?;
            let len = le_u32(data, at + 4)? as usize;
            let data_off = le_u32(data, at + 12)? as usize;

            let key_start = key_table
                .checked_add(key_off)
                .filter(|&s| s < data.len())
                .ok_or(Error::InvalidSfo((
                    "chave fora do arquivo",
                    "key outside the file",
                )))?;
            let key_len =
                data[key_start..]
                    .iter()
                    .position(|&b| b == 0)
                    .ok_or(Error::InvalidSfo((
                        "chave sem terminador",
                        "unterminated key",
                    )))?;
            let key = String::from_utf8_lossy(&data[key_start..key_start + key_len]).into_owned();

            let value_start = data_table.checked_add(data_off).ok_or(Error::InvalidSfo((
                "dado fora do arquivo",
                "data outside the file",
            )))?;
            let value_end = value_start
                .checked_add(len)
                .filter(|&e| e <= data.len())
                .ok_or(Error::InvalidSfo((
                    "dado fora do arquivo",
                    "data outside the file",
                )))?;
            let raw = &data[value_start..value_end];

            let value =
                match fmt {
                    FMT_UTF8 | FMT_UTF8_SPECIAL => {
                        let text = raw.split(|&b| b == 0).next().unwrap_or_default();
                        SfoValue::Text(String::from_utf8_lossy(text).trim().to_owned())
                    }
                    FMT_INT32 => {
                        let bytes: [u8; 4] = raw.get(..4).and_then(|b| b.try_into().ok()).ok_or(
                            Error::InvalidSfo(("inteiro curto demais", "integer too short")),
                        )?;
                        SfoValue::Int(u32::from_le_bytes(bytes))
                    }
                    _ => continue,
                };
            entries.insert(key, value);
        }
        Ok(Self { entries })
    }

    /// Valor bruto de uma chave.
    pub fn get(&self, key: &str) -> Option<&SfoValue> {
        self.entries.get(key)
    }

    /// Texto de uma chave (vazio conta como ausente).
    pub fn text(&self, key: &str) -> Option<&str> {
        match self.entries.get(key) {
            Some(SfoValue::Text(s)) if !s.is_empty() => Some(s),
            _ => None,
        }
    }

    /// Inteiro de uma chave.
    pub fn int(&self, key: &str) -> Option<u32> {
        match self.entries.get(key) {
            Some(SfoValue::Int(n)) => Some(*n),
            _ => None,
        }
    }

    /// Título: prefere a versão localizada pedida (ex.: `TITLE_18`), depois `TITLE`.
    pub fn title(&self, language: Option<u8>) -> Option<&str> {
        language
            .and_then(|lang| self.text(&format!("TITLE_{lang:02}")))
            .or_else(|| self.text("TITLE"))
    }

    /// Todas as entradas, em ordem de chave.
    pub fn entries(&self) -> impl Iterator<Item = (&str, &SfoValue)> {
        self.entries.iter().map(|(k, v)| (k.as_str(), v))
    }
}

fn le_u16(data: &[u8], at: usize) -> Result<u16, Error> {
    data.get(at..at + 2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .ok_or(Error::InvalidSfo(("arquivo truncado", "truncated file")))
}

fn le_u32(data: &[u8], at: usize) -> Result<u32, Error> {
    data.get(at..at + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or(Error::InvalidSfo(("arquivo truncado", "truncated file")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::SfoBuilder;

    #[test]
    fn reads_text_and_int() {
        let data = SfoBuilder::new()
            .text("TITLE", "Jogo de Teste")
            .text("TITLE_ID", "CUSA12345")
            .int("SYSTEM_VER", 0x0505_0000)
            .special("APP_VER", "01.05")
            .build();
        let sfo = ParamSfo::parse(&data).unwrap();
        assert_eq!(sfo.text("TITLE"), Some("Jogo de Teste"));
        assert_eq!(sfo.text("TITLE_ID"), Some("CUSA12345"));
        assert_eq!(sfo.text("APP_VER"), Some("01.05"));
        assert_eq!(sfo.int("SYSTEM_VER"), Some(0x0505_0000));
        assert_eq!(sfo.int("TITLE"), None);
    }

    #[test]
    fn localized_title_falls_back() {
        let data = SfoBuilder::new()
            .text("TITLE", "Game")
            .text("TITLE_18", "Jogo")
            .build();
        let sfo = ParamSfo::parse(&data).unwrap();
        assert_eq!(sfo.title(Some(18)), Some("Jogo"));
        assert_eq!(sfo.title(Some(1)), Some("Game"));
        assert_eq!(sfo.title(None), Some("Game"));
    }

    #[test]
    fn utf8_title() {
        let data = SfoBuilder::new().text("TITLE", "ドラゴン · Ação").build();
        let sfo = ParamSfo::parse(&data).unwrap();
        assert_eq!(sfo.text("TITLE"), Some("ドラゴン · Ação"));
    }

    #[test]
    fn rejects_garbage() {
        assert!(ParamSfo::parse(b"").is_err());
        assert!(ParamSfo::parse(b"not an sfo file at all").is_err());
        let mut data = SfoBuilder::new().text("TITLE", "x").build();
        data.truncate(0x18);
        assert!(ParamSfo::parse(&data).is_err());
    }

    #[test]
    fn rejects_out_of_range_offsets() {
        let mut data = SfoBuilder::new().text("TITLE", "x").build();
        // deslocamento do dado da primeira entrada apontando para longe
        data[0x14 + 12..0x14 + 16].copy_from_slice(&0xFFFF_0000u32.to_le_bytes());
        assert!(ParamSfo::parse(&data).is_err());
    }
}
