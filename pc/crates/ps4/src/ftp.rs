//! Cliente FTP mínimo para o servidor do GoldHEN (porta 2121), só leitura.
//!
//! Só o necessário para descobrir o que está instalado: listar pastas, tamanho de arquivo e ler um
//! pedaço de arquivo (ex.: o começo de um .pkg para tirar o PARAM.SFO). Tolerante às manias de
//! servidores FTP de console: IP errado no PASV, respostas de várias linhas, entradas `.`/`..`,
//! resposta 226/426/225 em qualquer ordem depois de um ABOR.

use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};

pub const FTP_PORT: u16 = 2121;
const TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("FTP: {0}")]
    Io(#[from] std::io::Error),
    #[error("FTP: o console não respondeu a tempo")]
    Timeout,
    #[error("FTP: resposta inesperada a {command}: {code} {text}")]
    Reply {
        command: String,
        code: u16,
        text: String,
    },
    #[error("FTP: resposta inválida: {0}")]
    Protocol(String),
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
        let stream = timed(TcpStream::connect(addr)).await?;
        let peer = addr.ip();
        let (r, w) = stream.into_split();
        let mut c = Self {
            reader: BufReader::new(r),
            writer: w,
            peer,
        };
        c.expect("conexão", &[220]).await?;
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
            return Err(Error::Protocol("conexão fechada".into()));
        }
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
                    return Err(Error::Protocol("conexão fechada".into()));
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
        let complete = got < len; // o servidor fechou antes: arquivo inteiro lido
        drop(data);
        if complete {
            self.expect("RETR", &[226, 250]).await?;
        } else {
            // Interrompe; os servidores respondem 426/226/225 em ordens diferentes.
            timed(self.writer.write_all(b"ABOR\r\n")).await?;
            self.drain_abort().await?;
        }
        Ok(buf)
    }

    /// Lê o arquivo inteiro (só para arquivos pequenos).
    pub async fn read_all(&mut self, path: &str, max: usize) -> Result<Vec<u8>, Error> {
        self.read_range(path, 0, max).await
    }

    /// Consome as respostas do ABOR até a conexão de controle voltar a ficar em ordem.
    async fn drain_abort(&mut self) -> Result<(), Error> {
        // Pode vir: 426/451 (transferência abortada), 226 (transferência terminou antes) e/ou 225/226
        // (resposta do ABOR), em qualquer ordem; alguns servidores mandam só uma. Lê a primeira e o
        // que mais chegar logo em seguida.
        self.read_reply().await?;
        for _ in 0..2 {
            if !self.reply_pending().await {
                break;
            }
            self.read_reply().await?;
        }
        Ok(())
    }

    /// Há uma resposta chegando em pouco tempo?
    async fn reply_pending(&mut self) -> bool {
        matches!(
            tokio::time::timeout(Duration::from_millis(300), self.reader.fill_buf()).await,
            Ok(Ok(buf)) if !buf.is_empty()
        )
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
    use std::sync::Arc;
    use tokio::net::TcpListener;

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

    /// Servidor FTP simulado, com as manias de console: 230 direto no USER, PASV com 0.0.0.0,
    /// resposta multilinha, e só a 426 depois do ABOR.
    async fn fake_server(files: Arc<Vec<(&'static str, Vec<u8>)>>) -> SocketAddr {
        let ctrl = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = ctrl.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let (sock, _) = ctrl.accept().await.unwrap();
                let files = files.clone();
                tokio::spawn(async move {
                    let (r, mut w) = sock.into_split();
                    let mut r = BufReader::new(r);
                    w.write_all(b"220-Bem-vindo\r\n220 FTP pronto\r\n")
                        .await
                        .unwrap();
                    let mut data: Option<TcpListener> = None;
                    let mut rest = 0usize;
                    let mut line = String::new();
                    loop {
                        line.clear();
                        if r.read_line(&mut line).await.unwrap() == 0 {
                            return;
                        }
                        let line = line.trim_end().to_owned();
                        let (cmd, arg) = line.split_once(' ').unwrap_or((&line, ""));
                        match cmd {
                            "USER" => w.write_all(b"230 ok\r\n").await.unwrap(),
                            "TYPE" => w.write_all(b"200 ok\r\n").await.unwrap(),
                            "PASV" => {
                                let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
                                let p = l.local_addr().unwrap().port();
                                data = Some(l);
                                let msg = format!(
                                    "227 Entering Passive Mode (0,0,0,0,{},{})\r\n",
                                    p / 256,
                                    p % 256
                                );
                                w.write_all(msg.as_bytes()).await.unwrap();
                            }
                            "SIZE" => match files.iter().find(|(n, _)| *n == arg) {
                                Some((_, d)) => w
                                    .write_all(format!("213 {}\r\n", d.len()).as_bytes())
                                    .await
                                    .unwrap(),
                                None => w.write_all(b"550 nao existe\r\n").await.unwrap(),
                            },
                            "REST" => {
                                rest = arg.parse().unwrap();
                                w.write_all(b"350 ok\r\n").await.unwrap();
                            }
                            "CWD" if arg == "/" => w.write_all(b"250 ok\r\n").await.unwrap(),
                            "CWD" => w.write_all(b"550 nao existe\r\n").await.unwrap(),
                            "LIST" => {
                                let (mut d, _) = data.take().unwrap().accept().await.unwrap();
                                w.write_all(b"150 lista\r\n").await.unwrap();
                                let mut out = String::from(
                                    "drwxrwxrwx 1 root root 512 Jan 01 2026 .\r\n\
                                     drwxrwxrwx 1 root root 512 Jan 01 2026 ..\r\n",
                                );
                                for (n, f) in files.iter() {
                                    out += &format!(
                                        "-rw-rw-rw- 1 root root {} Jan 01 2026 {n}\r\n",
                                        f.len()
                                    );
                                }
                                out += "drwxrwxrwx 1 root root 512 Jan 01 2026 sub pasta\r\n";
                                d.write_all(out.as_bytes()).await.unwrap();
                                drop(d);
                                w.write_all(b"226 fim\r\n").await.unwrap();
                            }
                            "RETR" => {
                                let (mut d, _) = data.take().unwrap().accept().await.unwrap();
                                w.write_all(b"150 enviando\r\n").await.unwrap();
                                let f = &files.iter().find(|(n, _)| *n == arg).unwrap().1;
                                let ok = d.write_all(&f[rest.min(f.len())..]).await.is_ok();
                                rest = 0;
                                drop(d);
                                if ok {
                                    w.write_all(b"226 fim\r\n").await.unwrap();
                                }
                            }
                            "ABOR" => w.write_all(b"426 abortado\r\n").await.unwrap(),
                            "QUIT" => {
                                w.write_all(b"221 tchau\r\n").await.unwrap();
                                return;
                            }
                            _ => w.write_all(b"502 nao\r\n").await.unwrap(),
                        }
                    }
                });
            }
        });
        addr
    }

    #[tokio::test]
    async fn list_size_and_read() {
        let big: Vec<u8> = (0..4_000_000u32).map(|i| (i % 251) as u8).collect();
        let addr = fake_server(Arc::new(vec![
            ("small.txt", b"ola console".to_vec()),
            ("big.pkg", big.clone()),
        ]))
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
