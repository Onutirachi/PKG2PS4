//! Configurações do servidor (T052): IP do PS4 e acesso pela rede.
//!
//! Ficam em `settings.json` na pasta de dados. O worker e a varredura do instalado leem o IP a cada
//! conversa com o console, então trocá-lo vale na hora, sem reiniciar.
//!
//! Acesso pela rede: a interface escuta em todas as interfaces, mas um filtro ([`guard`]) só deixa
//! passar quem vem deste PC, a não ser que o acesso pela rede esteja ligado (sem PIN, decisão do
//! usuário em 2026-12-07). Desligar corta na hora as páginas da rede que estão abertas (o SSE delas
//! termina e a reconexão é recusada).
//!
//! "Testar conexão" ([`test_connection`]) mostra o console na rede, o payload e o FTP do GoldHEN.
//! Não toca no BinLoader (research §13): o payload é enviado sozinho quando uma instalação começa e
//! nenhum responde (T025).

use pkg2ps4_text::{Localized, Text, text};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use pkg2ps4_ps4::console::{Host, local_ip_towards, probe_host};
use pkg2ps4_ps4::ftp::{FTP_PORT, FtpClient};
use pkg2ps4_ps4::payload::PayloadClient;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

const STATE_VERSION: u32 = 1;

/// O que fica salvo.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingsState {
    /// IP do PS4; `None` até o usuário informar.
    pub ps4_ip: Option<IpAddr>,
    /// `host-id` do console no IP salvo, visto pela descoberta (T054): serve para reencontrá-lo se o
    /// IP mudar. Some quando o IP muda por outro caminho.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ps4_host_id: Option<String>,
    /// Nome do console no IP salvo (descoberta), para reencontrá-lo quando o `host-id` muda (Wi-Fi ×
    /// cabo).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ps4_name: Option<String>,
    /// Interface aberta para outros aparelhos da rede (celular).
    pub remote_access: bool,
}

#[derive(Serialize, Deserialize)]
struct StateFile {
    version: u32,
    #[serde(flatten)]
    state: SettingsState,
}

/// Configurações compartilhadas entre a API, o worker e a varredura.
pub struct Settings {
    state: watch::Sender<SettingsState>,
    path: Option<PathBuf>,
    /// Porta da interface (para mostrar o endereço de acesso pela rede).
    ui_port: u16,
    /// Avisado quando o console para de responder no IP salvo (T054).
    unreachable: tokio::sync::Notify,
}

impl Settings {
    /// Só em memória (testes).
    pub fn in_memory() -> Self {
        Self::with_state(None, 0, SettingsState::default())
    }

    /// Abre `path`; arquivo ausente ou ilegível começa sem nada configurado.
    pub fn open(path: &Path, ui_port: u16) -> Self {
        let state = match std::fs::read(path) {
            Ok(data) => match serde_json::from_slice::<StateFile>(&data) {
                Ok(f) => f.state,
                Err(e) => {
                    tracing::warn!(
                        "{} ilegível ({e}); começando sem configurações",
                        path.display()
                    );
                    SettingsState::default()
                }
            },
            Err(_) => SettingsState::default(),
        };
        Self::with_state(Some(path.to_owned()), ui_port, state)
    }

    fn with_state(path: Option<PathBuf>, ui_port: u16, state: SettingsState) -> Self {
        Self {
            state: watch::channel(state).0,
            path,
            ui_port,
            unreachable: tokio::sync::Notify::new(),
        }
    }

    pub fn state(&self) -> SettingsState {
        self.state.borrow().clone()
    }

    pub fn ps4_ip(&self) -> Option<IpAddr> {
        self.state.borrow().ps4_ip
    }

    /// Troca o IP; o `host-id` e o nome vão junto (os do console escolhido na descoberta, ou nada se o
    /// IP foi digitado). Mesmo IP sem console: mantém o que se sabia.
    pub fn set_ip(&self, ip: IpAddr, console: Option<(String, String)>) -> bool {
        self.update(|s| {
            if s.ps4_ip != Some(ip) || console.is_some() {
                let (id, name) = console.unzip();
                s.ps4_ip = Some(ip);
                s.ps4_host_id = id;
                s.ps4_name = name;
            }
        })
    }

