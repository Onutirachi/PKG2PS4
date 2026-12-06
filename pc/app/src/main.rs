//! PKG2PS4: envia PKGs do PC para o PS4 e instala pela rede.

use std::path::PathBuf;

use anyhow::Context;
use clap::{Parser, Subcommand};
use pkg2ps4_pkg::{PkgFile, SfoValue};

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Mostra os metadados de um ou mais PKGs.
    Inspect {
        /// Arquivos .pkg (para PKG dividido, a parte _0).
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Mostra todas as chaves do PARAM.SFO.
        #[arg(long)]
        sfo: bool,
        /// Saída em JSON (uma linha por arquivo).
        #[arg(long)]
        json: bool,
        /// Salva o icon0.png de cada PKG nesta pasta (nome: CONTENT_ID.png).
        #[arg(long, value_name = "PASTA")]
        icons: Option<PathBuf>,
    },
}

fn main() -> anyhow::Result<()> {
    match Cli::parse().command {
        Command::Inspect {
            files,
            sfo,
            json,
            icons,
        } => {
            let mut failed = false;
            for path in &files {
                if let Err(err) = inspect(path, sfo, json, icons.as_deref()) {
                    eprintln!("{}: {err:#}", path.display());
                    failed = true;
                }
            }
            if failed {
                std::process::exit(1);
            }
            Ok(())
        }
    }
}

fn inspect(
    path: &std::path::Path,
    show_sfo: bool,
    json: bool,
    icons: Option<&std::path::Path>,
) -> anyhow::Result<()> {
    let file = PkgFile::open(path).context("falha ao ler o PKG")?;
    let info = &file.info;

    if let (Some(dir), Some(icon)) = (icons, &info.icon) {
        std::fs::create_dir_all(dir)?;
        std::fs::write(dir.join(format!("{}.png", info.content_id())), icon)?;
    }

    if json {
        let sfo: serde_json::Map<String, serde_json::Value> = info
            .sfo
            .iter()
            .flat_map(|s| s.entries())
            .map(|(k, v)| {
                let v = match v {
                    SfoValue::Text(t) => serde_json::Value::from(t.as_str()),
                    SfoValue::Int(n) => serde_json::Value::from(*n),
                };
                (k.to_owned(), v)
            })
            .collect();
        let out = serde_json::json!({
            "path": path,
            "kind": format!("{:?}", info.kind),
            "content_id": info.content_id(),
            "title_id": info.title_id(),
            "title": info.title(None),
            "version": info.version(),
            "category": info.category(),
            "required_firmware": info.required_firmware(),
            "content_type": info.header.content_type,
            "content_flags": info.header.content_flags,
            "package_size": info.header.package_size,
            "parts": file.parts.len(),
            "icon_bytes": info.icon.as_ref().map(Vec::len),
            "sfo": sfo,
        });
        println!("{out}");
        return Ok(());
    }

    println!("{}", path.display());
    println!("  Título:      {}", info.title(None).unwrap_or("?"));
    println!(
        "  Tipo:        {} (categoria {})",
        info.kind.label(),
        info.category().unwrap_or("?")
    );
    println!("  Content ID:  {}", info.content_id());
    println!("  Title ID:    {}", info.title_id().unwrap_or("?"));
    println!("  Versão:      {}", info.version().unwrap_or("?"));
    println!(
        "  Firmware:    {}",
        info.required_firmware().as_deref().unwrap_or("?")
    );
    println!(
        "  Tamanho:     {:.2} GB{}",
        file.total_size() as f64 / 1e9,
        if file.is_split() {
            format!(" em {} partes", file.parts.len())
        } else {
            String::new()
        }
    );
    println!(
        "  Cabeçalho:   tipo 0x{:02X}, flags 0x{:08X}, drm 0x{:X}",
        info.header.content_type, info.header.content_flags, info.header.drm_type
    );
    println!(
        "  Ícone:       {}",
        info.icon
            .as_ref()
            .map_or("não".to_owned(), |i| format!("{} KB", i.len() / 1024))
    );
    if show_sfo {
        for (k, v) in info.sfo.iter().flat_map(|s| s.entries()) {
            match v {
                SfoValue::Text(t) => println!("    {k} = {t:?}"),
                SfoValue::Int(n) => println!("    {k} = 0x{n:08X}"),
            }
        }
    }
    Ok(())
}
