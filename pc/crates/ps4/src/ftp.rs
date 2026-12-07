//! Cliente FTP mínimo para o servidor do GoldHEN (porta 2121), só leitura.
//!
//! Só o necessário para descobrir o que está instalado: listar pastas, tamanho de arquivo e ler um
//! pedaço de arquivo (ex.: o começo de um .pkg para tirar o PARAM.SFO). Tolerante às manias de
//! servidores FTP de console: IP errado no PASV, respostas de várias linhas, entradas `.`/`..`,
//! sem ABOR (o do GoldHEN não tem), uma sessão por vez e ~300 ms por resposta (research §9).

use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use pkg2ps4_text::{Localized, Text, text};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};

pub const FTP_PORT: u16 = 2121;
const TIMEOUT: Duration = Duration::from_secs(10);

/// Erro do FTP. `Display` em português; [`Localized::text`] nas duas línguas.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    Io(#[from] std::io::Error),
    Timeout,
    Reply {
        command: String,
        code: u16,
        text: String,
    },
    /// Detalhe técnico (resposta do servidor), igual nas duas línguas.
    Protocol(String),
    /// O servidor fechou a conexão de controle.
    Closed,
}

impl Localized for Error {
    fn text(&self) -> Text {
        match self {
            Self::Io(e) => Text::same("FTP").colon(&pkg2ps4_text::io(e)),
            Self::Timeout => text!(
                "FTP: o console não respondeu a tempo",
                "FTP: the console did not respond in time"
            ),
            Self::Reply {
                command,
                code,
                text,
            } => text!(
                "FTP: resposta inesperada a {command}: {code} {text}",
                "FTP: unexpected reply to {command}: {code} {text}"
            ),
            Self::Protocol(m) => text!("FTP: resposta inválida: {m}", "FTP: invalid reply: {m}"),
            Self::Closed => text!("FTP: conexão fechada", "FTP: connection closed"),
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "FTP: {e}"),
            _ => f.write_str(&self.text().pt),
        }
    }
}

impl Error {
    /// O servidor disse que o caminho não existe (550).
    pub fn is_not_found(&self) -> bool {
        matches!(self, Self::Reply { code: 550, .. })
    }
}

/// Entrada de uma listagem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
}

pub struct FtpClient {
    reader: BufReader<OwnedReadHalf>,
    writer: OwnedWriteHalf,
    peer: IpAddr,
}

async fn timed<T>(f: impl Future<Output = std::io::Result<T>>) -> Result<T, Error> {
    match tokio::time::timeout(TIMEOUT, f).await {
        Ok(r) => Ok(r?),
        Err(_) => Err(Error::Timeout),
    }
}

impl FtpClient {
    /// Conecta e entra como anônimo, em modo binário.
    pub async fn connect(addr: SocketAddr) -> Result<Self, Error> {
        // O servidor do GoldHEN atende uma sessão por vez e recusa outra enquanto a anterior fecha.
        let mut attempt = 0;
        let stream = loop {
            match timed(TcpStream::connect(addr)).await {
                Err(Error::Io(e))
                    if e.kind() == std::io::ErrorKind::ConnectionRefused && attempt < 4 =>
                {
                    attempt += 1;
                    tokio::time::sleep(Duration::from_millis(750)).await;
                }
                r => break r?,
            }
        };
        let peer = addr.ip();
        let (r, w) = stream.into_split();
        let mut c = Self {
            reader: BufReader::new(r),
            writer: w,
            peer,
        };
        c.expect("CONNECT", &[220]).await?;
        let (code, text) = c.command("USER anonymous").await?;
        match code {
            230 => {}
            331 | 332 => {
                c.command_expect("PASS anonymous", &[230, 202]).await?;
            }
            _ => {
                return Err(Error::Reply {
                    command: "USER".into(),
                    code,
                    text,
                });
            }
        }
        c.command_expect("TYPE I", &[200]).await?;
        Ok(c)
    }

    async fn read_reply(&mut self) -> Result<(u16, String), Error> {
        let mut line = String::new();
        let n = timed(self.reader.read_line(&mut line)).await?;
        if n == 0 {
            return Err(Error::Closed);
        }
        tracing::debug!("ftp < {}", line.trim_end());
        let code = parse_code(&line)?;
        let mut text = line[3..]
            .trim_start_matches(['-', ' '])
            .trim_end()
            .to_owned();
        if line.as_bytes().get(3) == Some(&b'-') {
            // Várias linhas: até "<código> ".
            let end = format!("{code} ");
            loop {
                line.clear();
                let n = timed(self.reader.read_line(&mut line)).await?;
                if n == 0 {
                    return Err(Error::Closed);
                }
                if line.starts_with(&end) {
                    break;
                }
                text.push('\n');
                text.push_str(line.trim_end());
            }
        }
        Ok((code, text))
    }

