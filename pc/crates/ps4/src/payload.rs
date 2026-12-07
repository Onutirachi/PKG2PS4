//! Cliente HTTP do nosso payload no console (ver `payload/src/server.c`).

use std::net::IpAddr;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use pkg2ps4_text::{Localized, Text, text};

use crate::errors::{describe_console_error, describe_payload_message};
use crate::{PAYLOAD_PORT, PAYLOAD_PORTS};

/// Erro ao falar com o payload. `Display` em português; [`Localized::text`] nas duas línguas.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    Http(#[from] reqwest::Error),
    NotOurs,
    /// `message` vem do payload, em português ([`describe_payload_message`]).
    Console {
        code: u32,
        message: String,
    },
    Protocol(String),
}

impl Localized for Error {
    fn text(&self) -> Text {
        match self {
            Self::Http(e) => {
                text!("payload não respondeu", "payload did not respond").colon(&http_text(e))
            }
            Self::NotOurs => text!(
                "a porta respondeu, mas não é o payload do PKG2PS4",
                "the port answered, but it is not the PKG2PS4 payload"
            ),
            Self::Console { code, message } => {
                let what = describe_console_error(*code);
                describe_payload_message(message)
                    .then(&format!(" (0x{code:08X}: "), &what.map(|s| format!("{s})")))
            }
            Self::Protocol(m) => text!(
                "resposta inesperada do payload",
                "unexpected reply from the payload"
            )
            .colon(&describe_payload_message(m)),
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Http(e) => write!(f, "payload não respondeu: {e}"),
            _ => f.write_str(&self.text().pt),
        }
    }
}

/// Erro de HTTP nas duas línguas: os casos comuns com frase própria, o resto com o texto do reqwest.
pub(crate) fn http_text(e: &reqwest::Error) -> Text {
    if e.is_timeout() {
        text!("tempo esgotado", "timed out")
    } else if e.is_connect() {
        text!("sem conexão", "could not connect")
    } else {
        Text::same(e.to_string())
    }
}

impl Error {
    /// Código de erro do console, se houver.
    pub fn console_code(&self) -> Option<u32> {
        match self {
            Self::Console { code, .. } => Some(*code),
            _ => None,
        }
    }
}

/// Resposta de `GET /health`.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Health {
    pub ok: bool,
    pub service: String,
    pub version: String,
    #[serde(default)]
    pub fw: Option<String>,
}

/// Espaço de um armazenamento do console, em bytes (livre = o que dá para gravar).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct Space {
    pub total: u64,
    pub free: u64,
}

/// Resposta de `POST /api/storage` (payload 0.3.0 em diante). `None` = não montado (externo
/// desligado ou ausente).
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct DiskSpace {
    pub internal: Option<Space>,
    pub external: Option<Space>,
}

/// Pedido de instalação.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct InstallRequest {
    /// URL do PKG servida pelo PC (PKG dividido vem como um arquivo só).
    pub url: String,
    pub content_id: String,
    pub title: String,
    /// PS4GD, PS4AC, PS4AL ou PS4DP.
    pub package_type: String,
    pub is_patch: bool,
    pub size: u64,
    /// Caminho do ícone no console (enviado antes por [`PayloadClient::upload_icon`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

/// Progresso de uma tarefa, como o console informa.
#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq, Default)]
pub struct TaskProgress {
    pub task_id: i32,
    pub bits: u32,
    /// Código de erro da tarefa (0 = sem erro).
    pub error_code: u32,
    pub length: u64,
    pub transferred: u64,
    pub length_total: u64,
    pub transferred_total: u64,
    pub num_index: u32,
    pub num_total: u32,
    pub rest_sec: u32,
    pub rest_sec_total: u32,
    pub preparing_percent: i32,
    pub local_copy_percent: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskOp {
    Pause,
    Resume,
    Stop,
    Unregister,
}

impl TaskOp {
    fn path(self) -> &'static str {
        match self {
            Self::Pause => "/api/task/pause",
            Self::Resume => "/api/task/resume",
            Self::Stop => "/api/task/stop",
            Self::Unregister => "/api/task/unregister",
        }
    }
}

