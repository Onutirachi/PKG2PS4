//! Preparação do console: achar o nosso payload e, só quando nenhum responde, enviá-lo pelo BinLoader.
//!
//! Política de reenvio (T025, research §10 e §12): reenviar sobre um payload que ainda existe, ou
//! reenviar depois de um envio que não rodou, deixou o BinLoader no estado "aceita e não roda" (e
//! talvez travou o console uma vez). Por isso:
//! - se algum payload nosso responde (qualquer versão, qualquer porta 12850–12853), usamos esse e
//!   nunca enviamos outro (trocar de versão só com `pkg2ps4 payload --force`);
//! - console fora da rede: esperar;
//! - console que acabou de voltar à rede (acordou do repouso): esperar [`WAKE_WAIT`], porque o payload
//!   costuma voltar a responder sozinho;
//! - nenhum responde: uma tentativa só. Se não rodar, não tentamos de novo.

use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use tokio::net::TcpStream;

use crate::PAYLOAD_PORT;
use crate::binloader;
use crate::payload::{Health, PayloadClient};

/// Quanto esperar o payload responder sozinho depois que o console volta à rede.
pub const WAKE_WAIT: Duration = Duration::from_secs(20);

/// Quanto esperar o payload responder depois de enviado.
const SEND_WAIT: Duration = Duration::from_secs(15);

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    BinLoader(#[from] binloader::Error),
    #[error(
        "payload enviado, mas não respondeu em 15 s; não vamos reenviar (veja o log: curl ftp://{0}:2121/data/pkg2ps4-payload.log)"
    )]
    NoResponse(IpAddr),
    #[error("console fora da rede (desligado, em repouso ou em outra rede)")]
    Offline,
    #[error("console voltou à rede; esperando {0} s para ver se o payload responde sozinho")]
    WaitingWake(u64),
    #[error(
        "o payload já foi enviado uma vez e não rodou; não reenviamos para não travar o BinLoader. \
         Reinicie o PS4, carregue o GoldHEN e rode `pkg2ps4 payload`"
    )]
    Spent,
}

/// O que se viu do console quando nenhum payload respondeu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Host {
    /// Responde na rede (recusou a conexão na porta do payload).
    Up,
    /// Não responde (fora da rede, em repouso, desligado).
    Down,
}

/// Decide quando o payload pode ser enviado. Guarda estado entre as consultas: o servidor mantém uma
/// por console; a linha de comando cria uma nova a cada execução.
#[derive(Debug)]
pub struct ResendPolicy {
    wake_wait: Duration,
    /// Desde quando o console está na rede sem payload, se ele esteve fora antes.
    back_since: Option<Instant>,
    /// O console foi visto fora da rede (e ainda não se viu o payload responder depois).
    was_down: bool,
    /// Já enviamos e o payload não respondeu.
    spent: bool,
}

impl Default for ResendPolicy {
    fn default() -> Self {
        Self::new(WAKE_WAIT)
    }
}

impl ResendPolicy {
    pub fn new(wake_wait: Duration) -> Self {
        Self {
            wake_wait,
            back_since: None,
            was_down: false,
            spent: false,
        }
    }

    /// Um payload nosso respondeu: tudo volta ao normal.
    pub fn answered(&mut self) {
        self.back_since = None;
        self.was_down = false;
        self.spent = false;
    }

    /// Nenhum payload respondeu. `Ok` quer dizer "pode enviar agora".
    pub fn may_send(&mut self, now: Instant, host: Host) -> Result<(), Error> {
        match host {
            Host::Down => {
                self.was_down = true;
                self.back_since = None;
                Err(Error::Offline)
            }
            Host::Up => {
                if self.spent {
                    return Err(Error::Spent);
                }
                if self.was_down {
                    let since = *self.back_since.get_or_insert(now);
                    let waited = now.duration_since(since);
                    if waited < self.wake_wait {
                        let left = (self.wake_wait - waited).as_secs_f64().ceil() as u64;
                        return Err(Error::WaitingWake(left));
                    }
                }
                Ok(())
            }
        }
    }

    /// Bytes do payload saíram para o BinLoader (todos ou parte): não haverá outra tentativa até um
    /// payload responder.
    pub fn sent(&mut self) {
        self.spent = true;
    }
}

/// IP desta máquina na rota até `target` (o que o console deve usar para baixar do PC).
pub fn local_ip_towards(target: IpAddr) -> std::io::Result<IpAddr> {
    let sock = UdpSocket::bind(("0.0.0.0", 0))?;
    sock.connect((target, 9))?;
    Ok(sock.local_addr()?.ip())
}

/// O console está na rede? Conecta na porta principal do payload (chamado só quando nenhum payload
/// responde): conexão recusada quer dizer que ele está ligado. Não toca no BinLoader, que poderia
/// tentar rodar uma conexão vazia.
pub async fn probe_host(ip: IpAddr) -> Host {
    probe_host_at(SocketAddr::new(ip, PAYLOAD_PORT)).await
}

async fn probe_host_at(addr: SocketAddr) -> Host {
    // No Windows a recusa leva ~2 s (ele repete o SYN depois do RST).
    match tokio::time::timeout(Duration::from_secs(5), TcpStream::connect(addr)).await {
        Ok(Ok(_)) => Host::Up,
        Ok(Err(e)) if e.kind() == std::io::ErrorKind::ConnectionRefused => Host::Up,
        _ => Host::Down,
    }
}