    async fn expect(&mut self, what: &str, codes: &[u16]) -> Result<String, Error> {
        let (code, text) = self.read_reply().await?;
        if codes.contains(&code) {
            Ok(text)
        } else {
            Err(Error::Reply {
                command: what.to_owned(),
                code,
                text,
            })
        }
    }

    async fn command(&mut self, cmd: &str) -> Result<(u16, String), Error> {
        tracing::debug!("ftp > {cmd}");
        timed(self.writer.write_all(format!("{cmd}\r\n").as_bytes())).await?;
        self.read_reply().await
    }

    async fn command_expect(&mut self, cmd: &str, codes: &[u16]) -> Result<String, Error> {
        let (code, text) = self.command(cmd).await?;
        if codes.contains(&code) {
            Ok(text)
        } else {
            Err(Error::Reply {
                command: cmd.split(' ').next().unwrap_or(cmd).to_owned(),
                code,
                text,
            })
        }
    }

    /// Abre a conexão de dados (PASV). Usa sempre o IP da conexão de controle: alguns consoles
    /// anunciam 0.0.0.0 ou um IP interno.
    async fn pasv(&mut self) -> Result<TcpStream, Error> {
        let text = self.command_expect("PASV", &[227]).await?;
        let port = parse_pasv_port(&text)?;
        timed(TcpStream::connect((self.peer, port))).await
    }

    /// Lista uma pasta. Ignora `.` e `..`.
    ///
    /// Entra na pasta e lista sem argumento: `LIST <caminho>` não é padronizado e muda de servidor
    /// para servidor; CWD + LIST funciona em todos. O tamanho do LIST é o confiável (ver [`Self::size`]).
    pub async fn list(&mut self, path: &str) -> Result<Vec<DirEntry>, Error> {
        self.command_expect(&format!("CWD {path}"), &[250, 200])
            .await?;
        let mut data = self.pasv().await?;
        self.command_expect("LIST", &[125, 150]).await?;
        let mut raw = Vec::new();
        timed(data.read_to_end(&mut raw)).await?;
        drop(data);
        self.expect("LIST", &[226, 250]).await?;
        Ok(String::from_utf8_lossy(&raw)
            .lines()
            .filter_map(parse_list_line)
            .filter(|e| e.name != "." && e.name != "..")
            .collect())
    }

    /// Tamanho de um arquivo.
    ///
    /// Atenção: o FTP do GoldHEN (v2.2) devolve o SIZE truncado em 32 bits (arquivo de 44,7 GB aparece
    /// como 1,8 GB). Para arquivos que podem passar de 4 GB, use o tamanho do [`Self::list`].
    pub async fn size(&mut self, path: &str) -> Result<u64, Error> {
        let text = self.command_expect(&format!("SIZE {path}"), &[213]).await?;
        text.trim()
            .parse()
            .map_err(|_| Error::Protocol(format!("SIZE: {text}")))
    }

    /// Lê até `len` bytes a partir de `offset` e interrompe a transferência.
    pub async fn read_range(
        &mut self,
        path: &str,
        offset: u64,
        len: usize,
    ) -> Result<Vec<u8>, Error> {
        let mut data = self.pasv().await?;
        if offset > 0 {
            self.command_expect(&format!("REST {offset}"), &[350])
                .await?;
        }
        self.command_expect(&format!("RETR {path}"), &[125, 150])
            .await?;
        let mut buf = vec![0u8; len];
        let mut got = 0;
        while got < len {
            let n = timed(data.read(&mut buf[got..])).await?;
            if n == 0 {
                break;
            }
            got += n;
        }
        buf.truncate(got);
        // Fechar a conexão de dados encerra a transferência: o servidor responde 426 (abortada) ou
        // 226 (já tinha mandado tudo). Sem ABOR: o do GoldHEN não implementa (502, que chega depois e
        // desalinharia as respostas seguintes).
        drop(data);
        self.expect("RETR", &[226, 250, 426, 451]).await?;
        Ok(buf)
    }

    /// Lê o arquivo inteiro (só para arquivos pequenos).
    pub async fn read_all(&mut self, path: &str, max: usize) -> Result<Vec<u8>, Error> {
        self.read_range(path, 0, max).await
    }

