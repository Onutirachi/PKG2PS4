//! Envio do payload ao BinLoader do GoldHEN.

use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use pkg2ps4_text::{Localized, Text, text};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;

/// Portas do BinLoader, na ordem em que tentamos.
pub const BINLOADER_PORTS: [u16; 2] = [9090, 9020];

/// Payload compilado deste repositório (`payload/`), embutido no executável.
pub const PAYLOAD: &[u8] = include_bytes!("../payload/pkg2ps4-payload.bin");
const PAYLOAD_SHA256: &str = include_str!("../payload/pkg2ps4-payload.bin.sha256");
/// Versão do payload embutido.
pub const PAYLOAD_VERSION: &str = include_str!("../payload/VERSION");

/// Erro ao enviar o payload. `Display` em português; [`Localized::text`] nas duas línguas.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    PayloadHash,
    Unreachable {
        ip: IpAddr,
        ports: Vec<u16>,
        last: Text,
    },
    SendFailed {
        port: u16,
        #[source]
        source: std::io::Error,
    },
}

impl Localized for Error {
    fn text(&self) -> Text {
        match self {
            Self::PayloadHash => text!(
                "o payload embutido não confere com o hash registrado",
                "the embedded payload does not match the recorded hash"
            ),
            Self::Unreachable { ip, ports, last } => text!(
                "BinLoader não respondeu em {ip} (portas {ports:?})",
                "BinLoader did not respond at {ip} (ports {ports:?})"
            )
            .colon(last),
            Self::SendFailed { port, source } => text!(
                "BinLoader na porta {port} aceitou a conexão, mas o envio falhou",
                "BinLoader on port {port} accepted the connection, but sending failed"
            )
            .colon(&pkg2ps4_text::io(source)),
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text().pt)
    }
}

/// Confere o payload embutido com o hash gravado ao compilar.
pub fn verify_embedded() -> Result<(), Error> {
    let digest = hex::encode(Sha256::digest(PAYLOAD));
    if digest == PAYLOAD_SHA256.trim() {
        Ok(())
    } else {
        Err(Error::PayloadHash)
    }
}

/// Envia `payload` ao BinLoader, tentando as portas em ordem. Devolve a porta usada.
///
/// Se uma porta aceitar a conexão mas o envio falhar no meio, não tenta a próxima: o console pode ter
/// recebido parte do payload.
pub async fn send(
    ip: IpAddr,
    ports: &[u16],
    payload: &[u8],
    connect_timeout: Duration,
) -> Result<u16, Error> {
    let mut last = text!("nenhuma porta tentada", "no port tried");
    for &port in ports {
        let addr = SocketAddr::new(ip, port);
        let stream = match tokio::time::timeout(connect_timeout, TcpStream::connect(addr)).await {
            Ok(Ok(s)) => s,
            Ok(Err(e)) => {
                last = Text::same(format!("{port}: ")).then("", &pkg2ps4_text::io(&e));
                continue;
            }
            Err(_) => {
                last = text!("{port}: tempo esgotado", "{port}: timed out");
                continue;
            }
        };
        let mut stream = stream;
        let result = async {
            stream.write_all(payload).await?;
            stream.shutdown().await
        }
        .await;
        return match result {
            Ok(()) => Ok(port),
            Err(source) => Err(Error::SendFailed { port, source }),
        };
    }
    Err(Error::Unreachable {
        ip,
        ports: ports.to_vec(),
        last,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncReadExt;
    use tokio::net::TcpListener;

    #[test]
    fn embedded_payload_matches_hash() {
        verify_embedded().unwrap();
        assert!(PAYLOAD.starts_with(&[0xE9]), "deve começar com jmp _main");
        assert!(!PAYLOAD_VERSION.trim().is_empty());
    }

    #[tokio::test]
    async fn sends_to_first_open_port() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let open = listener.local_addr().unwrap().port();
        // uma porta fechada antes da aberta
        let closed = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut got = Vec::new();
            sock.read_to_end(&mut got).await.unwrap();
            got
        });
        let port = send(
            "127.0.0.1".parse().unwrap(),
            &[closed, open],
            b"payload-bytes",
            Duration::from_secs(2),
        )
        .await
        .unwrap();
        assert_eq!(port, open);
        assert_eq!(server.await.unwrap(), b"payload-bytes");
    }

    #[tokio::test]
    async fn reports_unreachable() {
        let closed = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let err = send(
            "127.0.0.1".parse().unwrap(),
            &[closed],
            b"x",
            Duration::from_secs(2),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, Error::Unreachable { .. }));
    }
}
