//! Descoberta do PS4 na rede pelo servidor (T054).
//!
//! - "Procurar PS4" na página ([`Discovery::search`], `POST /api/discover`): lista os consoles que
//!   responderam; o usuário escolhe e o IP é salvo com o `host-id` e o nome do console.
//! - Toda busca aprende o `host-id` e o nome do console que está no IP salvo (vale também para IP
//!   digitado à mão).
//! - Quando o console para de responder no IP salvo (worker ou varredura avisam pelas
//!   [`Settings`]), [`run_tracker`] procura de novo e, se o mesmo console aparece em outro IP, troca o
//!   IP sozinho. "Mesmo console": mesmo `host-id`; se nenhum tiver o `host-id` salvo (ele parece ser
//!   o MAC da placa ativa, e pode mudar entre Wi-Fi e cabo), o único com o mesmo nome.

use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use pkg2ps4_ps4::discovery::Found;

use crate::installed::Installed;
use crate::settings::{Settings, SettingsState};

/// Quem procura os consoles (a rede de verdade, ou um falso nos testes).
pub type Finder = Arc<dyn Fn() -> BoxFuture<'static, Vec<Found>> + Send + Sync>;

/// Intervalo mínimo entre buscas automáticas (o worker e a varredura tentam de novo a cada poucos
/// segundos enquanto o console não responde).
pub const TRACK_GAP: Duration = Duration::from_secs(60);

pub struct Discovery {
    settings: Arc<Settings>,
    installed: Arc<Installed>,
    finder: Finder,
    /// Uma busca por vez; quem chega durante uma recebe o resultado da seguinte.
    busy: tokio::sync::Mutex<()>,
}

/// O que fazer com as configurações depois de uma busca.
#[derive(Debug, PartialEq, Eq)]
enum Follow {
    /// O console do IP salvo foi visto: guardar `host-id` e nome.
    Learn(String, String),
    /// O console salvo está em outro IP.
    Move(IpAddr, String, String),
}

fn follow(state: &SettingsState, found: &[Found]) -> Option<Follow> {
    let saved = state.ps4_ip?;
    if let Some(f) = found.iter().find(|f| f.ip == saved) {
        let same = state.ps4_host_id.as_deref() == Some(f.host_id.as_str())
            && state.ps4_name.as_deref() == Some(f.host_name.as_str());
        return (!same && !f.host_id.is_empty())
            .then(|| Follow::Learn(f.host_id.clone(), f.host_name.clone()));
    }
    let by_id = state
        .ps4_host_id
        .as_deref()
        .and_then(|id| found.iter().find(|f| f.host_id == id));
    let by_name = || {
        let name = state.ps4_name.as_deref().filter(|n| !n.is_empty())?;
        let mut same = found.iter().filter(|f| f.host_name == name);
        let one = same.next()?;
        same.next().is_none().then_some(one)
    };
    let f = by_id.or_else(by_name)?;
    Some(Follow::Move(f.ip, f.host_id.clone(), f.host_name.clone()))
}

impl Discovery {
    /// Procura pela rede de verdade.
    pub fn new(settings: Arc<Settings>, installed: Arc<Installed>) -> Self {
        Self::with_finder(
            settings,
            installed,
            Arc::new(|| Box::pin(pkg2ps4_ps4::discovery::discover())),
        )
    }

    pub fn with_finder(settings: Arc<Settings>, installed: Arc<Installed>, finder: Finder) -> Self {
        Self {
            settings,
            installed,
            finder,
            busy: tokio::sync::Mutex::new(()),
        }
    }

    /// Procura (leva [`pkg2ps4_ps4::discovery::WAIT`]) e acompanha o console salvo.
    pub async fn search(&self) -> Vec<Found> {
        let _one = self.busy.lock().await;
        let found = (self.finder)().await;
        match follow(&self.settings.state(), &found) {
            Some(Follow::Learn(id, name)) => {
                self.settings.update(|s| {
                    s.ps4_host_id = Some(id);
                    s.ps4_name = Some(name);
                });
            }
            Some(Follow::Move(ip, id, name)) => {
                let before = self.settings.ps4_ip();
                tracing::info!(
                    "console {name} ({id}) mudou de IP: {} → {ip}",
                    before.map_or_else(|| "?".to_owned(), |b| b.to_string())
                );
                self.settings.set_ip(ip, Some((id, name)));
                self.installed.request_scan();
            }
            None => {}
        }
        found
    }
}

