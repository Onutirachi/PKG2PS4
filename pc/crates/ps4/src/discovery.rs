//! Descoberta do PS4 na rede (T054, research §17).
//!
//! Usa o protocolo de descoberta do próprio sistema do PS4 (o do Remote Play / Second Screen): o PC
//! manda `SRCH` por UDP, em broadcast, para a porta 987, e cada console responde com nome, `host-id`,
//! firmware e estado. Funciona sem GoldHEN nem payload. Ligado o console responde `200 Ok`; em repouso
//! (se continuar na rede), `620 Server Standby`.
//!
//! O broadcast sai por cada placa de rede do PC (socket ligado ao IP dela, para o endereço de
//! broadcast da sub-rede e para 255.255.255.255): no Windows, um broadcast sem placa escolhida sai só
//! pela da rota padrão, que pode ser a da VPN ou do Hyper-V.
//!
//! O console responde de uma porta qualquer (não da 987) para a porta de onde o pedido saiu. Um
//! firewall com estado não reconhece essa resposta como volta do pedido e a descarta (ufw e firewalld
//! no Linux; o do Windows deixa passar). Por isso o pedido sai de uma porta fixa, [`REPLY_PORT`],
//! que dá para liberar no firewall (ex.: `sudo ufw allow 12987/udp`).

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use tokio::net::UdpSocket;

/// Porta de descoberta do PS4.
pub const DISCOVERY_PORT: u16 = 987;

/// Pedido de descoberta.
pub const SEARCH: &[u8] = b"SRCH * HTTP/1.1\ndevice-discovery-protocol-version:00020020\n";

/// Porta do PC de onde o pedido sai e aonde a resposta chega (se estiver ocupada, uma qualquer).
pub const REPLY_PORT: u16 = 12987;

/// Quanto esperar respostas. O console de teste respondeu em 0,1 s.
pub const WAIT: Duration = Duration::from_millis(1500);

/// Um console que respondeu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Found {
    pub ip: IpAddr,
    /// Identificador do console (parece ser o MAC da placa ativa).
    pub host_id: String,
    /// Nome do console (Configurações › Sistema › Informações do sistema).
    pub host_name: String,
    /// Firmware, ex.: `11.00` (de `system-version:11008001`).
    pub firmware: Option<String>,
    /// Em repouso (`620 Server Standby`).
    pub standby: bool,
}

/// Lê uma resposta. `None` se não for de um PS4.
pub fn parse_reply(ip: IpAddr, data: &[u8]) -> Option<Found> {
    let text = std::str::from_utf8(data).ok()?;
    let mut lines = text.lines();
    let status_line = lines.next()?;
    let mut parts = status_line.split_whitespace();
    if !parts.next()?.starts_with("HTTP/") {
        return None;
    }
    let standby = match parts.next()? {
        "200" => false,
        "620" => true,
        _ => return None,
    };
    let mut headers = BTreeMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_owned());
        }
    }
    if !headers.get("host-type")?.eq_ignore_ascii_case("PS4") {
        return None;
    }
    Some(Found {
        ip,
        host_id: headers.get("host-id").cloned().unwrap_or_default(),
        host_name: headers.get("host-name").cloned().unwrap_or_default(),
        firmware: headers.get("system-version").and_then(|v| firmware(v)),
        standby,
    })
}

/// `11008001` → `11.00`; `09008001` → `9.00`.
pub fn firmware(system_version: &str) -> Option<String> {
    let v = system_version.get(..4)?;
    if !v.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let major: u32 = v[..2].parse().ok()?;
    Some(format!("{major}.{}", &v[2..]))
}

/// Uma placa de rede do PC: o IP dela e a sub-rede.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Subnet {
    pub local: Ipv4Addr,
    pub prefix: u8,
}

impl Subnet {
    fn mask(self) -> u32 {
        u32::MAX
            .checked_shl(32 - u32::from(self.prefix))
            .unwrap_or(0)
    }

    pub fn broadcast(self) -> Ipv4Addr {
        Ipv4Addr::from(u32::from(self.local) | !self.mask())
    }
}

/// As placas IPv4 ligadas do PC (sem loopback e link-local).
pub fn subnets() -> Vec<Subnet> {
    let Ok(ifaces) = if_addrs::get_if_addrs() else {
        return Vec::new();
    };
    let mut out: Vec<Subnet> = Vec::new();
    for iface in ifaces {
        if iface.is_loopback() || !iface.is_oper_up() {
            continue;
        }
        let if_addrs::IfAddr::V4(a) = iface.addr else {
            continue;
        };
        if a.ip.is_link_local() || a.ip.is_unspecified() {
            continue;
        }
        if !out.iter().any(|s| s.local == a.ip) {
            out.push(Subnet {
                local: a.ip,
                prefix: a.prefixlen,
            });
        }
    }
    out
}

/// Procura consoles na rede por [`WAIT`]. Lista por IP, sem repetidos.
pub async fn discover() -> Vec<Found> {
    let mut plan: Vec<(Ipv4Addr, Vec<Ipv4Addr>)> = subnets()
        .into_iter()
        .map(|n| (n.local, vec![n.broadcast(), Ipv4Addr::BROADCAST]))
        .collect();
    // Sem placa nenhuma: um broadcast sem placa escolhida.
    if plan.is_empty() {
        plan.push((Ipv4Addr::UNSPECIFIED, vec![Ipv4Addr::BROADCAST]));
    }
    search(plan, DISCOVERY_PORT, WAIT).await
}