    /// O console não respondeu no IP salvo: a descoberta procura se ele mudou de IP.
    pub fn console_unreachable(&self) {
        self.unreachable.notify_one();
    }

    /// Espera o próximo [`Self::console_unreachable`] (um aviso dado antes fica guardado).
    pub async fn wait_unreachable(&self) {
        self.unreachable.notified().await;
    }

    /// Avisa a cada mudança.
    pub fn subscribe(&self) -> watch::Receiver<SettingsState> {
        self.state.subscribe()
    }

    /// Muda e grava (só se mudou). Devolve se mudou.
    pub fn update(&self, f: impl FnOnce(&mut SettingsState)) -> bool {
        let changed = self.state.send_if_modified(|s| {
            let before = s.clone();
            f(s);
            *s != before
        });
        if changed {
            self.save();
        }
        changed
    }

    fn save(&self) {
        let Some(path) = &self.path else { return };
        let file = StateFile {
            version: STATE_VERSION,
            state: self.state(),
        };
        let data = serde_json::to_vec_pretty(&file).unwrap_or_default();
        let tmp = path.with_extension("json.tmp");
        let r = std::fs::write(&tmp, data).and_then(|()| std::fs::rename(&tmp, path));
        if let Err(e) = r {
            tracing::warn!("não foi possível gravar {}: {e}", path.display());
        }
    }

    /// O que a interface mostra: o salvo mais o endereço para abrir de outro aparelho.
    pub fn view(&self) -> SettingsView {
        let s = self.state();
        SettingsView {
            lan_url: lan_url(s.ps4_ip, self.ui_port),
            ps4_ip: s.ps4_ip,
            ps4_name: s.ps4_name,
            remote_access: s.remote_access,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SettingsView {
    pub ps4_ip: Option<IpAddr>,
    /// Nome do console, quando a descoberta o viu no IP salvo.
    pub ps4_name: Option<String>,
    pub remote_access: bool,
    /// Endereço da interface na rede local (`None` sem rede).
    pub lan_url: Option<String>,
}

/// Endereço deste PC na rede: o da rota até o console ou, sem IP configurado, o da rota padrão.
/// (Conectar um socket UDP não manda nada pela rede.)
fn lan_url(ps4: Option<IpAddr>, port: u16) -> Option<String> {
    let target = ps4.unwrap_or(IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)));
    let ip = local_ip_towards(target).ok()?;
    if ip.is_loopback() || ip.is_unspecified() || port == 0 {
        return None;
    }
    Some(format!("http://{ip}:{port}"))
}

/// Valida o IP digitado: IPv4 de um aparelho (não 0.0.0.0, broadcast nem multicast).
pub fn parse_ps4_ip(text: &str) -> Result<IpAddr, Text> {
    let text = text.trim();
    if text.is_empty() {
        return Err(ask_ip());
    }
    let ip: Ipv4Addr = text.parse().map_err(|_| {
        text!(
            "\"{text}\" não é um IP válido (ex.: 192.168.0.200)",
            "\"{text}\" is not a valid IP address (e.g. 192.168.0.200)"
        )
    })?;
    if ip.is_unspecified() || ip.is_broadcast() || ip.is_multicast() {
        return Err(text!(
            "{ip} não é o IP de um aparelho",
            "{ip} is not the address of a device"
        ));
    }
    Ok(IpAddr::V4(ip))
}

fn ask_ip() -> Text {
    text!(
        "informe o IP do PS4 (ex.: 192.168.0.200)",
        "enter the PS4's IP address (e.g. 192.168.0.200)"
    )
}

// ---------- acesso pela rede ----------

/// De onde veio a requisição (posto pelo [`guard`] nas extensões).
#[derive(Debug, Clone, Copy)]
pub struct Peer {
    /// Veio de outro aparelho (não deste PC).
    pub remote: bool,
}

fn is_local(ip: IpAddr) -> bool {
    ip.to_canonical().is_loopback()
}

/// Deixa passar quem vem deste PC sempre e os outros só com o acesso pela rede ligado.
pub fn allowed(peer: IpAddr, remote_access: bool) -> bool {
    is_local(peer) || remote_access
}

const BLOCKED_PAGE: &str = "<!doctype html><html lang=\"pt-BR\"><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>PKG2PS4</title>\
<body style=\"font-family:system-ui,sans-serif;background:#0b1020;color:#e8ecf5;padding:2em;line-height:1.5\">\
<h1 style=\"font-size:1.3em\">PKG2PS4: acesso pela rede desligado</h1>\
<p>Para abrir a interface deste aparelho, ligue <b>Acesso pela rede</b> em Configurações, no PC onde o \
PKG2PS4 está rodando.</p>\
<h1 style=\"font-size:1.3em;margin-top:2em\" lang=\"en\">PKG2PS4: network access is off</h1>\
<p lang=\"en\">To open the page from this device, turn on <b>Network access</b> in Settings, on the PC \
where PKG2PS4 is running.</p></body></html>";

/// Filtro da interface e da API. Sem endereço do cliente (testes que não usam `ConnectInfo`), conta
/// como local.
pub async fn guard(
    State(settings): State<Arc<Settings>>,
    mut req: Request,
    next: Next,
) -> Response {
    let peer = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0.ip());
    let remote = peer.is_some_and(|ip| !is_local(ip));
    if remote && !settings.state.borrow().remote_access {
        let api = req.uri().path().starts_with("/api/");
        return if api {
            (
                StatusCode::FORBIDDEN,
                Json(serde_json::json!({
                    "error": text!("acesso pela rede desligado", "network access is off")
                })),
            )
                .into_response()
        } else {
            (
                StatusCode::FORBIDDEN,
                [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
                BLOCKED_PAGE,
            )
                .into_response()
        };
    }
    req.extensions_mut().insert(Peer { remote });
    next.run(req).await
}

// ---------- testar conexão ----------

/// Resultado de um item do teste.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Ok,
    /// Funciona, com ressalva (ex.: payload ainda não carregado).
    Warn,
    Fail,
    /// Não testado.
    Skip,
}

