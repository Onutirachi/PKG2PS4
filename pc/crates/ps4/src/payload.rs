//! Cliente HTTP do nosso payload no console.

use std::net::IpAddr;
use std::time::Duration;

use serde::Deserialize;

use crate::PAYLOAD_PORT;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("payload não respondeu: {0}")]
    Http(#[from] reqwest::Error),
    #[error("a porta {PAYLOAD_PORT} respondeu, mas não é o payload do PKG2PS4")]
    NotOurs,
}

/// Resposta de `GET /health`.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Health {
    pub ok: bool,
    pub service: String,
    pub version: String,
}

#[derive(Clone)]
pub struct PayloadClient {
    base: String,
    http: reqwest::Client,
}

impl PayloadClient {
    pub fn new(ip: IpAddr) -> Self {
        Self::with_base(format!("http://{ip}:{PAYLOAD_PORT}"))
    }

    pub fn with_base(base: String) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_secs(10))
            .build()
            .expect("cliente HTTP");
        Self { base, http }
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
}