/// Escolhe, entre os payloads que responderam, o da versão embutida ou, se não houver, o primeiro.
fn pick(found: Vec<(PayloadClient, Health)>) -> Option<(PayloadClient, Health)> {
    let wanted = binloader::PAYLOAD_VERSION.trim();
    let pos = found
        .iter()
        .position(|(_, h)| h.version == wanted)
        .unwrap_or(0);
    found.into_iter().nth(pos)
}

/// Garante que há um payload nosso rodando no console, seguindo a [`ResendPolicy`].
///
/// Com `force`, pede para os que estão rodando encerrarem e envia a versão embutida (só por pedido
/// explícito do usuário). `report` recebe mensagens de etapa para mostrar ao usuário.
pub async fn ensure_payload(
    ip: IpAddr,
    force: bool,
    policy: &mut ResendPolicy,
    report: &(dyn Fn(String) + Send + Sync),
) -> Result<PayloadClient, Error> {
    let wanted = binloader::PAYLOAD_VERSION.trim();
    let found = PayloadClient::discover(ip).await;
    if !force {
        if let Some((client, h)) = pick(found) {
            policy.answered();
            if h.version != wanted {
                report(format!(
                    "usando o payload {} que já está no console (este programa traz o {wanted}; \
                     para trocar: pkg2ps4 payload --force)",
                    h.version
                ));
            }
            return Ok(client);
        }
        let host = probe_host(ip).await;
        policy.may_send(Instant::now(), host)?;
    } else {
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
    }

    binloader::verify_embedded()?;
    report(format!(
        "enviando o payload {wanted} ao BinLoader do GoldHEN"
    ));
    let sent = binloader::send(
        ip,
        &binloader::BINLOADER_PORTS,
        binloader::PAYLOAD,
        Duration::from_secs(3),
    )
    .await;
    let port = match sent {
        Ok(port) => {
            policy.sent();
            port
        }
        Err(e @ binloader::Error::SendFailed { .. }) => {
            policy.sent();
            return Err(e.into());
        }
        Err(e) => return Err(e.into()),
    };
    report(format!(
        "payload enviado (BinLoader na porta {port}); esperando resposta"
    ));
    let start = Instant::now();
    loop {
        let found = PayloadClient::discover(ip).await;
        if let Some((client, _)) = found.into_iter().find(|(_, h)| h.version == wanted) {
            policy.answered();
            report(format!("payload {wanted} pronto em {}", client.base()));
            return Ok(client);
        }
        if start.elapsed() > SEND_WAIT {
            return Err(Error::NoResponse(ip));
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    #[test]
    fn first_look_with_console_up_sends_at_once() {
        let mut p = ResendPolicy::default();
        assert!(p.may_send(Instant::now(), Host::Up).is_ok());
    }

    #[test]
    fn console_down_waits() {
        let mut p = ResendPolicy::default();
        assert!(matches!(
            p.may_send(Instant::now(), Host::Down),
            Err(Error::Offline)
        ));
    }

    #[test]
    fn back_from_rest_waits_before_sending() {
        let mut p = ResendPolicy::default();
        let t0 = Instant::now();
        let _ = p.may_send(t0, Host::Down);
        let t1 = t0 + secs(60);
        assert!(matches!(
            p.may_send(t1, Host::Up),
            Err(Error::WaitingWake(20))
        ));
        assert!(matches!(
            p.may_send(t1 + secs(12), Host::Up),
            Err(Error::WaitingWake(8))
        ));
        assert!(p.may_send(t1 + secs(20), Host::Up).is_ok());
    }

    #[test]
    fn going_down_again_restarts_the_wait() {
        let mut p = ResendPolicy::default();
        let t0 = Instant::now();
        let _ = p.may_send(t0, Host::Down);
        let _ = p.may_send(t0 + secs(1), Host::Up);
        let _ = p.may_send(t0 + secs(15), Host::Down);
        assert!(matches!(
            p.may_send(t0 + secs(25), Host::Up),
            Err(Error::WaitingWake(20))
        ));
    }

    #[test]
    fn only_one_attempt_without_answer() {
        let mut p = ResendPolicy::default();
        let t0 = Instant::now();
        p.may_send(t0, Host::Up).unwrap();
        p.sent();
        assert!(matches!(
            p.may_send(t0 + secs(30), Host::Up),
            Err(Error::Spent)
        ));
        assert!(matches!(
            p.may_send(t0 + secs(3600), Host::Up),
            Err(Error::Spent)
        ));
    }

    #[test]
    fn answer_after_wake_clears_the_wait() {
        let mut p = ResendPolicy::default();
        let t0 = Instant::now();
        let _ = p.may_send(t0, Host::Down);
        p.answered();
        // payload respondeu ao acordar e depois sumiu com o console na rede: envia sem esperar
        assert!(p.may_send(t0 + secs(1), Host::Up).is_ok());
    }

    #[test]
    fn answer_after_spent_allows_one_more_attempt_later() {
        let mut p = ResendPolicy::default();
        let t0 = Instant::now();
        p.may_send(t0, Host::Up).unwrap();
        p.sent();
        p.answered();
        assert!(p.may_send(t0 + secs(1), Host::Up).is_ok());
    }

    #[tokio::test]
    async fn refused_port_means_host_up() {
        let addr = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap()
        };
        assert_eq!(probe_host_at(addr).await, Host::Up);
    }
}