/// Manda o pedido de cada IP local aos destinos dele (na porta `port`) e junta as respostas por
/// `wait`.
pub async fn search(plan: Vec<(Ipv4Addr, Vec<Ipv4Addr>)>, port: u16, wait: Duration) -> Vec<Found> {
    let found: Arc<Mutex<BTreeMap<IpAddr, Found>>> = Arc::default();
    let mut tasks = Vec::new();
    for (local, dests) in plan {
        let Ok(sock) = open(local.into()).await else {
            continue;
        };
        let found = found.clone();
        tasks.push(tokio::spawn(async move {
            let sender = async {
                // Duas vezes: UDP pode se perder no Wi-Fi.
                for delay in [0, 300] {
                    tokio::time::sleep(Duration::from_millis(delay)).await;
                    for d in &dests {
                        let _ = sock
                            .send_to(SEARCH, SocketAddr::new((*d).into(), port))
                            .await;
                    }
                }
                std::future::pending::<()>().await;
            };
            let receiver = async {
                let mut buf = [0u8; 2048];
                loop {
                    let Ok((n, from)) = sock.recv_from(&mut buf).await else {
                        // No Windows, um ICMP "porta inalcançável" vira erro no recv: segue ouvindo.
                        continue;
                    };
                    if let Some(f) = parse_reply(from.ip(), &buf[..n]) {
                        found
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .insert(f.ip, f);
                    }
                }
            };
            let _ = tokio::time::timeout(wait, async { tokio::join!(sender, receiver) }).await;
        }));
    }
    for t in tasks {
        let _ = t.await;
    }
    let found = found.lock().unwrap_or_else(|e| e.into_inner());
    found.values().cloned().collect()
}

async fn open(local: IpAddr) -> std::io::Result<UdpSocket> {
    let s = match UdpSocket::bind(SocketAddr::new(local, REPLY_PORT)).await {
        Ok(s) => s,
        Err(_) => UdpSocket::bind(SocketAddr::new(local, 0)).await?,
    };
    s.set_broadcast(true)?;
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ON: &str = "HTTP/1.1 200 Ok\nhost-id:2CCC44563FEE\nhost-type:PS4\nhost-name:PS4-341\n\
                      host-request-port:997\ndevice-discovery-protocol-version:00020020\n\
                      system-version:11008001\n";

    fn ip() -> IpAddr {
        "192.168.0.200".parse().unwrap()
    }

    #[test]
    fn parses_console_on() {
        let f = parse_reply(ip(), ON.as_bytes()).unwrap();
        assert_eq!(f.host_id, "2CCC44563FEE");
        assert_eq!(f.host_name, "PS4-341");
        assert_eq!(f.firmware.as_deref(), Some("11.00"));
        assert!(!f.standby);
    }

    #[test]
    fn parses_standby_and_crlf() {
        let r = ON
            .replace("200 Ok", "620 Server Standby")
            .replace('\n', "\r\n");
        let f = parse_reply(ip(), r.as_bytes()).unwrap();
        assert!(f.standby);
        assert_eq!(f.host_name, "PS4-341");
    }

    #[test]
    fn ignores_other_devices() {
        assert!(parse_reply(ip(), ON.replace("PS4\n", "PS5\n").as_bytes()).is_none());
        assert!(parse_reply(ip(), b"SRCH * HTTP/1.1\n").is_none());
        assert!(parse_reply(ip(), b"HTTP/1.1 404 Not Found\nhost-type:PS4\n").is_none());
        assert!(parse_reply(ip(), &[0xff, 0xfe]).is_none());
    }

    #[test]
    fn firmware_versions() {
        assert_eq!(firmware("11008001").as_deref(), Some("11.00"));
        assert_eq!(firmware("09008001").as_deref(), Some("9.00"));
        assert_eq!(firmware("0505").as_deref(), Some("5.05"));
        assert_eq!(firmware("x1"), None);
    }

    #[test]
    fn subnet_broadcast() {
        let net = |ip: &str, prefix| Subnet {
            local: ip.parse().unwrap(),
            prefix,
        };
        assert_eq!(
            net("192.168.0.10", 24).broadcast(),
            Ipv4Addr::new(192, 168, 0, 255)
        );
        assert_eq!(
            net("10.0.0.1", 16).broadcast(),
            Ipv4Addr::new(10, 0, 255, 255)
        );
        assert_eq!(net("10.0.0.1", 32).broadcast(), Ipv4Addr::new(10, 0, 0, 1));
        assert_eq!(net("10.0.0.1", 0).broadcast(), Ipv4Addr::BROADCAST);
    }

    /// Um "console" falso no próprio PC, que responde de outra porta (como o PS4).
    #[tokio::test]
    async fn finds_fake_console() {
        let fake = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let port = fake.local_addr().unwrap().port();
        tokio::spawn(async move {
            let other = UdpSocket::bind("127.0.0.1:0").await.unwrap();
            let mut buf = [0u8; 512];
            while let Ok((n, from)) = fake.recv_from(&mut buf).await {
                if buf[..n] == *SEARCH {
                    let _ = other.send_to(ON.as_bytes(), from).await;
                }
            }
        });
        let plan = vec![(Ipv4Addr::LOCALHOST, vec![Ipv4Addr::LOCALHOST])];
        let found = search(plan, port, Duration::from_millis(600)).await;
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].ip, IpAddr::from(Ipv4Addr::LOCALHOST));
        assert_eq!(found[0].host_name, "PS4-341");
    }
}
