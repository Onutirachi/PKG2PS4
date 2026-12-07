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

use pkg2ps4_text::{Localized, Text, text};

use crate::binloader;
use crate::payload::{Health, PayloadClient};
use crate::{PAYLOAD_PORT, PAYLOAD_PORTS};

/// Quanto esperar o payload responder sozinho depois que o console volta à rede.
pub const WAKE_WAIT: Duration = Duration::from_secs(20);

/// Quanto esperar o payload responder depois de enviado.
const SEND_WAIT: Duration = Duration::from_secs(15);

/// Onde procurar o payload e o BinLoader, e quanto esperar depois do envio. O padrão são as portas
/// reais; os testes usam portas livres em 127.0.0.1.
#[derive(Debug, Clone)]
pub struct Ports {
    /// Portas do nosso payload; a primeira também serve para ver se o console está na rede.
    pub payload: Vec<u16>,
    pub binloader: Vec<u16>,
    pub send_wait: Duration,
}

impl Default for Ports {
    fn default() -> Self {
        Self {
            payload: PAYLOAD_PORTS.to_vec(),
            binloader: binloader::BINLOADER_PORTS.to_vec(),
            send_wait: SEND_WAIT,
        }
    }
}

/// Erro ao preparar o console. `Display` em português; [`Localized::text`] nas duas línguas.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    BinLoader(#[from] binloader::Error),
    NoResponse(IpAddr),
    Offline,
    WaitingWake(u64),
    Spent,
}

impl Localized for Error {
    fn text(&self) -> Text {
        match self {
            Self::BinLoader(e) => e.text(),
            Self::NoResponse(ip) => text!(
                "payload enviado, mas não respondeu em 15 s; não vamos reenviar \
                 (veja o log: curl ftp://{ip}:2121/data/pkg2ps4-payload.log)",
                "payload sent, but it did not respond within 15 s; it will not be sent again \
                 (see the log: curl ftp://{ip}:2121/data/pkg2ps4-payload.log)"
            ),
            Self::Offline => text!(
                "console fora da rede (desligado, em repouso ou em outra rede)",
                "console not on the network (off, in rest mode or on another network)"
            ),
            Self::WaitingWake(secs) => text!(
                "console voltou à rede; esperando {secs} s para ver se o payload responde sozinho",
                "console is back on the network; waiting {secs} s to see if the payload responds on its own"
            ),
            Self::Spent => text!(
                "o payload já foi enviado uma vez e não rodou; não reenviamos para não travar o \
                 BinLoader. Reinicie o PS4, carregue o GoldHEN e rode `pkg2ps4 payload`",
                "the payload was already sent once and did not run; it is not sent again so the \
                 BinLoader does not hang. Restart the PS4, load GoldHEN and run `pkg2ps4 payload`"
            ),
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text().pt)
    }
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
    report: &(dyn Fn(Text) + Send + Sync),
) -> Result<PayloadClient, Error> {
    ensure_payload_on(ip, &Ports::default(), force, policy, report).await
}