    pub async fn quit(mut self) {
        let _ = self.command("QUIT").await;
    }
}

fn parse_code(line: &str) -> Result<u16, Error> {
    line.get(..3)
        .and_then(|c| c.parse().ok())
        .ok_or_else(|| Error::Protocol(line.trim_end().to_owned()))
}

/// Porta de uma resposta 227 `(h1,h2,h3,h4,p1,p2)`.
fn parse_pasv_port(text: &str) -> Result<u16, Error> {
    let bad = || Error::Protocol(format!("PASV: {text}"));
    let start = text.find('(').ok_or_else(bad)?;
    let end = text[start..].find(')').ok_or_else(bad)? + start;
    let nums: Vec<u16> = text[start + 1..end]
        .split(',')
        .map(|n| n.trim().parse::<u16>())
        .collect::<Result<_, _>>()
        .map_err(|_| bad())?;
    if nums.len() != 6 || nums[4] > 255 || nums[5] > 255 {
        return Err(bad());
    }
    Ok(nums[4] * 256 + nums[5])
}

/// Interpreta uma linha estilo `ls -l`: `drwxr-xr-x 1 root root 4096 Jan 01 00:00 nome com espaço`.
fn parse_list_line(line: &str) -> Option<DirEntry> {
    let line = line.trim_end_matches(['\r', '\n']);
    let mut rest = line;
    let mut fields = Vec::with_capacity(8);
    for _ in 0..8 {
        rest = rest.trim_start();
        let end = rest.find(' ')?;
        fields.push(&rest[..end]);
        rest = &rest[end..];
    }
    let name = rest.strip_prefix(' ')?.trim_start();
    if name.is_empty() {
        return None;
    }
    let perms = fields[0];
    Some(DirEntry {
        name: name.to_owned(),
        is_dir: perms.starts_with('d'),
        size: fields[4].parse().unwrap_or(0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ftp_fake;

    #[test]
    fn parses_list_lines() {
        assert_eq!(
            parse_list_line("drwxrwxrwx 1 root  root      4096 Jan 01  2026 CUSA00001"),
            Some(DirEntry {
                name: "CUSA00001".into(),
                is_dir: true,
                size: 4096
            })
        );
        assert_eq!(
            parse_list_line("-rw-rw-rw- 1 root root 32468000000 Dec 06 18:40 app 1.pkg\r"),
            Some(DirEntry {
                name: "app 1.pkg".into(),
                is_dir: false,
                size: 32_468_000_000
            })
        );
        assert_eq!(parse_list_line("total 3"), None);
    }

    #[test]
    fn parses_pasv() {
        assert_eq!(
            parse_pasv_port("Entering Passive Mode (0,0,0,0,195,80).").unwrap(),
            50000
        );
        assert!(parse_pasv_port("Entering Passive Mode").is_err());
        assert!(parse_pasv_port("(1,2,3,4,5)").is_err());
    }

    #[tokio::test]
    async fn list_size_and_read() {
        let big: Vec<u8> = (0..4_000_000u32).map(|i| (i % 251) as u8).collect();
        let addr = ftp_fake::serve(vec![
            ("/small.txt".into(), b"ola console".to_vec()),
            ("/big.pkg".into(), big.clone()),
            ("/sub pasta/x".into(), vec![1]),
        ])
        .await;
        let mut c = FtpClient::connect(addr).await.unwrap();

        let entries = c.list("/").await.unwrap();
        let names: Vec<_> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["small.txt", "big.pkg", "sub pasta"]);
        assert!(entries[2].is_dir);
        assert!(c.list("/nada").await.unwrap_err().is_not_found());
        assert_eq!(entries[1].size, 4_000_000);

        assert_eq!(c.size("big.pkg").await.unwrap(), 4_000_000);
        assert!(c.size("nada").await.unwrap_err().is_not_found());

        // Arquivo pequeno inteiro.
        assert_eq!(c.read_all("small.txt", 1024).await.unwrap(), b"ola console");
        // Pedaço do meio de um arquivo grande (interrompe com ABOR) e a conexão segue usável.
        let part = c.read_range("big.pkg", 1000, 4096).await.unwrap();
        assert_eq!(part, big[1000..1000 + 4096]);
        let part = c.read_range("big.pkg", 0, 16).await.unwrap();
        assert_eq!(part, big[..16]);
        assert_eq!(c.size("small.txt").await.unwrap(), 11);
        c.quit().await;
    }
}
