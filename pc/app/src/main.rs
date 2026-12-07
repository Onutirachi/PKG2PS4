//! PKG2PS4: envia PKGs do PC para o PS4 e instala pela rede.

mod install_cmd;
mod serve_cmd;

use std::net::IpAddr;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::Context;
use clap::{Parser, Subcommand};
use pkg2ps4_pkg::{PkgFile, SfoValue};
use pkg2ps4_ps4::binloader;
use pkg2ps4_ps4::payload::PayloadClient;

#[derive(Parser)]
#[command(
    version,
    about,
    after_help = "Sem comando, roda o `serve` e abre a interface no navegador."
)]
struct Cli {
    /// Sem subcomando, roda o `serve` com as opções padrão (duplo clique no executável).
    #[command(subcommand)]
    command: Option<Command>,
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
    /// Instala um PKG no console (linha de comando, para testes).
    Install {
        /// IP do PS4.
        #[arg(long)]
        ip: IpAddr,
        /// Arquivo .pkg.
        file: PathBuf,
        /// Porta do servidor de arquivos no PC.
        #[arg(long, default_value_t = 12860)]
        port: u16,
        /// Não envia o ícone ao console.
        #[arg(long)]
        no_icon: bool,
    },
    /// Servidor completo: fila de instalação, API e arquivos para o console.
    Serve {
        /// IP do PS4 (fica salvo nas configurações; sem ele, usa o salvo ou o informado na interface).
        #[arg(long)]
        ip: Option<IpAddr>,
        /// Pasta dos dados (fila, cache). Padrão: pasta de dados do usuário.
        #[arg(long, value_name = "PASTA")]
        data: Option<PathBuf>,
        /// Porta da interface/API (só neste PC).
        #[arg(long, default_value_t = 12870)]
        ui_port: u16,
        /// Porta do servidor de arquivos (rede local, o console baixa daqui).
        #[arg(long, default_value_t = 12860)]
        file_port: u16,
        /// Não abre o navegador na interface ao iniciar.
        #[arg(long)]
        no_browser: bool,
    },
    /// Varre pastas de PKGs como a biblioteca do servidor e lista o que achou.
    Library {
        /// Pastas a varrer (recursivo).
        #[arg(required = true)]
        folders: Vec<PathBuf>,
        /// Usa (e grava) a biblioteca desta pasta de dados, com o cache; sem isto, nada fica salvo.
        #[arg(long, value_name = "PASTA")]
        data: Option<PathBuf>,
        /// Saída em JSON (estado completo).
        #[arg(long)]
        json: bool,
    },
    /// Lista o que está instalado no console (pelo FTP do GoldHEN).
    Installed {
        /// IP do PS4.
        #[arg(long)]
        ip: IpAddr,
        /// Saída em JSON.
        #[arg(long)]
        json: bool,
    },
    /// Procura consoles PS4 na rede (protocolo de descoberta do PS4, UDP 987).
    Discover {
        /// Saída em JSON.
        #[arg(long)]
        json: bool,
    },
    /// FTP do GoldHEN no console (só leitura, para diagnóstico).
    Ftp {
        /// IP do PS4.
        #[arg(long)]
        ip: IpAddr,
        #[command(subcommand)]
        action: FtpAction,
    },
    /// Payload no console.
    Payload {
        #[command(subcommand)]
        action: PayloadAction,
    },
}

#[derive(Subcommand)]
enum FtpAction {
    /// Lista uma pasta.
    Ls { path: String },
    /// Tamanho de um arquivo.
    Size { path: String },
    /// Lê um pedaço de um arquivo e salva no disco.
    Get {
        path: String,
        /// Arquivo de saída.
        out: PathBuf,
        #[arg(long, default_value_t = 0)]
        offset: u64,
        #[arg(long, default_value_t = 65536)]
        len: usize,
    },
}

#[derive(Subcommand)]
enum PayloadAction {
    /// Envia o payload ao BinLoader do GoldHEN (só se nenhum payload nosso responder) e espera ele subir.
    Send {
        /// IP do PS4.
        #[arg(long)]
        ip: IpAddr,
        /// Encerra os payloads que estão rodando e envia a versão embutida mesmo assim.
        #[arg(long)]
        force: bool,
        /// Envia este arquivo em vez do payload embutido (testes).
        #[arg(long, value_name = "ARQUIVO")]
        file: Option<PathBuf>,
    },
    /// Verifica se o payload está respondendo.
    Health {
        /// IP do PS4.
        #[arg(long)]
        ip: IpAddr,
    },
    /// Mostra versão e hash do payload embutido.
    Info,
    /// Pede para o payload encerrar.
    Stop {
        /// IP do PS4.
        #[arg(long)]
        ip: IpAddr,
    },
    /// Mostra onde ler o log do payload.
    Log {
        /// IP do PS4.
        #[arg(long)]
        ip: IpAddr,
    },
}