#[derive(Deserialize)]
struct Reply {
    ok: bool,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    error_code: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct PayloadClient {
    base: String,
    http: reqwest::Client,
}

impl PayloadClient {
    /// Cliente na porta principal.
    pub fn new(ip: IpAddr) -> Self {
        Self::at(ip, PAYLOAD_PORT)
    }

    pub fn at(ip: IpAddr, port: u16) -> Self {
        Self::with_base(format!("http://{ip}:{port}"))
    }

    /// Procura nossos payloads em todas as portas possíveis (em paralelo).
    pub async fn discover(ip: IpAddr) -> Vec<(PayloadClient, Health)> {
        Self::discover_on(ip, &PAYLOAD_PORTS).await
    }

    /// [`Self::discover`] nas portas dadas, na ordem dada.
    pub async fn discover_on(ip: IpAddr, ports: &[u16]) -> Vec<(PayloadClient, Health)> {
        let checks = ports.iter().map(|&port| async move {
            let client = Self::at(ip, port);
            client.health().await.ok().map(|h| (client, h))
        });
        futures_util::future::join_all(checks)
            .await
            .into_iter()
            .flatten()
            .collect()
    }

    pub fn with_base(base: String) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(20))
            .build()
            .expect("cliente HTTP");
        Self { base, http }
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    /// Consulta `/health`. Erro `NotOurs` se outra coisa responder na porta.
    pub async fn health(&self) -> Result<Health, Error> {
        let resp = self
            .http
            .get(format!("{}/health", self.base))
            .timeout(Duration::from_secs(3))
            .send()
            .await?;
        match resp.json::<Health>().await {
            Ok(h) if h.service == "pkg2ps4" => Ok(h),
            _ => Err(Error::NotOurs),
        }
    }

    /// Registra e inicia a instalação. Devolve o task_id.
    pub async fn install(&self, req: &InstallRequest) -> Result<i32, Error> {
        #[derive(Deserialize)]
        struct Out {
            task_id: i32,
        }
        let out: Out = self.post("/api/install", req).await?;
        Ok(out.task_id)
    }

    pub async fn progress(&self, task_id: i32) -> Result<TaskProgress, Error> {
        self.post(
            "/api/task/progress",
            &serde_json::json!({ "task_id": task_id }),
        )
        .await
    }

    pub async fn task_op(&self, task_id: i32, op: TaskOp) -> Result<(), Error> {
        let _: serde_json::Value = self
            .post(op.path(), &serde_json::json!({ "task_id": task_id }))
            .await?;
        Ok(())
    }

    /// Jogo base instalado? Devolve (existe, tamanho em bytes ou 0).
    pub async fn app_exists(&self, title_id: &str) -> Result<(bool, u64), Error> {
        #[derive(Deserialize)]
        struct Out {
            exists: bool,
            size: u64,
        }
        let out: Out = self
            .post(
                "/api/app/exists",
                &serde_json::json!({ "title_id": title_id }),
            )
            .await?;
        Ok((out.exists, out.size))
    }

    /// Espaço total e livre do armazenamento interno e do externo.
    pub async fn storage(&self) -> Result<DiskSpace, Error> {
        self.post("/api/storage", &serde_json::json!({})).await
    }

    /// Envia o ícone (PNG) para o console. Devolve o caminho dele lá.
    pub async fn upload_icon(&self, content_id: &str, png: Vec<u8>) -> Result<String, Error> {
        #[derive(Deserialize)]
        struct Out {
            path: String,
        }
        let resp = self
            .http
            .put(format!("{}/api/icon/{content_id}", self.base))
            .body(png)
            .send()
            .await?;
        let out: Out = Self::parse(resp).await?;
        Ok(out.path)
    }

    /// Pede para o payload encerrar (para substituir por outra versão).
    pub async fn shutdown(&self) -> Result<(), Error> {
        let _: serde_json::Value = self.post("/api/shutdown", &serde_json::json!({})).await?;
        Ok(())
    }

