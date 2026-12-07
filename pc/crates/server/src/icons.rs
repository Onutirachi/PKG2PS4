//! Pasta de ícones em cache (biblioteca e instalado): um arquivo `<hash>.png` por conteúdo, nomeado
//! pelos primeiros 16 bytes do SHA-256. Ícones iguais viram um arquivo só, e o nome pode ficar em
//! cache no navegador para sempre.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

pub(crate) fn short_hash(data: &[u8]) -> String {
    hex::encode(&Sha256::digest(data)[..16])
}

fn is_icon_name(name: &str) -> bool {
    name.len() == 32 && name.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Grava o PNG (se ainda não existe) e devolve o nome.
pub(crate) fn store(dir: &Path, png: &[u8]) -> std::io::Result<String> {
    let name = short_hash(png);
    let path = dir.join(format!("{name}.png"));
    if !path.is_file() {
        std::fs::create_dir_all(dir)?;
        let tmp = dir.join(format!("{name}.tmp"));
        std::fs::write(&tmp, png)?;
        std::fs::rename(&tmp, &path)?;
    }
    Ok(name)
}

/// Caminho do ícone pelo nome publicado (com ou sem `.png`), se existe.
pub(crate) fn find(dir: &Path, name: &str) -> Option<PathBuf> {
    let name = name.strip_suffix(".png").unwrap_or(name);
    if !is_icon_name(name) {
        return None;
    }
    let path = dir.join(format!("{name}.png"));
    path.is_file().then_some(path)
}

/// Apaga os ícones da pasta que não estão em `used`.
pub(crate) fn remove_unused(dir: &Path, used: &HashSet<&str>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if path.extension().is_some_and(|e| e == "png")
            && is_icon_name(stem)
            && !used.contains(stem)
        {
            let _ = std::fs::remove_file(&path);
        }
    }
}
