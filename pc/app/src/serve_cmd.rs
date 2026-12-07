//! `pkg2ps4 serve`: servidor completo (fila, API, arquivos para o console).

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Context;
use pkg2ps4_ps4::ftp::FTP_PORT;
use pkg2ps4_server::files::FileRegistry;
use pkg2ps4_server::installed::{FtpSource, Installed, ScanConfig, run_scanner};
use pkg2ps4_server::jobs::Queue;
use pkg2ps4_server::library::{Library, run_library};
use pkg2ps4_server::worker::{Ps4Console, Worker, WorkerConfig};

/// Pasta padrão dos dados (fila, cache): `%APPDATA%\pkg2ps4` no Windows, `~/.local/share/pkg2ps4` no Linux.
pub fn default_data_dir() -> PathBuf {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
    };
    base.map_or_else(|| PathBuf::from("data"), |b| b.join("pkg2ps4"))
}

pub async fn run(
    ip: IpAddr,
    data_dir: PathBuf,
    ui_port: u16,
    file_port: u16,
) -> anyhow::Result<()> {
    std::fs::create_dir_all(&data_dir)
        .with_context(|| format!("não foi possível criar {}", data_dir.display()))?;
    let queue = Arc::new(
        Queue::open(&data_dir.join("queue.json")).context("não foi possível abrir a fila")?,
    );
    let installed = Arc::new(Installed::open(
        &data_dir.join("installed.json"),
        &data_dir.join("installed-icons"),
    ));
    let library = Arc::new(Library::open(
        &data_dir.join("library.json"),
        &data_dir.join("library-icons"),
    ));
    let files = FileRegistry::new();

    // Arquivos para o console: precisa escutar na rede local.
    let file_listener =
        tokio::net::TcpListener::bind(SocketAddr::new(Ipv4Addr::UNSPECIFIED.into(), file_port))
            .await
            .with_context(|| format!("porta {file_port} ocupada no PC"))?;
    // Interface e API: só neste PC.
    let ui_listener =
        tokio::net::TcpListener::bind(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), ui_port))
            .await
            .with_context(|| format!("porta {ui_port} ocupada no PC"))?;

    let worker = Worker::new(
        queue.clone(),
        Arc::new(Ps4Console::new(ip)),
        files.clone(),
        WorkerConfig {
            file_port,
            ..WorkerConfig::default()
        },
    );
    tokio::spawn(worker.run());
    tokio::spawn(run_scanner(
        installed.clone(),
        queue.clone(),
        FtpSource {
            addr: SocketAddr::new(ip, FTP_PORT),
        },
        ScanConfig::default(),
    ));
    tokio::spawn(run_library(library.clone()));
    let file_app = pkg2ps4_server::files::router(files);
    tokio::spawn(async move { axum::serve(file_listener, file_app).await });

    println!(
        "PKG2PS4: interface em http://127.0.0.1:{ui_port} · arquivos na porta {file_port} · console {ip} · dados em {}",
        data_dir.display()
    );
    let app = pkg2ps4_server::api::router(queue.clone(), installed, library);
    // Sem desligamento "gracioso": páginas abertas mantêm o SSE para sempre. O estado já está no disco;
    // só grava o progresso pendente.
    tokio::select! {
        r = axum::serve(ui_listener, app) => r?,
        _ = tokio::signal::ctrl_c() => println!("encerrando"),
    }
    queue.save();
    Ok(())
}