    async fn post<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T, Error> {
        let resp = self
            .http
            .post(format!("{}{path}", self.base))
            .json(body)
            .send()
            .await?;
        Self::parse(resp).await
    }

    async fn parse<T: DeserializeOwned>(resp: reqwest::Response) -> Result<T, Error> {
        let status = resp.status();
        let bytes = resp.bytes().await?;
        let reply: Reply = serde_json::from_slice(&bytes).map_err(|e| {
            Error::Protocol(format!(
                "HTTP {status}: {e}: {}",
                String::from_utf8_lossy(&bytes[..bytes.len().min(200)])
            ))
        })?;
        if !reply.ok {
            let message = reply.error.unwrap_or_else(|| format!("HTTP {status}"));
            return match reply.error_code {
                Some(code) if code != 0 => Err(Error::Console { code, message }),
                _ => Err(Error::Protocol(message)),
            };
        }
        serde_json::from_slice(&bytes).map_err(|e| Error::Protocol(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::routing::{get, post, put};
    use axum::{Json, extract::Path};

    async fn spawn(router: Router) -> PayloadClient {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        PayloadClient::with_base(format!("http://{addr}"))
    }

    #[tokio::test]
    async fn talks_to_payload_api() {
        let router = Router::new()
            .route(
                "/health",
                get(|| async {
                    Json(serde_json::json!({"ok":true,"service":"pkg2ps4","version":"0.2.0","fw":"11.00"}))
                }),
            )
            .route(
                "/api/install",
                post(|Json(b): Json<serde_json::Value>| async move {
                    assert_eq!(b["package_type"], "PS4GD");
                    assert_eq!(b["size"], 1234);
                    assert!(b.get("icon").is_none());
                    Json(serde_json::json!({"ok":true,"task_id":215}))
                }),
            )
            .route(
                "/api/task/progress",
                post(|| async {
                    Json(serde_json::json!({"ok":true,"task_id":215,"bits":0,"error_code":0,
                        "length":100,"transferred":50,"length_total":100,"transferred_total":50,
                        "num_index":0,"num_total":1,"rest_sec":7,"rest_sec_total":7,
                        "preparing_percent":100,"local_copy_percent":0}))
                }),
            )
            .route(
                "/api/task/stop",
                post(|| async {
                    Json(serde_json::json!({"ok":false,"error":"o console recusou a operação","error_code":2157510681u32}))
                }),
            )
            .route(
                "/api/icon/{cid}",
                put(|Path(cid): Path<String>, body: axum::body::Bytes| async move {
                    assert_eq!(&body[..], b"PNG");
                    Json(serde_json::json!({"ok":true,"path":format!("/data/pkg2ps4/icons/{cid}.png")}))
                }),
            );
        let client = spawn(router).await;

        assert_eq!(client.health().await.unwrap().fw.as_deref(), Some("11.00"));
        let req = InstallRequest {
            url: "http://pc/pkg/x.pkg".into(),
            content_id: "UP0001-CUSA12345_00-X".into(),
            title: "Jogo".into(),
            package_type: "PS4GD".into(),
            is_patch: false,
            size: 1234,
            icon: None,
        };
        assert_eq!(client.install(&req).await.unwrap(), 215);
        let p = client.progress(215).await.unwrap();
        assert_eq!((p.transferred, p.length, p.rest_sec), (50, 100, 7));
        let err = client.task_op(215, TaskOp::Stop).await.unwrap_err();
        assert_eq!(err.console_code(), Some(0x8099_0019));
        assert!(err.to_string().contains("não existe"), "{err}");
        let path = client
            .upload_icon("UP0001-CUSA12345_00-X", b"PNG".to_vec())
            .await
            .unwrap();
        assert_eq!(path, "/data/pkg2ps4/icons/UP0001-CUSA12345_00-X.png");
    }

    #[tokio::test]
    async fn rejects_foreign_service() {
        let router = Router::new().route(
            "/health",
            get(|| async { Json(serde_json::json!({"status":"ok","service":"rpi"})) }),
        );
        let client = spawn(router).await;
        assert!(matches!(client.health().await, Err(Error::NotOurs)));
    }
}
