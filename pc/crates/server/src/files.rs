//! Servidor dos PKGs para o console: `GET/HEAD /pkg/{token}/{nome}` com Range correto.
//!
//! Cada arquivo servido ganha um token aleatório (não derivado do caminho). O registro guarda, por
//! arquivo, quais bytes já foram enviados (sem contar repetidos), para medir progresso e velocidade.
//!
//! PKG dividido (`_0.pkg`, `_1.pkg`…) é servido como um arquivo só: as partes ficam uma depois da
//! outra e um Range pode atravessá-las. O console recebe um PKG comum (spec, Decisões T034).

use std::collections::HashMap;
use std::io::SeekFrom;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use axum::Router;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use futures_util::StreamExt;
use parking_lot::Mutex;
use pkg2ps4_pkg::PkgPart;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio_util::io::ReaderStream;

use crate::coverage::Coverage;
use crate::range::{RangeSpec, parse_range};

const CHUNK: usize = 256 * 1024;

/// Um arquivo disponível para o console baixar.
#[derive(Debug)]
pub struct ServedFile {
    pub token: String,
    /// Partes em ordem; um arquivo comum tem uma só.
    pub parts: Vec<PkgPart>,
    /// Soma das partes.
    pub size: u64,
    /// Nome que aparece no fim da URL (só para leitura humana).
    pub url_name: String,
    stats: Mutex<Stats>,
}

#[derive(Debug, Default)]
struct Stats {
    coverage: Coverage,
    bytes_sent: u64,
    requests: u64,
    active: u32,
    last_activity: Option<Instant>,
}

/// Fotografia das estatísticas de um arquivo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStats {
    /// Bytes distintos já enviados ao console.
    pub distinct_bytes: u64,
    /// Total enviado, contando repetições.
    pub bytes_sent: u64,
    pub requests: u64,
    /// Conexões baixando agora.
    pub active: u32,
    pub last_activity: Option<Instant>,
}

impl ServedFile {
    /// Caminho relativo da URL: `/pkg/{token}/{nome}`.
    pub fn url_path(&self) -> String {
        format!("/pkg/{}/{}", self.token, self.url_name)
    }

    pub fn stats(&self) -> FileStats {
        let s = self.stats.lock();
        FileStats {
            distinct_bytes: s.coverage.total(),
            bytes_sent: s.bytes_sent,
            requests: s.requests,
            active: s.active,
            last_activity: s.last_activity,
        }
    }
}

/// Arquivos registrados, por token.
#[derive(Debug, Default)]
pub struct FileRegistry {
    files: Mutex<HashMap<String, Arc<ServedFile>>>,
}

impl FileRegistry {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Registra um arquivo (ou as partes de um PKG dividido) e devolve a entrada (com token novo).
    pub fn register(&self, parts: Vec<PkgPart>, url_name: &str) -> Arc<ServedFile> {
        let token = uuid::Uuid::new_v4().simple().to_string();
        self.register_with_token(token, parts, url_name)
    }

    /// Registra um arquivo inteiro de `size` bytes.
    pub fn register_single(&self, path: PathBuf, size: u64, url_name: &str) -> Arc<ServedFile> {
        self.register(vec![PkgPart { path, size }], url_name)
    }

    /// Registra com um token conhecido (ex.: restaurado do disco após reiniciar).
    pub fn register_with_token(
        &self,
        token: String,
        parts: Vec<PkgPart>,
        url_name: &str,
    ) -> Arc<ServedFile> {
        let file = Arc::new(ServedFile {
            token: token.clone(),
            size: parts.iter().map(|p| p.size).sum(),
            parts,
            url_name: sanitize_name(url_name),
            stats: Mutex::default(),
        });
        self.files.lock().insert(token, file.clone());
        file
    }

    pub fn get(&self, token: &str) -> Option<Arc<ServedFile>> {
        self.files.lock().get(token).cloned()
    }

    pub fn remove(&self, token: &str) -> Option<Arc<ServedFile>> {
        self.files.lock().remove(token)
    }
}

/// Deixa só caracteres seguros em URL.
fn sanitize_name(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .take(80)
        .collect();
    if s.is_empty() { "file.pkg".into() } else { s }
}