/// Roda para sempre: ao abrir, uma busca (aprende o `host-id` do IP salvo); depois, uma a cada aviso
/// de console sem resposta, no máximo uma por `gap`.
pub async fn run_tracker(d: Arc<Discovery>, gap: Duration) {
    if d.settings.ps4_ip().is_some() {
        d.search().await;
    }
    loop {
        d.settings.wait_unreachable().await;
        if d.settings.ps4_ip().is_none() {
            continue;
        }
        d.search().await;
        tokio::time::sleep(gap).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn console(ip: &str, id: &str, name: &str) -> Found {
        Found {
            ip: ip.parse().unwrap(),
            host_id: id.into(),
            host_name: name.into(),
            firmware: Some("11.00".into()),
            standby: false,
        }
    }

    fn saved(ip: &str, id: Option<&str>, name: Option<&str>) -> SettingsState {
        SettingsState {
            ps4_ip: Some(ip.parse().unwrap()),
            ps4_host_id: id.map(Into::into),
            ps4_name: name.map(Into::into),
            ..SettingsState::default()
        }
    }

    #[test]
    fn learns_console_at_saved_ip() {
        let found = [console("192.168.0.200", "AA", "PS4-341")];
        assert_eq!(
            follow(&saved("192.168.0.200", None, None), &found),
            Some(Follow::Learn("AA".into(), "PS4-341".into()))
        );
        assert_eq!(
            follow(&saved("192.168.0.200", Some("AA"), Some("PS4-341")), &found),
            None
        );
        // Outro console no IP salvo (o roteador deu o IP a outro): passa a ser este.
        assert_eq!(
            follow(&saved("192.168.0.200", Some("BB"), Some("Sala")), &found),
            Some(Follow::Learn("AA".into(), "PS4-341".into()))
        );
    }

    #[test]
    fn follows_by_host_id_then_unique_name() {
        let st = saved("192.168.0.200", Some("AA"), Some("PS4-341"));
        let moved = [
            console("192.168.0.50", "CC", "PS4-341"),
            console("192.168.0.92", "AA", "Outro"),
        ];
        assert_eq!(
            follow(&st, &moved),
            Some(Follow::Move(
                "192.168.0.92".parse().unwrap(),
                "AA".into(),
                "Outro".into()
            ))
        );
        // host-id trocou (cabo): o único com o mesmo nome.
        let cable = [console("192.168.0.92", "DD", "PS4-341")];
        assert_eq!(
            follow(&st, &cable),
            Some(Follow::Move(
                "192.168.0.92".parse().unwrap(),
                "DD".into(),
                "PS4-341".into()
            ))
        );
        // Dois com o mesmo nome: não adivinha.
        let twins = [
            console("192.168.0.92", "DD", "PS4-341"),
            console("192.168.0.93", "EE", "PS4-341"),
        ];
        assert_eq!(follow(&st, &twins), None);
        // Nada salvo do console (IP digitado e nunca visto): não adivinha.
        assert_eq!(follow(&saved("192.168.0.200", None, None), &cable), None);
        // Sem IP salvo: o usuário escolhe.
        assert_eq!(follow(&SettingsState::default(), &cable), None);
    }

    #[tokio::test]
    async fn tracker_moves_ip_when_console_is_lost() {
        let settings = Arc::new(Settings::in_memory());
        settings.set_ip(
            "192.168.0.200".parse().unwrap(),
            Some(("AA".into(), "PS4-341".into())),
        );
        let installed = Arc::new(Installed::in_memory());
        let net = Arc::new(parking_lot::Mutex::new(vec![console(
            "192.168.0.200",
            "AA",
            "PS4-341",
        )]));
        let finder: Finder = {
            let net = net.clone();
            Arc::new(move || {
                let v = net.lock().clone();
                Box::pin(async move { v })
            })
        };
        let d = Arc::new(Discovery::with_finder(
            settings.clone(),
            installed.clone(),
            finder,
        ));
        tokio::spawn(run_tracker(d, Duration::from_millis(10)));
        let mut rx = settings.subscribe();

        *net.lock() = vec![console("192.168.0.92", "AA", "PS4-341")];
        settings.console_unreachable();
        tokio::time::timeout(Duration::from_secs(2), async {
            while rx.borrow_and_update().ps4_ip != Some("192.168.0.92".parse().unwrap()) {
                rx.changed().await.unwrap();
            }
        })
        .await
        .expect("o IP não foi atualizado");
        assert!(
            installed.take_request(),
            "o instalado deve ser lido de novo"
        );
    }
}
