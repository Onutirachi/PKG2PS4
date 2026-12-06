//! Servidor FTP simulado para testes, com as manias do FTP do GoldHEN: 230 direto no USER, PASV com
//! 0.0.0.0, banner de várias linhas, SIZE truncado em 32 bits, `.`/`..` no LIST, 426 quando o cliente
//! fecha a conexão de dados no meio e ABOR não implementado (502 atrasado).

use std::collections::BTreeSet;
use std::net::SocketAddr;
use std::sync::Arc;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

/// Arquivos por caminho absoluto (`/user/app/CUSA00001/app.pkg`); as pastas vêm dos caminhos.
pub struct FakeFs {
    files: Vec<(String, Vec<u8>)>,
}

impl FakeFs {
    fn file(&self, path: &str) -> Option<&Vec<u8>> {
        self.files.iter().find(|(p, _)| p == path).map(|(_, d)| d)
    }

    fn is_dir(&self, path: &str) -> bool {
        let prefix = if path == "/" {
            "/".to_owned()
        } else {
            format!("{path}/")
        };
        self.files.iter().any(|(p, _)| p.starts_with(&prefix))
    }

    /// Filhos diretos: (nome, é pasta, tamanho).
    fn children(&self, dir: &str) -> Vec<(String, bool, u64)> {
        let prefix = if dir == "/" {
            "/".to_owned()
        } else {
            format!("{dir}/")
        };
        let mut dirs = BTreeSet::new();
        let mut out = Vec::new();
        for (p, d) in &self.files {
            if let Some(rest) = p.strip_prefix(&prefix) {
                match rest.split_once('/') {
                    Some((sub, _)) => {
                        dirs.insert(sub.to_owned());
                    }
                    None => out.push((rest.to_owned(), false, d.len() as u64)),
                }
            }
        }
        out.extend(dirs.into_iter().map(|d| (d, true, 512)));
        out
    }
}

fn resolve(cwd: &str, arg: &str) -> String {
    let joined = if arg.starts_with('/') {
        arg.to_owned()
    } else {
        format!("{cwd}/{arg}")
    };
    let mut parts: Vec<&str> = Vec::new();
    for c in joined.split('/') {
        match c {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            c => parts.push(c),
        }
    }
    format!("/{}", parts.join("/"))
}

async fn say(w: &mut tokio::net::tcp::OwnedWriteHalf, msg: &str) {
    w.write_all(format!("{msg}\r\n").as_bytes()).await.unwrap();
}

pub async fn serve(files: Vec<(String, Vec<u8>)>) -> SocketAddr {
    let fs = Arc::new(FakeFs { files });
    let ctrl = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = ctrl.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (sock, _) = ctrl.accept().await.unwrap();
            let fs = fs.clone();
            tokio::spawn(async move {
                let (r, mut w) = sock.into_split();
                let mut r = BufReader::new(r);
                say(&mut w, "220-Bem-vindo").await;
                say(&mut w, "220 GoldHEN FTP server (simulado)").await;
                let mut data: Option<TcpListener> = None;
                let mut rest = 0usize;
                let mut cwd = "/".to_owned();
                let mut line = String::new();
                loop {
                    line.clear();
                    if r.read_line(&mut line).await.unwrap_or(0) == 0 {
                        return;
                    }
                    let line = line.trim_end().to_owned();
                    let (cmd, arg) = line.split_once(' ').unwrap_or((&line, ""));
                    match cmd {
                        "USER" => say(&mut w, "230 ok").await,
                        "TYPE" => say(&mut w, "200 ok").await,
                        "PASV" => {
                            let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
                            let p = l.local_addr().unwrap().port();
                            data = Some(l);
                            let msg = format!(
                                "227 Entering Passive Mode (0,0,0,0,{},{})",
                                p / 256,
                                p % 256
                            );
                            say(&mut w, &msg).await;
                        }
                        "CWD" => {
                            let p = resolve(&cwd, arg);
                            if fs.is_dir(&p) {
                                cwd = p;
                                say(&mut w, "250 ok").await;
                            } else {
                                say(&mut w, "550 nao existe").await;
                            }
                        }
                        "SIZE" => match fs.file(&resolve(&cwd, arg)) {
                            // Como o GoldHEN: truncado em 32 bits.
                            Some(d) => say(&mut w, &format!("213 {}", d.len() as u32)).await,
                            None => say(&mut w, "550 nao existe").await,
                        },
                        "REST" => {
                            rest = arg.parse().unwrap();
                            say(&mut w, "350 ok").await;
                        }
                        "LIST" => {
                            let (mut d, _) = data.take().unwrap().accept().await.unwrap();
                            say(&mut w, "150 lista").await;
                            let mut out = String::from(
                                "drwx------ 16 0 0 512 Dec  6 2026 .\r\n\
                                 drwxr-xr-x 21 0 0 512 Dec  6 2026 ..\r\n",
                            );
                            for (name, is_dir, size) in fs.children(&cwd) {
                                let perms = if is_dir { "drwx------" } else { "-rw-rw-rw-" };
                                out += &format!("{perms} 2 0 0 {size} Dec  6 2026 {name}\r\n");
                            }
                            d.write_all(out.as_bytes()).await.unwrap();
                            drop(d);
                            say(&mut w, "226 fim").await;
                        }
                        "RETR" => match fs.file(&resolve(&cwd, arg)) {
                            Some(f) => {
                                let (mut d, _) = data.take().unwrap().accept().await.unwrap();
                                say(&mut w, "150 enviando").await;
                                let ok = d.write_all(&f[rest.min(f.len())..]).await.is_ok();
                                rest = 0;
                                drop(d);
                                if ok {
                                    say(&mut w, "226 fim").await;
                                } else {
                                    say(&mut w, "426 Connection closed; transfer aborted.").await;
                                }
                            }
                            None => say(&mut w, "550 nao existe").await,
                        },
                        // Como o do GoldHEN: sem ABOR, e a resposta chega atrasada.
                        "ABOR" => {
                            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
                            say(&mut w, "502 Command not implemented.").await;
                        }
                        "QUIT" => {
                            say(&mut w, "221 tchau").await;
                            return;
                        }
                        _ => say(&mut w, "502 nao").await,
                    }
                }
            });
        }
    });
    addr
}