#[derive(Debug, Clone, Serialize)]
pub struct Check {
    pub status: Status,
    pub text: Text,
}

fn check(status: Status, text: Text) -> Check {
    Check { status, text }
}

#[derive(Debug, Clone, Serialize)]
pub struct TestReport {
    pub ip: IpAddr,
    /// O console responde na rede.
    pub console: Check,
    pub payload: Check,
    pub ftp: Check,
}

/// Testa o console em `ip`. `ftp_skip` explica por que o FTP não deve ser tocado agora (fila
/// transferindo, varredura usando a única sessão do FTP).
pub async fn test_connection(ip: IpAddr, ftp_skip: Option<Text>) -> TestReport {
    let ftp = async {
        if let Some(why) = ftp_skip {
            return check(Status::Skip, why);
        }
        let addr = SocketAddr::new(ip, FTP_PORT);
        match tokio::time::timeout(Duration::from_secs(10), FtpClient::connect(addr)).await {
            Ok(Ok(c)) => {
                c.quit().await;
                check(
                    Status::Ok,
                    text!(
                        "FTP do GoldHEN respondendo (porta {FTP_PORT})",
                        "GoldHEN's FTP responding (port {FTP_PORT})"
                    ),
                )
            }
            Ok(Err(e)) => {
                let e = e.text();
                check(
                    Status::Fail,
                    Text::new(
                        format!(
                            "FTP do GoldHEN não respondeu (porta {FTP_PORT}): {}. Sem ele, a aba \
                             No PS4 e os selos não atualizam; confira se o servidor FTP está \
                             ligado no GoldHEN",
                            e.pt
                        ),
                        format!(
                            "GoldHEN's FTP did not respond (port {FTP_PORT}): {}. Without it, the \
                             On PS4 tab and the badges do not update; check that the FTP server \
                             is turned on in GoldHEN",
                            e.en
                        ),
                    ),
                )
            }
            Err(_) => check(
                Status::Fail,
                text!(
                    "FTP do GoldHEN não respondeu (porta {FTP_PORT}): tempo esgotado",
                    "GoldHEN's FTP did not respond (port {FTP_PORT}): timed out"
                ),
            ),
        }
    };
    let console_and_payload = async {
        let wanted = pkg2ps4_ps4::binloader::PAYLOAD_VERSION.trim();
        let found = PayloadClient::discover(ip).await;
        if !found.is_empty() {
            let running = |pt: bool| {
                found
                    .iter()
                    .map(|(c, h)| {
                        let port = c.base().rsplit(':').next().unwrap_or("?");
                        let v = &h.version;
                        if pt {
                            format!("payload {v} rodando na porta {port}")
                        } else {
                            format!("payload {v} running on port {port}")
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("; ")
            };
            let mut text = Text::new(running(true), running(false));
            let status = if found.iter().any(|(_, h)| h.version == wanted) {
                Status::Ok
            } else {
                text = text.then(
                    "",
                    &text!(
                        " (este programa traz o {wanted}; o que está rodando será usado. Para \
                         trocar: pkg2ps4 payload send --force)",
                        " (this program carries {wanted}; the running one will be used. To \
                         switch: pkg2ps4 payload send --force)"
                    ),
                );
                Status::Warn
            };
            return (
                check(
                    Status::Ok,
                    text!("console respondendo", "console responding"),
                ),
                check(status, text),
            );
        }
        match probe_host(ip).await {
            Host::Up => (
                check(
                    Status::Ok,
                    text!("console na rede", "console on the network"),
                ),
                check(
                    Status::Warn,
                    text!(
                        "payload ainda não está rodando; ele é enviado sozinho ao GoldHEN quando \
                         uma instalação começar",
                        "payload not running yet; it is sent to GoldHEN automatically when an \
                         install starts"
                    ),
                ),
            ),
            Host::Down => (
                check(
                    Status::Fail,
                    text!(
                        "o console não responde: desligado, em repouso, em outra rede ou IP errado",
                        "the console does not respond: off, in rest mode, on another network or \
                         wrong IP address"
                    ),
                ),
                check(
                    Status::Skip,
                    text!(
                        "não testado (console fora da rede)",
                        "not tested (console not on the network)"
                    ),
                ),
            ),
        }
    };
    let ((console, payload), ftp) = tokio::join!(console_and_payload, ftp);
    TestReport {
        ip,
        console,
        payload,
        ftp,
    }
}

// ---------- rotas (montadas em `api::router`) ----------

pub(crate) async fn get_settings(State(s): State<Arc<Settings>>) -> Json<SettingsView> {
    Json(s.view())
}

#[derive(Deserialize, Default)]
pub(crate) struct SettingsChange {
    ps4_ip: Option<String>,
    /// Console escolhido na lista da descoberta (junto com o `ps4_ip` dele).
    host_id: Option<String>,
    host_name: Option<String>,
    remote_access: Option<bool>,
}

/// Muda o que veio no corpo (campos ausentes ficam como estão). Devolve as configurações e se o IP
/// mudou.
pub(crate) fn apply(
    s: &Settings,
    change: SettingsChange,
) -> Result<(SettingsView, bool), (StatusCode, Text)> {
    let ip = change
        .ps4_ip
        .as_deref()
        .map(parse_ps4_ip)
        .transpose()
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    let before = s.ps4_ip();
    if let Some(ip) = ip {
        let console = change
            .host_id
            .filter(|id| !id.is_empty())
            .map(|id| (id, change.host_name.unwrap_or_default()));
        s.set_ip(ip, console);
    }
    if let Some(r) = change.remote_access {
        s.update(|st| st.remote_access = r);
    }
    Ok((s.view(), s.ps4_ip() != before))
}

#[derive(Deserialize, Default)]
pub(crate) struct TestRequest {
    /// IP a testar (o digitado, antes de salvar); sem ele, o salvo.
    ps4_ip: Option<String>,
}

pub(crate) fn test_target(s: &Settings, req: &TestRequest) -> Result<IpAddr, (StatusCode, Text)> {
    match req.ps4_ip.as_deref().filter(|t| !t.trim().is_empty()) {
        Some(t) => parse_ps4_ip(t).map_err(|e| (StatusCode::BAD_REQUEST, e)),
        None => s
            .ps4_ip()
            .ok_or_else(|| (StatusCode::BAD_REQUEST, ask_ip())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ip() {
        assert_eq!(
            parse_ps4_ip(" 192.168.0.200 ").unwrap(),
            "192.168.0.200".parse::<IpAddr>().unwrap()
        );
        assert!(parse_ps4_ip("").is_err());
        assert!(parse_ps4_ip("192.168.0").is_err());
        assert!(parse_ps4_ip("ps4.local").is_err());
        assert!(parse_ps4_ip("0.0.0.0").is_err());
        assert!(parse_ps4_ip("255.255.255.255").is_err());
        assert!(parse_ps4_ip("::1").is_err());
    }

    #[test]
    fn only_local_unless_remote_access() {
        let local: IpAddr = "127.0.0.1".parse().unwrap();
        let mapped: IpAddr = "::ffff:127.0.0.1".parse().unwrap();
        let phone: IpAddr = "192.168.0.50".parse().unwrap();
        assert!(allowed(local, false));
        assert!(allowed(mapped, false));
        assert!(!allowed(phone, false));
        assert!(allowed(phone, true));
    }

    #[test]
    fn saves_and_reopens() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let s = Settings::open(&path, 12870);
        assert_eq!(s.state(), SettingsState::default());
        assert!(s.update(|st| st.ps4_ip = Some("192.168.0.200".parse().unwrap())));
        assert!(!s.update(|st| st.ps4_ip = Some("192.168.0.200".parse().unwrap())));
        assert!(s.update(|st| st.remote_access = true));

        let again = Settings::open(&path, 12870);
        assert_eq!(again.ps4_ip(), Some("192.168.0.200".parse().unwrap()));
        assert!(again.state().remote_access);

        std::fs::write(&path, b"{lixo").unwrap();
        assert_eq!(
            Settings::open(&path, 12870).state(),
            SettingsState::default()
        );
    }

    #[test]
    fn host_id_follows_the_ip() {
        let s = Settings::in_memory();
        let ip = |t: &str| t.parse::<IpAddr>().unwrap();
        let console = || Some(("2CCC44563FEE".to_owned(), "PS4-341".to_owned()));
        assert!(s.set_ip(ip("192.168.0.200"), console()));
        assert_eq!(s.state().ps4_host_id.as_deref(), Some("2CCC44563FEE"));
        // Mesmo IP digitado de novo: mantém o console.
        assert!(!s.set_ip(ip("192.168.0.200"), None));
        assert_eq!(s.state().ps4_name.as_deref(), Some("PS4-341"));
        // IP novo digitado: o console é outro (ou não se sabe).
        assert!(s.set_ip(ip("192.168.0.92"), None));
        assert_eq!(s.state().ps4_host_id, None);
        assert_eq!(s.state().ps4_name, None);
    }

    #[test]
    fn apply_changes_only_given_fields() {
        let s = Settings::in_memory();
        let (v, ip_changed) = apply(
            &s,
            SettingsChange {
                ps4_ip: Some("192.168.0.200".into()),
                remote_access: None,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(ip_changed);
        assert_eq!(v.ps4_ip, Some("192.168.0.200".parse().unwrap()));
        assert!(!v.remote_access);

        let (v, ip_changed) = apply(
            &s,
            SettingsChange {
                ps4_ip: None,
                remote_access: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(!ip_changed);
        assert!(v.remote_access);
        assert_eq!(v.ps4_ip, Some("192.168.0.200".parse().unwrap()));

        let err = apply(
            &s,
            SettingsChange {
                ps4_ip: Some("abc".into()),
                remote_access: Some(false),
                ..Default::default()
            },
        )
        .unwrap_err();
        assert_eq!(err.0, StatusCode::BAD_REQUEST);
        // Nada muda quando o pedido é inválido.
        assert!(s.state().remote_access);
    }

    #[test]
    fn test_target_prefers_typed_ip() {
        let s = Settings::in_memory();
        assert!(test_target(&s, &TestRequest::default()).is_err());
        s.update(|st| st.ps4_ip = Some("192.168.0.200".parse().unwrap()));
        assert_eq!(
            test_target(&s, &TestRequest::default()).unwrap(),
            "192.168.0.200".parse::<IpAddr>().unwrap()
        );
        let typed = TestRequest {
            ps4_ip: Some("192.168.0.92".into()),
        };
        assert_eq!(
            test_target(&s, &typed).unwrap(),
            "192.168.0.92".parse::<IpAddr>().unwrap()
        );
    }
}