/// [`ensure_payload`] com portas escolhidas.
pub async fn ensure_payload_on(
    ip: IpAddr,
    ports: &Ports,
    force: bool,
    policy: &mut ResendPolicy,
    report: &(dyn Fn(Text) + Send + Sync),
) -> Result<PayloadClient, Error> {
    let wanted = binloader::PAYLOAD_VERSION.trim();
    let found = PayloadClient::discover_on(ip, &ports.payload).await;
    if !force {
        if let Some((client, h)) = pick(found) {
            policy.answered();
            if h.version != wanted {
                let have = &h.version;
                report(text!(
                    "usando o payload {have} que já está no console (este programa traz o \
                     {wanted}; para trocar: pkg2ps4 payload --force)",
                    "using payload {have}, already on the console (this program carries \
                     {wanted}; to switch: pkg2ps4 payload --force)"
                ));
            }
            return Ok(client);
        }
        let host = probe_host_at(SocketAddr::new(ip, ports.payload[0])).await;
        policy.may_send(Instant::now(), host)?;
    } else {
        for (client, h) in &found {
            match client.shutdown().await {
                Ok(()) => {
                    let v = &h.version;
                    report(text!("payload {v} encerrado", "payload {v} shut down"))
                }
                Err(e) => {
                    let (v, e) = (&h.version, e.text());
                    report(Text::new(
                        format!(
                            "payload {v} não aceitou encerrar ({}); a versão nova usará outra porta",
                            e.pt
                        ),
                        format!(
                            "payload {v} refused to shut down ({}); the new version will use \
                             another port",
                            e.en
                        ),
                    ))
                }
            }
        }
        if !found.is_empty() {
            tokio::time::sleep(Duration::from_millis(800)).await;
        }
    }

    binloader::verify_embedded()?;
    report(text!(
        "enviando o payload {wanted} ao BinLoader do GoldHEN",
        "sending payload {wanted} to the GoldHEN BinLoader"
    ));
    let sent = binloader::send(
        ip,
        &ports.binloader,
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
    report(text!(
        "payload enviado (BinLoader na porta {port}); esperando resposta",
        "payload sent (BinLoader on port {port}); waiting for a reply"
    ));
    let start = Instant::now();
    loop {
        let found = PayloadClient::discover_on(ip, &ports.payload).await;
        if let Some((client, _)) = found.into_iter().find(|(_, h)| h.version == wanted) {
            policy.answered();
            let base = client.base();
            report(text!(
                "payload {wanted} pronto em {base}",
                "payload {wanted} ready at {base}"
            ));
            return Ok(client);
        }
        if start.elapsed() > ports.send_wait {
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

    // --- ponta a ponta com BinLoader e payload simulados (T031) ---

    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use axum::routing::{get, post};
    use axum::{Json, Router};
    use tokio::io::AsyncReadExt;

    const LOCAL: IpAddr = IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);

    fn free_port() -> u16 {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    }

    fn test_ports(binloader: u16) -> Ports {
        Ports {
            payload: vec![free_port(), free_port()],
            binloader: vec![binloader],
            send_wait: Duration::from_millis(1500),
        }
    }

    /// Payload falso na porta dada; `shut` vira true quando pedem `/api/shutdown`.
    async fn fake_payload(port: u16, version: &'static str, shut: Arc<AtomicBool>) {
        let router = Router::new()
            .route(
                "/health",
                get(move || async move {
                    Json(serde_json::json!({"ok":true,"service":"pkg2ps4","version":version}))
                }),
            )
            .route(
                "/api/shutdown",
                post(move || async move {
                    shut.store(true, Ordering::SeqCst);
                    Json(serde_json::json!({"ok":true}))
                }),
            );
        let listener = tokio::net::TcpListener::bind((LOCAL, port)).await.unwrap();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    }

    /// BinLoader falso: guarda quantos envios recebeu e, se `start_on` vier, sobe o payload nessa
    /// porta quando os bytes recebidos forem o payload embutido inteiro.
    async fn fake_binloader(start_on: Option<u16>) -> (u16, Arc<AtomicUsize>) {
        let listener = tokio::net::TcpListener::bind((LOCAL, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let count = Arc::new(AtomicUsize::new(0));
        let seen = count.clone();
        tokio::spawn(async move {
            loop {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut got = Vec::new();
                sock.read_to_end(&mut got).await.unwrap();
                seen.fetch_add(1, Ordering::SeqCst);
                if let (Some(p), true) = (start_on, got == binloader::PAYLOAD) {
                    let wanted: &'static str = binloader::PAYLOAD_VERSION.trim();
                    fake_payload(p, wanted, Arc::default()).await;
                }
            }
        });
        (port, count)
    }

    fn collect() -> (
        Arc<std::sync::Mutex<Vec<String>>>,
        impl Fn(Text) + Send + Sync,
    ) {
        let log = Arc::new(std::sync::Mutex::new(Vec::new()));
        let l = log.clone();
        (log, move |t: Text| l.lock().unwrap().push(t.pt))
    }

    #[tokio::test]
    async fn uses_running_payload_without_sending() {
        let (bl, sends) = fake_binloader(None).await;
        let ports = test_ports(bl);
        fake_payload(ports.payload[1], "0.0.1", Arc::default()).await;
        let (log, report) = collect();
        let mut policy = ResendPolicy::default();
        let client = ensure_payload_on(LOCAL, &ports, false, &mut policy, &report)
            .await
            .unwrap();
        assert!(client.base().ends_with(&format!(":{}", ports.payload[1])));
        assert_eq!(
            sends.load(Ordering::SeqCst),
            0,
            "nunca envia se algum responde"
        );
        assert!(
            log.lock().unwrap()[0].contains("usando o payload 0.0.1"),
            "{:?}",
            log.lock().unwrap()
        );
    }

    #[tokio::test]
    async fn sends_when_none_answers_and_waits_for_it() {
        let ports0 = test_ports(0);
        let (bl, sends) = fake_binloader(Some(ports0.payload[0])).await;
        let ports = Ports {
            binloader: vec![bl],
            ..ports0
        };
        let (log, report) = collect();
        let mut policy = ResendPolicy::default();
        let client = ensure_payload_on(LOCAL, &ports, false, &mut policy, &report)
            .await
            .unwrap();
        assert!(client.base().ends_with(&format!(":{}", ports.payload[0])));
        assert_eq!(sends.load(Ordering::SeqCst), 1);
        let log = log.lock().unwrap();
        assert!(log[0].starts_with("enviando o payload"), "{log:?}");
        assert!(log.last().unwrap().contains("pronto em"), "{log:?}");
        // respondeu: a política volta ao normal
        assert!(policy.may_send(Instant::now(), Host::Up).is_ok());
    }

    #[tokio::test]
    async fn payload_that_never_answers_is_sent_only_once() {
        let (bl, sends) = fake_binloader(None).await;
        let ports = test_ports(bl);
        let (_log, report) = collect();
        let mut policy = ResendPolicy::default();
        let err = ensure_payload_on(LOCAL, &ports, false, &mut policy, &report)
            .await
            .unwrap_err();
        assert!(matches!(err, Error::NoResponse(_)), "{err}");
        let err = ensure_payload_on(LOCAL, &ports, false, &mut policy, &report)
            .await
            .unwrap_err();
        assert!(matches!(err, Error::Spent), "{err}");
        assert_eq!(sends.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn binloader_closed_does_not_spend_the_attempt() {
        let ports = test_ports(free_port());
        let (_log, report) = collect();
        let mut policy = ResendPolicy::default();
        let err = ensure_payload_on(LOCAL, &ports, false, &mut policy, &report)
            .await
            .unwrap_err();
        assert!(
            matches!(err, Error::BinLoader(binloader::Error::Unreachable { .. })),
            "{err}"
        );
        assert!(err.to_string().contains("BinLoader não respondeu"), "{err}");
        assert!(policy.may_send(Instant::now(), Host::Up).is_ok());
    }

    #[tokio::test]
    async fn force_shuts_down_the_old_one_and_sends() {
        let ports0 = test_ports(0);
        let (bl, sends) = fake_binloader(Some(ports0.payload[0])).await;
        let ports = Ports {
            binloader: vec![bl],
            ..ports0
        };
        let shut = Arc::new(AtomicBool::new(false));
        fake_payload(ports.payload[1], "0.0.1", shut.clone()).await;
        let (log, report) = collect();
        let mut policy = ResendPolicy::default();
        let client = ensure_payload_on(LOCAL, &ports, true, &mut policy, &report)
            .await
            .unwrap();
        assert!(shut.load(Ordering::SeqCst), "pediu para o antigo encerrar");
        assert_eq!(sends.load(Ordering::SeqCst), 1);
        assert!(client.base().ends_with(&format!(":{}", ports.payload[0])));
        assert!(
            log.lock().unwrap()[0].contains("payload 0.0.1 encerrado"),
            "{:?}",
            log.lock().unwrap()
        );
    }
}
