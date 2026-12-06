//! Preparação do console: achar o nosso payload, trocar versões antigas e enviar pelo BinLoader.

use std::net::{IpAddr, UdpSocket};
use std::time::{Duration, Instant};

use crate::binloader;
use crate::payload::PayloadClient;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    BinLoader(#[from] binloader::Error),
    #[error(
        "payload enviado, mas não respondeu em 15 s (veja o log: curl ftp://{0}:2121/data/pkg2ps4-payload.log)"
    )]
    NoResponse(IpAddr),
}

/// IP desta máquina na rota até `target` (o que o console deve usar para baixar do PC).
pub fn local_ip_towards(target: IpAddr) -> std::io::Result<IpAddr> {
    let sock = UdpSocket::bind(("0.0.0.0", 0))?;
    sock.connect((target, 9))?;
    Ok(sock.local_addr()?.ip())
}

/// Garante que o nosso payload, na versão embutida, está rodando no console.
///
/// Procura em todas as portas; se achar a versão certa, usa. Senão, pede para as antigas encerrarem
/// (as que não aceitarem continuam presas na porta delas e a nova usa a próxima livre) e envia a nova.
/// `report` recebe mensagens de etapa para mostrar ao usuário.
pub async fn ensure_payload(
    ip: IpAddr,
    force: bool,
    report: &(dyn Fn(String) + Send + Sync),
) -> Result<PayloadClient, Error> {
    let wanted = binloader::PAYLOAD_VERSION.trim();
    let found = PayloadClient::discover(ip).await;
    if !force {
        if let Some((client, _)) = found.iter().find(|(_, h)| h.version == wanted) {
            return Ok(client.clone());
        }
    }
    for (client, h) in &found {
        match client.shutdown().await {
            Ok(()) => report(format!("payload {} encerrado", h.version)),
            Err(e) => report(format!(
                "payload {} não aceitou encerrar ({e}); a versão nova usará outra porta",
                h.version
            )),
        }
    }
    if !found.is_empty() {
        tokio::time::sleep(Duration::from_millis(800)).await;
    }

    binloader::verify_embedded()?;
    report(format!(
        "enviando o payload {wanted} ao BinLoader do GoldHEN"
    ));
    let port = binloader::send(
        ip,
        &binloader::BINLOADER_PORTS,
        binloader::PAYLOAD,
        Duration::from_secs(3),
    )
    .await?;
    report(format!(
        "payload enviado (BinLoader na porta {port}); esperando resposta"
    ));
    let start = Instant::now();
    loop {
        let found = PayloadClient::discover(ip).await;
        if let Some((client, _)) = found.into_iter().find(|(_, h)| h.version == wanted) {
            report(format!("payload {wanted} pronto em {}", client.base()));
            return Ok(client);
        }
        if start.elapsed() > Duration::from_secs(15) {
            return Err(Error::NoResponse(ip));
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}
