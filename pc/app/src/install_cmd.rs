//! `pkg2ps4 install`: instala um PKG no console pela linha de comando (teste ponta a ponta).

use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use pkg2ps4_pkg::{PkgFile, PkgKind, header};
use pkg2ps4_ps4::binloader;
use pkg2ps4_ps4::payload::{InstallRequest, PayloadClient, TaskOp, TaskProgress};
use pkg2ps4_server::files::{FileRegistry, ServedFile};

/// IP desta máquina na rota até o console.
pub fn local_ip_towards(target: IpAddr) -> anyhow::Result<IpAddr> {
    let sock = UdpSocket::bind(("0.0.0.0", 0))?;
    sock.connect((target, 9))?;
    Ok(sock.local_addr()?.ip())
}

/// Garante que o nosso payload (na versão embutida) está rodando no console.
///
/// Procura em todas as portas; se achar a versão certa, usa. Senão, pede para as antigas encerrarem
/// (as que não aceitarem continuam presas na porta delas, e a nova usa a próxima livre) e envia a nova.
pub async fn ensure_payload(ip: IpAddr, force: bool) -> anyhow::Result<PayloadClient> {
    let wanted = binloader::PAYLOAD_VERSION.trim();
    let found = PayloadClient::discover(ip).await;
    if !force {
        if let Some((client, h)) = found.iter().find(|(_, h)| h.version == wanted) {
            println!(
                "payload {} já está rodando em {} (fw {})",
                h.version,
                client.base(),
                h.fw.as_deref().unwrap_or("?")
            );
            return Ok(client.clone());
        }
    }
    for (client, h) in &found {
        match client.shutdown().await {
            Ok(()) => println!("payload {} em {} encerrado", h.version, client.base()),
            Err(e) => println!(
                "aviso: payload {} em {} não aceitou encerrar ({e}); a versão nova usará outra porta",
                h.version,
                client.base()
            ),
        }
    }
    if !found.is_empty() {
        tokio::time::sleep(Duration::from_millis(800)).await;
    }

    binloader::verify_embedded()?;
    let port = binloader::send(
        ip,
        &binloader::BINLOADER_PORTS,
        binloader::PAYLOAD,
        Duration::from_secs(3),
    )
    .await?;
    println!("payload {wanted} enviado pelo BinLoader (porta {port})");
    let start = Instant::now();
    loop {
        let found = PayloadClient::discover(ip).await;
        if let Some((client, h)) = found.into_iter().find(|(_, h)| h.version == wanted) {
            println!(
                "payload {} respondendo em {} (fw {})",
                h.version,
                client.base(),
                h.fw.as_deref().unwrap_or("?")
            );
            return Ok(client);
        }
        if start.elapsed() > Duration::from_secs(15) {
            bail!(
                "payload enviado, mas não respondeu em 15 s (veja o log: curl ftp://{ip}:2121/data/pkg2ps4-payload.log)"
            );
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

fn package_type(file: &PkgFile) -> (&'static str, bool) {
    let h = &file.info.header;
    let is_patch = file.info.kind == PkgKind::Patch || h.has_patch_flags();
    let t = match h.content_type {
        header::CONTENT_TYPE_AC => "PS4AC",
        header::CONTENT_TYPE_AL => "PS4AL",
        header::CONTENT_TYPE_DP => "PS4DP",
        _ => "PS4GD",
    };
    (t, is_patch)
}

pub async fn run(ip: IpAddr, path: &Path, port: u16, no_icon: bool) -> anyhow::Result<()> {
    let file = PkgFile::open(path).context("falha ao ler o PKG")?;
    if file.is_split() {
        bail!("PKG dividido ainda não é suportado pela linha de comando");
    }
    let info = &file.info;
    let title = info
        .title(None)
        .unwrap_or("?")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let (ptype, is_patch) = package_type(&file);
    println!(
        "{title} — {} {} ({}, {:.2} GB)",
        info.kind.label(),
        info.version().unwrap_or("?"),
        info.content_id(),
        file.total_size() as f64 / 1e9
    );

    let client = ensure_payload(ip, false).await?;

    // Servidor de arquivos na rede local.
    let pc_ip = local_ip_towards(ip)?;
    let registry = FileRegistry::new();
    let served = registry.register(
        file.parts[0].path.clone(),
        file.total_size(),
        &format!("{}.pkg", info.content_id()),
    );
    let listener = tokio::net::TcpListener::bind(SocketAddr::new("0.0.0.0".parse()?, port))
        .await
        .with_context(|| format!("porta {port} ocupada no PC"))?;
    let app = pkg2ps4_server::files::router(registry.clone());
    tokio::spawn(async move { axum::serve(listener, app).await });
    let url = format!("http://{pc_ip}:{port}{}", served.url_path());
    println!("servindo em {url}");

    let icon = match (&info.icon, no_icon) {
        (Some(png), false) => match client.upload_icon(info.content_id(), png.clone()).await {
            Ok(p) => Some(p),
            Err(e) => {
                println!("aviso: ícone não enviado ({e})");
                None
            }
        },
        _ => None,
    };

    let req = InstallRequest {
        url,
        content_id: info.content_id().to_owned(),
        title: title.clone(),
        package_type: ptype.to_owned(),
        is_patch,
        size: file.total_size(),
        icon,
    };
    let task_id = client
        .install(&req)
        .await
        .context("o console recusou a instalação")?;
    println!(
        "tarefa {task_id} registrada ({ptype}, patch={is_patch}); acompanhando (Ctrl+C para sair)..."
    );

    monitor(&client, task_id, &served, file.total_size()).await
}

async fn monitor(
    client: &PayloadClient,
    task_id: i32,
    served: &ServedFile,
    size: u64,
) -> anyhow::Result<()> {
    let start = Instant::now();
    let mut last: Option<TaskProgress> = None;
    let mut last_sent = 0u64;
    let mut last_t = Instant::now();
    let mut done_since: Option<Instant> = None;
    loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let pc = served.stats();
        let now = Instant::now();
        let speed =
            (pc.bytes_sent - last_sent) as f64 / now.duration_since(last_t).as_secs_f64() / 1e6;
        last_sent = pc.bytes_sent;
        last_t = now;
        let pc_pct = pc.distinct_bytes as f64 * 100.0 / size.max(1) as f64;

        match client.progress(task_id).await {
            Ok(p) => {
                let console_pct = if p.length_total > 0 {
                    p.transferred_total as f64 * 100.0 / p.length_total as f64
                } else {
                    0.0
                };
                println!(
                    "[{:>5.0}s] console {:>6.2}% ({}/{} MB, resta {}s, prep {}%, cópia {}%, bits 0x{:X}, erro 0x{:08X}) | PC {:>6.2}% {:>6.1} MB/s, {} conexões",
                    start.elapsed().as_secs_f64(),
                    console_pct,
                    p.transferred_total / 1_000_000,
                    p.length_total / 1_000_000,
                    p.rest_sec_total,
                    p.preparing_percent,
                    p.local_copy_percent,
                    p.bits,
                    p.error_code,
                    pc_pct,
                    speed,
                    pc.active,
                );
                if p.error_code != 0 {
                    println!(
                        "erro na tarefa: 0x{:08X} — {}",
                        p.error_code,
                        pkg2ps4_ps4::errors::describe_console_error(p.error_code)
                    );
                    let _ = client.task_op(task_id, TaskOp::Unregister).await;
                    bail!("instalação falhou");
                }
                let finished = p.length_total > 0 && p.transferred_total >= p.length_total;
                if finished && pc.active == 0 {
                    let since = *done_since.get_or_insert(now);
                    if now.duration_since(since) > Duration::from_secs(15) {
                        println!(
                            "transferência concluída segundo o console ({:.0} s)",
                            start.elapsed().as_secs_f64()
                        );
                        return Ok(());
                    }
                } else {
                    done_since = None;
                }
                last = Some(p);
            }
            Err(e) => {
                println!(
                    "[{:>5.0}s] console sem resposta ({e}) | PC {:>6.2}% {:>6.1} MB/s",
                    start.elapsed().as_secs_f64(),
                    pc_pct,
                    speed
                );
                if let Some(code) = e.console_code() {
                    if code == 0x8099_0019 && last.is_some() {
                        println!("a tarefa sumiu do console (concluída e removida?)");
                        return Ok(());
                    }
                }
            }
        }
    }
}