/// Rotas do servidor de arquivos.
pub fn router(registry: Arc<FileRegistry>) -> Router {
    Router::new()
        .route("/pkg/{token}/{name}", get(serve))
        .with_state(registry)
}

/// Mantém a contagem de conexões ativas enquanto o corpo está sendo enviado.
struct ActiveGuard(Arc<ServedFile>);

impl Drop for ActiveGuard {
    fn drop(&mut self) {
        let mut s = self.0.stats.lock();
        s.active = s.active.saturating_sub(1);
        s.last_activity = Some(Instant::now());
    }
}

async fn serve(
    State(registry): State<Arc<FileRegistry>>,
    Path((token, _name)): Path<(String, String)>,
    method: Method,
    headers: HeaderMap,
) -> Response {
    let Some(file) = registry.get(&token) else {
        tracing::warn!(%token, "pedido de arquivo desconhecido");
        return StatusCode::NOT_FOUND.into_response();
    };
    let range_header = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    let spec = parse_range(range_header, file.size);
    tracing::debug!(%token, ?range_header, ?spec, %method, "pedido de arquivo");

    let (status, start, len) = match spec {
        RangeSpec::Full => (StatusCode::OK, 0, file.size),
        RangeSpec::Partial { start, end } => (StatusCode::PARTIAL_CONTENT, start, end - start + 1),
        RangeSpec::Unsatisfiable => {
            return (
                StatusCode::RANGE_NOT_SATISFIABLE,
                [(header::CONTENT_RANGE, format!("bytes */{}", file.size))],
            )
                .into_response();
        }
    };

    let mut response_headers = HeaderMap::new();
    response_headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    response_headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    response_headers.insert(header::CONTENT_LENGTH, HeaderValue::from(len));
    if status == StatusCode::PARTIAL_CONTENT {
        let value = format!("bytes {}-{}/{}", start, start + len - 1, file.size);
        response_headers.insert(
            header::CONTENT_RANGE,
            HeaderValue::from_str(&value).unwrap(),
        );
    }
    {
        let mut s = file.stats.lock();
        s.requests += 1;
        s.last_activity = Some(Instant::now());
    }
    if method == Method::HEAD || len == 0 {
        return (status, response_headers).into_response();
    }

    // Abre já todas as partes do trecho pedido (poucas), para responder 404 antes de começar.
    let mut readers = Vec::new();
    for (path, offset, n) in segments(&file.parts, start, len) {
        let mut f = match tokio::fs::File::open(path).await {
            Ok(f) => f,
            Err(e) => {
                tracing::error!(path = %path.display(), "não foi possível abrir: {e}");
                return StatusCode::NOT_FOUND.into_response();
            }
        };
        if let Err(e) = f.seek(SeekFrom::Start(offset)).await {
            tracing::error!(path = %path.display(), "seek falhou: {e}");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
        readers.push(ReaderStream::with_capacity(f.take(n), CHUNK));
    }

    file.stats.lock().active += 1;
    let guard = ActiveGuard(file.clone());
    let mut pos = start;
    let stream = futures_util::stream::iter(readers)
        .flatten()
        .map(move |chunk| {
            if let Ok(bytes) = &chunk {
                let n = bytes.len() as u64;
                let mut s = guard.0.stats.lock();
                s.coverage.add(pos, pos + n);
                s.bytes_sent += n;
                s.last_activity = Some(Instant::now());
                pos += n;
            }
            chunk
        });
    (status, response_headers, Body::from_stream(stream)).into_response()
}

/// Divide o trecho `[start, start + len)` do arquivo lógico em (parte, posição nela, bytes).
fn segments(parts: &[PkgPart], start: u64, len: u64) -> Vec<(&std::path::Path, u64, u64)> {
    let end = start + len;
    let mut out = Vec::new();
    let mut base = 0;
    for p in parts {
        let (a, b) = (start.max(base), end.min(base + p.size));
        if a < b {
            out.push((p.path.as_path(), a - base, b - a));
        }
        base += p.size;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pattern(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i * 31 % 251) as u8).collect()
    }

    async fn setup(
        data: &[u8],
    ) -> (
        String,
        Arc<ServedFile>,
        Arc<FileRegistry>,
        tempfile::TempDir,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("jogo.pkg");
        std::fs::write(&path, data).unwrap();
        let registry = FileRegistry::new();
        let file = registry.register_single(path, data.len() as u64, "UP0001-CUSA12345_00-X Y.pkg");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = router(registry.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{addr}"), file, registry, dir)
    }

    async fn get(url: &str, range: Option<&str>) -> reqwest::Response {
        let mut req = reqwest::Client::new().get(url);
        if let Some(r) = range {
            req = req.header("Range", r);
        }
        req.send().await.unwrap()
    }

    #[tokio::test]
    async fn serves_full_and_ranges() {
        let data = pattern(1_000_000);
        let (base, file, _reg, _dir) = setup(&data).await;
        assert_eq!(file.url_name, "UP0001-CUSA12345_00-X_Y.pkg");
        let url = format!("{base}{}", file.url_path());

        let r = get(&url, None).await;
        assert_eq!(r.status(), 200);
        assert_eq!(r.headers()["accept-ranges"], "bytes");
        assert_eq!(r.headers()["content-length"], "1000000");
        assert_eq!(&r.bytes().await.unwrap()[..], &data[..]);

        let r = get(&url, Some("bytes=10880-11583")).await;
        assert_eq!(r.status(), 206);
        assert_eq!(r.headers()["content-range"], "bytes 10880-11583/1000000");
        assert_eq!(&r.bytes().await.unwrap()[..], &data[10880..=11583]);

        let r = get(&url, Some("bytes=999990-")).await;
        assert_eq!(r.status(), 206);
        assert_eq!(&r.bytes().await.unwrap()[..], &data[999_990..]);

        let r = get(&url, Some("bytes=-5")).await;
        assert_eq!(&r.bytes().await.unwrap()[..], &data[999_995..]);

        let r = get(&url, Some("bytes=1000000-")).await;
        assert_eq!(r.status(), 416);
        assert_eq!(r.headers()["content-range"], "bytes */1000000");

        // o console pode acrescentar query string
        let r = get(
            &format!("{url}?product=x&serviceIdForSharing=y"),
            Some("bytes=0-3"),
        )
        .await;
        assert_eq!(r.status(), 206);
        assert_eq!(&r.bytes().await.unwrap()[..], &data[..4]);
    }

    #[tokio::test]
    async fn head_and_unknown() {
        let data = pattern(1000);
        let (base, file, _reg, _dir) = setup(&data).await;
        let url = format!("{base}{}", file.url_path());
        let r = reqwest::Client::new().head(&url).send().await.unwrap();
        assert_eq!(r.status(), 200);
        assert_eq!(r.headers()["content-length"], "1000");
        assert!(r.bytes().await.unwrap().is_empty());
        let r = get(&format!("{base}/pkg/naoexiste/x.pkg"), None).await;
        assert_eq!(r.status(), 404);
    }

    #[tokio::test]
    async fn counts_distinct_bytes() {
        let data = pattern(100_000);
        let (base, file, registry, _dir) = setup(&data).await;
        let url = format!("{base}{}", file.url_path());
        for range in [
            "bytes=0-9999",
            "bytes=5000-19999",
            "bytes=0-9999",
            "bytes=50000-",
        ] {
            get(&url, Some(range)).await.bytes().await.unwrap();
        }
        let stats = file.stats();
        assert_eq!(stats.distinct_bytes, 20_000 + 50_000);
        assert_eq!(stats.bytes_sent, 10_000 + 15_000 + 10_000 + 50_000);
        assert_eq!(stats.requests, 4);
        assert_eq!(stats.active, 0);

        registry.remove(&file.token);
        assert_eq!(get(&url, None).await.status(), 404);
    }

    #[tokio::test]
    async fn parallel_downloads() {
        let data = pattern(2_000_000);
        let (base, file, _reg, _dir) = setup(&data).await;
        let url = format!("{base}{}", file.url_path());
        let parts = [
            (0, 499_999),
            (500_000, 999_999),
            (1_000_000, 1_499_999),
            (1_500_000, 1_999_999),
        ];
        let tasks: Vec<_> = parts
            .iter()
            .map(|&(a, b)| {
                let url = url.clone();
                tokio::spawn(async move {
                    get(&url, Some(&format!("bytes={a}-{b}")))
                        .await
                        .bytes()
                        .await
                        .unwrap()
                })
            })
            .collect();
        let mut joined = Vec::new();
        for t in tasks {
            joined.extend_from_slice(&t.await.unwrap());
        }
        assert_eq!(joined, data);
        assert_eq!(file.stats().distinct_bytes, 2_000_000);
    }

    /// Serve `data` dividido nos tamanhos dados (`JOGO_0.pkg`, `JOGO_1.pkg`…).
    async fn setup_split(
        data: &[u8],
        sizes: &[usize],
    ) -> (String, Arc<ServedFile>, tempfile::TempDir) {
        assert_eq!(sizes.iter().sum::<usize>(), data.len());
        let dir = tempfile::tempdir().unwrap();
        let mut parts = Vec::new();
        let mut at = 0;
        for (i, &n) in sizes.iter().enumerate() {
            let path = dir.path().join(format!("JOGO_{i}.pkg"));
            std::fs::write(&path, &data[at..at + n]).unwrap();
            parts.push(PkgPart {
                path,
                size: n as u64,
            });
            at += n;
        }
        let registry = FileRegistry::new();
        let file = registry.register(parts, "UP0001-CUSA12345_00-X.pkg");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = router(registry.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{addr}"), file, dir)
    }

    #[test]
    fn segments_cross_parts() {
        let p = |n: &str, size| PkgPart {
            path: PathBuf::from(n),
            size,
        };
        let parts = [p("a", 10), p("vazia", 0), p("b", 5), p("c", 10)];
        let seg = |s, l| {
            segments(&parts, s, l)
                .into_iter()
                .map(|(path, o, n)| (path.to_str().unwrap().to_owned(), o, n))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            seg(0, 25),
            [("a".into(), 0, 10), ("b".into(), 0, 5), ("c".into(), 0, 10)]
        );
        assert_eq!(
            seg(8, 10),
            [("a".into(), 8, 2), ("b".into(), 0, 5), ("c".into(), 0, 3)]
        );
        assert_eq!(seg(10, 5), [("b".into(), 0, 5)]);
        assert_eq!(seg(24, 1), [("c".into(), 9, 1)]);
    }

    #[tokio::test]
    async fn serves_split_pkg_as_one_file() {
        let data = pattern(1_000_000);
        let (base, file, dir) = setup_split(&data, &[400_000, 350_000, 250_000]).await;
        assert_eq!(file.size, 1_000_000);
        let url = format!("{base}{}", file.url_path());

        let r = get(&url, None).await;
        assert_eq!(r.status(), 200);
        assert_eq!(r.headers()["content-length"], "1000000");
        assert_eq!(&r.bytes().await.unwrap()[..], &data[..]);

        // atravessa as três partes
        let r = get(&url, Some("bytes=399990-750009")).await;
        assert_eq!(r.status(), 206);
        assert_eq!(r.headers()["content-range"], "bytes 399990-750009/1000000");
        assert_eq!(&r.bytes().await.unwrap()[..], &data[399_990..=750_009]);

        // exatamente na divisa
        let r = get(&url, Some("bytes=750000-750003")).await;
        assert_eq!(&r.bytes().await.unwrap()[..], &data[750_000..750_004]);
        let r = get(&url, Some("bytes=-10")).await;
        assert_eq!(&r.bytes().await.unwrap()[..], &data[999_990..]);
        let r = get(&url, Some("bytes=1000000-")).await;
        assert_eq!(r.status(), 416);

        // em paralelo, cada pedido pegando um pedaço de duas partes
        let tasks: Vec<_> = [(0, 449_999), (450_000, 799_999), (800_000, 999_999)]
            .into_iter()
            .map(|(a, b)| {
                let url = url.clone();
                tokio::spawn(async move {
                    get(&url, Some(&format!("bytes={a}-{b}")))
                        .await
                        .bytes()
                        .await
                        .unwrap()
                })
            })
            .collect();
        let mut joined = Vec::new();
        for t in tasks {
            joined.extend_from_slice(&t.await.unwrap());
        }
        assert_eq!(joined, data);
        assert_eq!(file.stats().distinct_bytes, 1_000_000);

        // parte sumiu do disco: 404 para o trecho que precisa dela
        std::fs::remove_file(dir.path().join("JOGO_2.pkg")).unwrap();
        assert_eq!(get(&url, Some("bytes=0-99")).await.status(), 206);
        assert_eq!(get(&url, Some("bytes=749990-750009")).await.status(), 404);
    }
}