fn main() -> anyhow::Result<()> {
    let command = Cli::parse().command.unwrap_or(Command::Serve {
        ip: None,
        data: None,
        ui_port: 12870,
        file_port: 12860,
        no_browser: false,
    });
    let default_log = if matches!(command, Command::Serve { .. }) {
        "info"
    } else {
        "warn"
    };
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| default_log.into()),
        )
        .init();
    match command {
        Command::Payload { action } => tokio::runtime::Runtime::new()?.block_on(payload(action)),
        Command::Discover { json } => tokio::runtime::Runtime::new()?.block_on(discover(json)),
        Command::Ftp { ip, action } => tokio::runtime::Runtime::new()?.block_on(ftp(ip, action)),
        Command::Installed { ip, json } => {
            tokio::runtime::Runtime::new()?.block_on(installed(ip, json))
        }
        Command::Install {
            ip,
            file,
            port,
            no_icon,
        } => tokio::runtime::Runtime::new()?.block_on(install_cmd::run(ip, &file, port, no_icon)),
        Command::Serve {
            ip,
            data,
            ui_port,
            file_port,
            no_browser,
        } => {
            let data = data.unwrap_or_else(serve_cmd::default_data_dir);
            tokio::runtime::Runtime::new()?.block_on(serve_cmd::run(
                ip,
                data,
                ui_port,
                file_port,
                !no_browser,
            ))
        }
        Command::Library {
            folders,
            data,
            json,
        } => library(&folders, data.as_deref(), json),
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

async fn payload(action: PayloadAction) -> anyhow::Result<()> {
    match action {
        PayloadAction::Info => {
            binloader::verify_embedded()?;
            println!(
                "payload {} ({} bytes), hash conferido",
                binloader::PAYLOAD_VERSION.trim(),
                binloader::PAYLOAD.len()
            );
        }
        PayloadAction::Health { ip } => {
            let found = PayloadClient::discover(ip).await;
            if found.is_empty() {
                anyhow::bail!("nenhum payload do PKG2PS4 respondendo em {ip}");
            }
            for (client, h) in found {
                println!("payload {} respondendo em {}", h.version, client.base());
            }
        }
        PayloadAction::Send { ip, force, file } => match file {
            None => {
                install_cmd::ensure_payload(ip, force).await?;
            }
            Some(path) => {
                let bytes = std::fs::read(&path).context("falha ao ler o arquivo do payload")?;
                let port = binloader::send(
                    ip,
                    &binloader::BINLOADER_PORTS,
                    &bytes,
                    Duration::from_secs(3),
                )
                .await?;
                println!("enviado ({} bytes) pela porta {port}", bytes.len());
            }
        },
        PayloadAction::Stop { ip } => {
            for (client, h) in PayloadClient::discover(ip).await {
                match client.shutdown().await {
                    Ok(()) => println!("payload {} em {} encerrado", h.version, client.base()),
                    Err(e) => println!("payload {} em {}: {e}", h.version, client.base()),
                }
            }
        }
        PayloadAction::Log { ip } => {
            let url = format!("ftp://{ip}:2121{}", "/data/pkg2ps4-payload.log");
            println!("(use: curl {url})");
        }
    }
    Ok(())
}

async fn installed(ip: IpAddr, json: bool) -> anyhow::Result<()> {
    use pkg2ps4_ps4::ftp::{FTP_PORT, FtpClient};
    use pkg2ps4_ps4::installed::{InstalledKind, MetaCache, Storage, scan};
    let start = std::time::Instant::now();
    let mut c = FtpClient::connect((ip, FTP_PORT).into())
        .await
        .context("FTP do GoldHEN não respondeu (porta 2121)")?;
    let items = scan(&mut c, &mut MetaCache::new()).await?;
    c.quit().await;
    if json {
        println!("{}", serde_json::to_string_pretty(&items)?);
        return Ok(());
    }
    for i in &items {
        let kind = match i.kind {
            InstalledKind::Game => "jogo",
            InstalledKind::Patch => "update",
            InstalledKind::Dlc => "DLC",
        };
        let place = match i.storage {
            Storage::Internal => "interno",
            Storage::External => "externo",
        };
        println!(
            "{:<6} {:<7} {} {:>6} {:>8.2} GB  {}{}",
            kind,
            place,
            i.title_id,
            i.version.as_deref().unwrap_or("?"),
            i.size as f64 / 1e9,
            i.title
                .as_deref()
                .or(i.content_id.as_deref())
                .unwrap_or("?"),
            i.error
                .as_ref()
                .map(|e| format!("  [erro: {e}]"))
                .unwrap_or_default()
        );
    }
    println!(
        "{} itens em {:.1} s",
        items.len(),
        start.elapsed().as_secs_f64()
    );
    Ok(())
}

async fn ftp(ip: IpAddr, action: FtpAction) -> anyhow::Result<()> {
    use pkg2ps4_ps4::ftp::{FTP_PORT, FtpClient};
    let mut c = FtpClient::connect((ip, FTP_PORT).into()).await?;
    match action {
        FtpAction::Ls { path } => {
            for e in c.list(&path).await? {
                let kind = if e.is_dir { "d" } else { "-" };
                println!("{kind} {:>14} {}", e.size, e.name);
            }
        }
        FtpAction::Size { path } => println!("{}", c.size(&path).await?),
        FtpAction::Get {
            path,
            out,
            offset,
            len,
        } => {
            let data = c.read_range(&path, offset, len).await?;
            std::fs::write(&out, &data)?;
            println!("{} bytes salvos em {}", data.len(), out.display());
        }
    }
    c.quit().await;
    Ok(())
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

fn library(folders: &[PathBuf], data: Option<&std::path::Path>, json: bool) -> anyhow::Result<()> {
    use pkg2ps4_server::library::{Library, LibraryError};
    let lib = match data {
        Some(d) => Library::open(&d.join("library.json"), &d.join("library-icons")),
        None => Library::in_memory(&std::env::temp_dir().join("pkg2ps4-library-icons")),
    };
    for f in folders {
        match lib.add_folder(f) {
            Ok(_) | Err(LibraryError::AlreadyAdded) => {}
            Err(e) => anyhow::bail!("{}: {e}", f.display()),
        }
    }
    let stats = lib.scan_blocking();
    let state = lib.state();
    if json {
        println!("{}", serde_json::to_string_pretty(&state)?);
        return Ok(());
    }
    for item in &state.items {
        let gb = item.size as f64 / 1e9;
        match &item.error {
            Some(e) => println!("ERRO {:>8.2} GB  {}  ({e})", gb, item.path.display()),
            None => println!(
                "{:<12} {:<9} {:<6} {:>8.2} GB  {}{}  {}",
                item.kind.as_deref().unwrap_or("?"),
                item.title_id.as_deref().unwrap_or("?"),
                item.version.as_deref().unwrap_or("-"),
                gb,
                item.title.as_deref().unwrap_or("(sem título)"),
                if item.parts > 1 {
                    format!(" [{} partes]", item.parts)
                } else {
                    String::new()
                },
                if item.icon.is_some() {
                    ""
                } else {
                    "(sem ícone)"
                },
            ),
        }
    }
    for f in &state.folders {
        if let Some(e) = &f.error {
            println!("pasta {}: {e}", f.path.display());
        }
    }
    println!(
        "{} PKGs ({} lidos, {} do cache, {} com erro) em {:.2} s",
        stats.total,
        stats.read,
        stats.cached,
        stats.errors,
        stats.elapsed.as_secs_f64()
    );
    Ok(())
}

async fn discover(json: bool) -> anyhow::Result<()> {
    let found = pkg2ps4_ps4::discovery::discover().await;
    if json {
        println!("{}", serde_json::to_string_pretty(&found)?);
        return Ok(());
    }
    if found.is_empty() {
        println!(
            "nenhum PS4 respondeu (ligado e na mesma rede? com firewall no PC, libere a porta UDP {})",
            pkg2ps4_ps4::discovery::REPLY_PORT
        );
    }
    for f in found {
        let state = if f.standby { "em repouso" } else { "ligado" };
        let fw = f.firmware.as_deref().unwrap_or("?");
        println!(
            "{}  {}  firmware {fw}  {state}  host-id {}",
            f.ip, f.host_name, f.host_id
        );
    }
    Ok(())
}
