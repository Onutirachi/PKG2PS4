//! Worker da fila: a cada volta aplica os pedidos do usuário, consulta o progresso no console e
//! começa o próximo item. Só um item começa ou transfere por vez; um pausado libera a vez.

use std::collections::HashMap;
use std::future::Future;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use pkg2ps4_pkg::{PkgFile, PkgKind, PkgPart, header};
use pkg2ps4_ps4::console::ResendPolicy;
use pkg2ps4_ps4::errors::describe_console_error;
use pkg2ps4_ps4::payload::{InstallRequest, PayloadClient, TaskOp, TaskProgress};
use pkg2ps4_text::{Localized, Text, text};

use crate::files::FileRegistry;
use crate::jobs::{Job, JobState, Queue, Save, UserRequest};
use crate::settings::Settings;

/// O console diz que a tarefa não existe.
pub const TASK_NOT_FOUND: u32 = 0x8099_0019;

/// Erro numa conversa com o console.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct ConsoleError {
    /// Código devolvido pelo console; `None` quando ele nem respondeu.
    pub code: Option<u32>,
    pub message: Text,
}

impl ConsoleError {
    pub fn offline(message: Text) -> Self {
        Self {
            code: None,
            message,
        }
    }
}

impl From<pkg2ps4_ps4::payload::Error> for ConsoleError {
    fn from(e: pkg2ps4_ps4::payload::Error) -> Self {
        Self {
            code: e.console_code(),
            message: e.text(),
        }
    }
}

fn no_ip() -> ConsoleError {
    ConsoleError::offline(text!(
        "IP do PS4 não configurado: informe em Configurações",
        "PS4 IP address not set: enter it in Settings"
    ))
}

/// O que o worker precisa do console (o real é [`Ps4Console`]; os testes usam um simulado).
pub trait Console: Send + Sync + 'static {
    /// Deixa o payload pronto, enviando-o se preciso. `report` recebe as etapas.
    fn ensure_ready(
        &self,
        report: &(dyn Fn(Text) + Send + Sync),
    ) -> impl Future<Output = Result<(), ConsoleError>> + Send;
    /// IP do PC na rede do console (para a URL do arquivo).
    fn local_ip(&self) -> Result<IpAddr, ConsoleError>;
    fn upload_icon(
        &self,
        content_id: &str,
        png: Vec<u8>,
    ) -> impl Future<Output = Result<String, ConsoleError>> + Send;
    fn install(
        &self,
        req: &InstallRequest,
    ) -> impl Future<Output = Result<i32, ConsoleError>> + Send;
    fn progress(
        &self,
        task_id: i32,
    ) -> impl Future<Output = Result<TaskProgress, ConsoleError>> + Send;
    fn task_op(
        &self,
        task_id: i32,
        op: TaskOp,
    ) -> impl Future<Output = Result<(), ConsoleError>> + Send;
}

/// Console real: nosso payload no PS4, no IP das configurações (lido a cada conversa: trocar o IP
/// vale na hora e começa do zero o que se sabia do console anterior).
pub struct Ps4Console {
    settings: Arc<Settings>,
    /// IP a que `client` e `policy` se referem.
    seen_ip: parking_lot::Mutex<Option<IpAddr>>,
    client: tokio::sync::Mutex<Option<PayloadClient>>,
    /// Quando o payload pode ser enviado (T025): guarda o que já se viu deste console.
    policy: tokio::sync::Mutex<ResendPolicy>,
}

impl Ps4Console {
    pub fn new(settings: Arc<Settings>) -> Self {
        Self {
            settings,
            seen_ip: parking_lot::Mutex::new(None),
            client: tokio::sync::Mutex::new(None),
            policy: tokio::sync::Mutex::new(ResendPolicy::default()),
        }
    }

    /// IP atual do console; se mudou, esquece o cliente e a política do anterior.
    async fn ip(&self) -> Result<IpAddr, ConsoleError> {
        let ip = self.settings.ps4_ip().ok_or_else(no_ip)?;
        let changed = {
            let mut seen = self.seen_ip.lock();
            let changed = *seen != Some(ip);
            *seen = Some(ip);
            changed
        };
        if changed {
            *self.client.lock().await = None;
            *self.policy.lock().await = ResendPolicy::default();
        }
        Ok(ip)
    }

    /// Cliente do payload já rodando (sem enviar nada ao BinLoader).
    async fn client(&self) -> Result<PayloadClient, ConsoleError> {
        let ip = self.ip().await?;
        let mut cached = self.client.lock().await;
        if let Some(c) = &*cached {
            return Ok(c.clone());
        }
        let wanted = pkg2ps4_ps4::binloader::PAYLOAD_VERSION.trim();
        let found = PayloadClient::discover(ip).await;
        let client = found
            .iter()
            .find(|(_, h)| h.version == wanted)
            .or(found.first())
            .map(|(c, _)| c.clone())
            .ok_or_else(|| {
                ConsoleError::offline(text!(
                    "o payload não está respondendo no console",
                    "the payload is not responding on the console"
                ))
            })?;
        self.policy.lock().await.answered();
        *cached = Some(client.clone());
        Ok(client)
    }

    /// Esquece o cliente quando ele para de responder (o payload pode voltar em outra porta).
    async fn check<T>(&self, r: Result<T, pkg2ps4_ps4::payload::Error>) -> Result<T, ConsoleError> {
        let r = r.map_err(ConsoleError::from);
        if matches!(&r, Err(e) if e.code.is_none()) {
            *self.client.lock().await = None;
        }
        r
    }
}

impl Console for Ps4Console {
    async fn ensure_ready(
        &self,
        report: &(dyn Fn(Text) + Send + Sync),
    ) -> Result<(), ConsoleError> {
        let ip = self.ip().await?;
        let mut policy = self.policy.lock().await;
        let client = pkg2ps4_ps4::console::ensure_payload(ip, false, &mut policy, report)
            .await
            .map_err(|e| {
                // Pode ter mudado de IP (T054): a descoberta confere.
                self.settings.console_unreachable();
                ConsoleError::offline(e.text())
            })?;
        *self.client.lock().await = Some(client);
        Ok(())
    }

    fn local_ip(&self) -> Result<IpAddr, ConsoleError> {
        let ip = self.settings.ps4_ip().ok_or_else(no_ip)?;
        pkg2ps4_ps4::console::local_ip_towards(ip).map_err(|e| {
            ConsoleError::offline(
                text!("sem rota até o console", "no route to the console")
                    .colon(&pkg2ps4_text::io(&e)),
            )
        })
    }

    async fn upload_icon(&self, content_id: &str, png: Vec<u8>) -> Result<String, ConsoleError> {
        let c = self.client().await?;
        self.check(c.upload_icon(content_id, png).await).await
    }

    async fn install(&self, req: &InstallRequest) -> Result<i32, ConsoleError> {
        let c = self.client().await?;
        self.check(c.install(req).await).await
    }

    async fn progress(&self, task_id: i32) -> Result<TaskProgress, ConsoleError> {
        let c = self.client().await?;
        self.check(c.progress(task_id).await).await
    }

    async fn task_op(&self, task_id: i32, op: TaskOp) -> Result<(), ConsoleError> {
        let c = self.client().await?;
        self.check(c.task_op(task_id, op).await).await
    }
}

/// Tipo de pacote para o BGFT e se é patch.
///
/// DLC só licença (AL) vai como `PS4AC`: com `PS4AL` o console recusa o registro (0x80990004); com
/// `PS4AC` ele baixa e grava a licença em `/user/license` (T035, conferido no 11.00).
pub fn install_params(file: &PkgFile) -> (&'static str, bool) {
    let h = &file.info.header;
    let is_patch = file.info.kind == PkgKind::Patch || h.has_patch_flags();
    let t = match h.content_type {
        header::CONTENT_TYPE_AC | header::CONTENT_TYPE_AL => "PS4AC",
        header::CONTENT_TYPE_DP => "PS4DP",
        _ => "PS4GD",
    };
    (t, is_patch)
}

#[derive(Debug, Clone)]
pub struct WorkerConfig {
    /// Porta do servidor de arquivos no PC.
    pub file_port: u16,
    /// Intervalo entre voltas.
    pub tick: Duration,
    /// Tempo com tudo recebido e nenhuma conexão aberta para dar o item como concluído.
    pub finish_grace: Duration,
    /// Espera antes de tentar de novo quando o console não responde.
    pub retry_after: Duration,
}

impl Default for WorkerConfig {
    fn default() -> Self {
        Self {
            file_port: 12860,
            tick: Duration::from_secs(1),
            finish_grace: Duration::from_secs(15),
            retry_after: Duration::from_secs(10),
        }
    }
}

/// Estado de acompanhamento que não vai para o disco.
#[derive(Default)]
struct Runtime {
    last_sent: Option<(u64, Instant)>,
    speed: f64,
    finished_since: Option<Instant>,
}

pub struct Worker<C: Console> {
    queue: Arc<Queue>,
    console: Arc<C>,
    files: Arc<FileRegistry>,
    config: WorkerConfig,
    runtime: HashMap<String, Runtime>,
    /// Não tentar falar com o console antes disso (ele não respondeu há pouco).
    backoff_until: Option<Instant>,
}

impl<C: Console> Worker<C> {
    /// Cria o worker e volta a servir os arquivos dos itens que já estavam no console (mesmo token,
    /// para a URL que o console tem continuar valendo).
    pub fn new(
        queue: Arc<Queue>,
        console: Arc<C>,
        files: Arc<FileRegistry>,
        config: WorkerConfig,
    ) -> Self {
        for job in queue.list() {
            if job.state.has_console_task() || job.state.is_active() {
                let parts = pkg2ps4_pkg::parts_on_disk(&job.path, job.size).unwrap_or_else(|e| {
                    tracing::warn!("partes de {} não encontradas: {e}", job.path.display());
                    vec![PkgPart {
                        path: job.path.clone(),
                        size: job.size,
                    }]
                });
                register_file(&files, &job, parts);
            }
        }
        Self {
            queue,
            console,
            files,
            config,
            runtime: HashMap::new(),
            backoff_until: None,
        }
    }

    /// Roda para sempre.
    pub async fn run(mut self) {
        loop {
            self.tick().await;
            tokio::select! {
                _ = tokio::time::sleep(self.config.tick) => {}
                _ = self.queue.notified() => {}
            }
        }
    }

    /// Uma volta: pedidos do usuário, progresso, próximo item.
    pub async fn tick(&mut self) {
        let jobs = self.queue.list();
        for job in jobs.iter().filter(|j| j.request.is_some()) {
            self.apply_request(job).await;
        }
        let jobs = self.queue.list();
        for job in jobs.iter().filter(|j| {
            matches!(j.state, JobState::Transferring | JobState::Installing) && j.request.is_none()
        }) {
            self.poll(job).await;
        }
        let jobs = self.queue.list();
        let busy = jobs.iter().any(|j| j.state.is_active());
        let waiting = self.backoff_until.is_some_and(|t| Instant::now() < t);
        if !busy && !waiting {
            if let Some(next) = jobs.iter().find(|j| j.state == JobState::Queued) {
                self.start(next).await;
            }
        }
        self.runtime
            .retain(|id, _| jobs.iter().any(|j| &j.id == id));
        self.queue.flush_if_due();
    }

    async fn apply_request(&mut self, job: &Job) {
        let Some(req) = job.request else { return };
        let id = &job.id;
        let Some(task_id) = job.task_id else {
            // Ainda não chegou ao console: só o cancelamento faz sentido.
            if req == UserRequest::Cancel && !matches!(job.state, JobState::Sending) {
                self.finish(id, JobState::Cancelled, None, None);
            }
            return;
        };
        let result = match req {
            UserRequest::Pause => self.console.task_op(task_id, TaskOp::Pause).await,
            UserRequest::Resume => self.console.task_op(task_id, TaskOp::Resume).await,
            UserRequest::Cancel => {
                let stop = self.console.task_op(task_id, TaskOp::Stop).await;
                match stop {
                    Ok(()) => self.console.task_op(task_id, TaskOp::Unregister).await,
                    Err(e) => Err(e),
                }
            }
        };
        let result = match result {
            // A tarefa já não existe: para cancelar, tanto faz.
            Err(e) if req == UserRequest::Cancel && e.code == Some(TASK_NOT_FOUND) => Ok(()),
            r => r,
        };
        match result {
            Ok(()) => match req {
                UserRequest::Pause => {
                    self.queue.update(id, Save::Now, |j| {
                        j.state = JobState::Paused;
                        j.request = None;
                        j.step = Text::default();
                    });
                }
                UserRequest::Resume => {
                    self.queue.update(id, Save::Now, |j| {
                        j.state = JobState::Transferring;
                        j.request = None;
                        j.step = Text::default();
                    });
                }
                UserRequest::Cancel => self.finish(id, JobState::Cancelled, None, None),
            },
            Err(e) if e.code.is_none() => {
                // Console fora do ar: o pedido fica guardado e é tentado de novo.
                self.queue.update(id, Save::Later, |j| {
                    j.step = text!(
                        "esperando o console para aplicar o pedido",
                        "waiting for the console to apply the request"
                    )
                    .colon(&e.message);
                });
            }
            Err(e) => {
                self.queue.update(id, Save::Now, |j| {
                    j.request = None;
                    j.step = text!(
                        "o console recusou o pedido",
                        "the console refused the request"
                    )
                    .colon(&e.message);
                });
            }
        }
    }

    async fn poll(&mut self, job: &Job) {
        let Some(task_id) = job.task_id else { return };
        let id = job.id.clone();
        let now = Instant::now();
        let stats = self.files.get(&job.file_token).map(|f| f.stats());
        let rt = self.runtime.entry(id.clone()).or_default();
        if let Some(s) = &stats {
            if let Some((sent, t)) = rt.last_sent {
                let dt = now.duration_since(t).as_secs_f64();
                if dt > 0.0 {
                    let inst = s.bytes_sent.saturating_sub(sent) as f64 / dt;
                    rt.speed = if rt.speed == 0.0 {
                        inst
                    } else {
                        rt.speed * 0.6 + inst * 0.4
                    };
                }
            }
            rt.last_sent = Some((s.bytes_sent, now));
        }
        let speed = rt.speed as u64;
        let pc_done = stats
            .as_ref()
            .map_or(job.progress.pc_done, |s| s.distinct_bytes);
        let pc_active = stats.as_ref().map_or(0, |s| s.active);

        match self.console.progress(task_id).await {
            Ok(p) if p.error_code != 0 => {
                let _ = self.console.task_op(task_id, TaskOp::Unregister).await;
                self.finish(
                    &id,
                    JobState::Failed,
                    Some(describe_console_error(p.error_code)),
                    Some(p.error_code),
                );
            }
            Ok(p) => {
                let finished = p.length_total > 0 && p.transferred_total >= p.length_total;
                let rt = self.runtime.entry(id.clone()).or_default();
                let done = if finished && pc_active == 0 {
                    let since = *rt.finished_since.get_or_insert(now);
                    now.duration_since(since) >= self.config.finish_grace
                } else {
                    rt.finished_since = None;
                    false
                };
                let percent = if p.length_total > 0 {
                    p.transferred_total as f64 * 100.0 / p.length_total as f64
                } else {
                    job.progress.percent
                };
                let state = if finished {
                    JobState::Installing
                } else {
                    JobState::Transferring
                };
                let save = if state != job.state || !job.step.is_empty() {
                    Save::Now
                } else {
                    Save::Later
                };
                self.queue.update(&id, save, |j| {
                    j.state = state;
                    j.step = Text::default();
                    j.progress.console_done = p.transferred_total;
                    j.progress.console_total = p.length_total;
                    j.progress.rest_sec = p.rest_sec_total;
                    j.progress.pc_done = pc_done;
                    j.progress.speed = speed;
                    j.progress.percent = percent;
                });
                if done {
                    self.finish(&id, JobState::Done, None, None);
                }
            }
            Err(e) if e.code == Some(TASK_NOT_FOUND) => {
                // A tarefa sumiu: se já tinha recebido tudo, terminou; senão, algo a removeu.
                let p = &job.progress;
                if p.console_total > 0 && p.console_done >= p.console_total {
                    self.finish(&id, JobState::Done, None, None);
                } else {
                    self.finish(
                        &id,
                        JobState::Failed,
                        Some(text!(
                            "a tarefa sumiu do console antes de terminar",
                            "the task disappeared from the console before finishing"
                        )),
                        Some(TASK_NOT_FOUND),
                    );
                }
            }
            Err(e) => {
                if e.code.is_none() {
                    self.try_reconnect().await;
                }
                self.queue.update(&id, Save::Later, |j| {
                    j.step =
                        text!("console sem resposta", "console not responding").colon(&e.message);
                    j.progress.pc_done = pc_done;
                    j.progress.speed = speed;
                });
            }
        }
    }

    /// Payload sem resposta: confere o console de novo. Quem decide se reenvia é a [`ResendPolicy`]
    /// (nunca com um payload respondendo, uma vez só quando nenhum responde).
    async fn try_reconnect(&mut self) {
        if self.backoff_until.is_some_and(|t| Instant::now() < t) {
            return;
        }
        self.backoff_until = Some(Instant::now() + self.config.retry_after);
        let _ = self.console.ensure_ready(&|_| {}).await;
    }

    async fn start(&mut self, job: &Job) {
        let id = job.id.clone();
        self.set_step(
            &id,
            JobState::Preparing,
            text!("preparando o console", "preparing the console"),
        );

        let queue = self.queue.clone();
        let report_id = id.clone();
        let report = move |msg: Text| {
            queue.update(&report_id, Save::Later, |j| j.step = msg);
        };
        if let Err(e) = self.console.ensure_ready(&report).await {
            self.wait_for_console(&id, &e);
            return;
        }

        let path = job.path.clone();
        let file = match tokio::task::spawn_blocking(move || PkgFile::open(&path)).await {
            Ok(Ok(f)) => f,
            Ok(Err(e)) => {
                return self.finish(
                    &id,
                    JobState::Failed,
                    Some(
                        text!("não foi possível ler o PKG", "could not read the PKG")
                            .colon(&e.text()),
                    ),
                    None,
                );
            }
            Err(e) => {
                return self.finish(&id, JobState::Failed, Some(Text::same(e.to_string())), None);
            }
        };
        let local_ip = match self.console.local_ip() {
            Ok(ip) => ip,
            Err(e) => return self.wait_for_console(&id, &e),
        };
        let served = register_file(&self.files, job, file.parts.clone());
        let url = format!(
            "http://{local_ip}:{}{}",
            self.config.file_port,
            served.url_path()
        );

        self.set_step(
            &id,
            JobState::Sending,
            text!(
                "enviando o pedido ao console",
                "sending the request to the console"
            ),
        );
        let icon = match file.info.icon.clone() {
            Some(png) => match self.console.upload_icon(file.info.content_id(), png).await {
                Ok(p) => Some(p),
                Err(e) => {
                    tracing::warn!("ícone de {} não enviado: {e}", job.content_id);
                    None
                }
            },
            None => None,
        };
        let (package_type, is_patch) = install_params(&file);
        let req = InstallRequest {
            url,
            content_id: file.info.content_id().to_owned(),
            title: job.title.clone(),
            package_type: package_type.to_owned(),
            is_patch,
            size: file.total_size(),
            icon,
        };
        match self.console.install(&req).await {
            Ok(task_id) => {
                self.queue.update(&id, Save::Now, |j| {
                    j.task_id = Some(task_id);
                    j.state = JobState::Transferring;
                    j.step = Text::default();
                    j.progress.console_total = req.size;
                });
            }
            Err(e) if e.code.is_none() => {
                self.files.remove(&job.file_token);
                self.wait_for_console(&id, &e);
            }
            Err(e) => {
                let code = e.code;
                self.finish(&id, JobState::Failed, Some(e.message), code);
            }
        }
    }

    fn set_step(&self, id: &str, state: JobState, step: Text) {
        self.queue.update(id, Save::Now, |j| {
            j.state = state;
            j.step = step;
            j.error = None;
            j.error_code = None;
        });
    }

    /// Console fora do ar ao começar: o item volta para a fila e a próxima tentativa espera um pouco.
    fn wait_for_console(&mut self, id: &str, e: &ConsoleError) {
        self.backoff_until = Some(Instant::now() + self.config.retry_after);
        self.queue.update(id, Save::Now, |j| {
            j.state = JobState::Queued;
            j.step = text!("esperando o console", "waiting for the console").colon(&e.message);
        });
    }

    fn finish(&mut self, id: &str, state: JobState, error: Option<Text>, code: Option<u32>) {
        let job = self.queue.update(id, Save::Now, |j| {
            j.state = state;
            j.request = None;
            j.step = Text::default();
            j.error = error;
            j.error_code = code;
            if state == JobState::Done {
                j.progress.percent = 100.0;
            }
        });
        if let Some(job) = job {
            if state == JobState::Failed {
                self.queue.log_failure(&job);
            }
            self.files.remove(&job.file_token);
        }
        self.runtime.remove(id);
    }
}

/// Serve o PKG do item (as partes juntas, se dividido) no token dele.
fn register_file(
    files: &FileRegistry,
    job: &Job,
    parts: Vec<PkgPart>,
) -> Arc<crate::files::ServedFile> {
    files.register_with_token(
        job.file_token.clone(),
        parts,
        &format!("{}.pkg", job.content_id),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::NewJob;
    use parking_lot::Mutex;
    use pkg2ps4_pkg::testing::{PkgBuilder, SfoBuilder};

    #[derive(Default)]
    struct FakeState {
        online: bool,
        next_task: i32,
        installs: Vec<InstallRequest>,
        tasks: HashMap<i32, TaskProgress>,
        ops: Vec<(i32, TaskOp)>,
        ensure_calls: u32,
        install_error: Option<u32>,
    }

    #[derive(Default)]
    struct FakeConsole(Mutex<FakeState>);

    impl FakeConsole {
        fn online() -> Arc<Self> {
            let c = Self::default();
            c.0.lock().online = true;
            c.0.lock().next_task = 100;
            Arc::new(c)
        }
        fn set(&self, task: i32, done: u64, total: u64) {
            let mut s = self.0.lock();
            let t = s.tasks.get_mut(&task).unwrap();
            t.transferred_total = done;
            t.length_total = total;
        }
        fn offline(&self) -> Result<(), ConsoleError> {
            if self.0.lock().online {
                Ok(())
            } else {
                Err(ConsoleError::offline(Text::same("sem resposta")))
            }
        }
    }

    impl Console for FakeConsole {
        async fn ensure_ready(
            &self,
            report: &(dyn Fn(Text) + Send + Sync),
        ) -> Result<(), ConsoleError> {
            self.0.lock().ensure_calls += 1;
            self.offline()?;
            report(Text::same("payload pronto"));
            Ok(())
        }
        fn local_ip(&self) -> Result<IpAddr, ConsoleError> {
            Ok("192.168.0.10".parse().unwrap())
        }
        async fn upload_icon(&self, cid: &str, _png: Vec<u8>) -> Result<String, ConsoleError> {
            self.offline()?;
            Ok(format!("/data/pkg2ps4/icons/{cid}.png"))
        }
        async fn install(&self, req: &InstallRequest) -> Result<i32, ConsoleError> {
            self.offline()?;
            let mut s = self.0.lock();
            if let Some(code) = s.install_error {
                return Err(ConsoleError {
                    code: Some(code),
                    message: describe_console_error(code),
                });
            }
            s.next_task += 1;
            let id = s.next_task;
            s.installs.push(req.clone());
            s.tasks.insert(
                id,
                TaskProgress {
                    task_id: id,
                    length_total: req.size,
                    ..Default::default()
                },
            );
            Ok(id)
        }
        async fn progress(&self, task_id: i32) -> Result<TaskProgress, ConsoleError> {
            self.offline()?;
            self.0
                .lock()
                .tasks
                .get(&task_id)
                .copied()
                .ok_or(ConsoleError {
                    code: Some(TASK_NOT_FOUND),
                    message: Text::same("tarefa não existe"),
                })
        }
        async fn task_op(&self, task_id: i32, op: TaskOp) -> Result<(), ConsoleError> {
            self.offline()?;
            let mut s = self.0.lock();
            s.ops.push((task_id, op));
            if op == TaskOp::Unregister {
                s.tasks.remove(&task_id);
            }
            Ok(())
        }
    }

    struct Setup {
        _dir: tempfile::TempDir,
        dir: std::path::PathBuf,
        queue: Arc<Queue>,
        console: Arc<FakeConsole>,
        files: Arc<FileRegistry>,
    }

    fn config() -> WorkerConfig {
        WorkerConfig {
            file_port: 12860,
            tick: Duration::from_millis(10),
            finish_grace: Duration::ZERO,
            retry_after: Duration::ZERO,
        }
    }

    fn setup() -> Setup {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_owned();
        Setup {
            queue: Arc::new(Queue::open(&path.join("queue.json")).unwrap()),
            console: FakeConsole::online(),
            files: FileRegistry::new(),
            dir: path,
            _dir: dir,
        }
    }

    impl Setup {
        fn worker(&self) -> Worker<FakeConsole> {
            Worker::new(
                self.queue.clone(),
                self.console.clone(),
                self.files.clone(),
                config(),
            )
        }

        /// Cria um PKG sintético e põe na fila.
        fn add(&self, name: &str, content_type: Option<u32>) -> Job {
            let cid = format!(
                "UP0001-CUSA0000{}_00-{:0>16}",
                name.len(),
                name.to_uppercase()
            );
            let sfo = SfoBuilder::new()
                .text("TITLE", &format!("Jogo  {name}"))
                .text("TITLE_ID", "CUSA00001")
                .text("CONTENT_ID", &cid)
                .text("CATEGORY", if content_type.is_some() { "ac" } else { "gd" })
                .text("VERSION", "01.00")
                .build();
            let mut b = PkgBuilder::new(&cid)
                .sfo(sfo)
                .icon(b"\x89PNG\r\n\x1a\nicone".to_vec())
                .body(4096);
            if let Some(t) = content_type {
                b = b.content_type(t);
            }
            let path = self.dir.join(format!("{name}.pkg"));
            std::fs::write(&path, b.build()).unwrap();
            let file = PkgFile::open(&path).unwrap();
            self.queue.add(NewJob::from_pkg(&file)).unwrap()
        }

        fn state(&self, id: &str) -> Job {
            self.queue.get(id).unwrap()
        }
    }

    #[tokio::test]
    async fn installs_and_finishes() {
        let s = setup();
        let job = s.add("a", None);
        assert_eq!(job.title, "Jogo a");
        let mut w = s.worker();
        w.tick().await;

        let j = s.state(&job.id);
        assert_eq!(j.state, JobState::Transferring);
        let task = j.task_id.unwrap();
        {
            let st = s.console.0.lock();
            let req = &st.installs[0];
            assert_eq!(req.package_type, "PS4GD");
            assert!(!req.is_patch);
            assert_eq!(req.title, "Jogo a");
            assert_eq!(req.size, job.size);
            assert!(req.icon.is_some());
            let served = s.files.get(&job.file_token).expect("arquivo servido");
            assert_eq!(
                req.url,
                format!("http://192.168.0.10:12860{}", served.url_path())
            );
        }

        s.console.set(task, job.size / 4, job.size);
        w.tick().await;
        let j = s.state(&job.id);
        assert_eq!(j.state, JobState::Transferring);
        assert!((j.progress.percent - 25.0).abs() < 0.01);

        s.console.set(task, job.size, job.size);
        w.tick().await;
        // Tudo recebido, nenhuma conexão aberta e carência zero: concluído.
        let j = s.state(&job.id);
        assert_eq!(j.state, JobState::Done);
        assert_eq!(j.progress.percent, 100.0);
        assert!(s.files.get(&job.file_token).is_none(), "parou de servir");
    }

    #[tokio::test]
    async fn finished_transfer_waits_grace_as_installing() {
        let s = setup();
        let job = s.add("a", None);
        let mut w = Worker::new(
            s.queue.clone(),
            s.console.clone(),
            s.files.clone(),
            WorkerConfig {
                finish_grace: Duration::from_secs(3600),
                ..config()
            },
        );
        w.tick().await;
        let task = s.state(&job.id).task_id.unwrap();
        s.console.set(task, job.size, job.size);
        w.tick().await;
        assert_eq!(s.state(&job.id).state, JobState::Installing);
    }

    #[tokio::test]
    async fn one_at_a_time_in_order() {
        let s = setup();
        let a = s.add("a", None);
        let b = s.add("bb", Some(header::CONTENT_TYPE_AC));
        let mut w = s.worker();
        w.tick().await;
        assert_eq!(s.state(&a.id).state, JobState::Transferring);
        assert_eq!(s.state(&b.id).state, JobState::Queued);

        let task = s.state(&a.id).task_id.unwrap();
        s.console.set(task, a.size, a.size);
        w.tick().await; // a conclui e b começa na mesma volta
        assert_eq!(s.state(&a.id).state, JobState::Done);
        assert_eq!(s.state(&b.id).state, JobState::Transferring);
        assert_eq!(s.console.0.lock().installs[1].package_type, "PS4AC");
    }

    #[tokio::test]
    async fn console_error_fails_and_unregisters() {
        let s = setup();
        let job = s.add("a", None);
        let mut w = s.worker();
        w.tick().await;
        let task = s.state(&job.id).task_id.unwrap();
        s.console.0.lock().tasks.get_mut(&task).unwrap().error_code = 0x8099_0085;
        w.tick().await;
        let j = s.state(&job.id);
        assert_eq!(j.state, JobState::Failed);
        assert_eq!(j.error_code, Some(0x8099_0085));
        let e = j.error.unwrap();
        assert!(e.pt.contains("espaço") && e.en.contains("space"), "{e:?}");
        assert!(s.console.0.lock().ops.contains(&(task, TaskOp::Unregister)));

        // Tentar de novo: nova tarefa no console, com outra URL.
        let retried = s.queue.retry(&job.id).unwrap();
        w.tick().await;
        let j = s.state(&job.id);
        assert_eq!(j.state, JobState::Transferring);
        assert_ne!(j.task_id, Some(task));
        let st = s.console.0.lock();
        assert_eq!(st.installs.len(), 2);
        let served = s.files.get(&retried.file_token).expect("URL nova servida");
        assert!(st.installs[1].url.ends_with(&served.url_path()));
        assert!(s.files.get(&job.file_token).is_none());
    }

    #[tokio::test]
    async fn install_refused_fails() {
        let s = setup();
        s.console.0.lock().install_error = Some(0x8099_0088);
        let job = s.add("a", None);
        s.worker().tick().await;
        let j = s.state(&job.id);
        assert_eq!(j.state, JobState::Failed);
        assert_eq!(j.error_code, Some(0x8099_0088));
        assert!(s.files.get(&job.file_token).is_none());
    }

    #[tokio::test]
    async fn pause_resume_cancel() {
        let s = setup();
        let job = s.add("a", None);
        let mut w = s.worker();
        w.tick().await;
        let task = s.state(&job.id).task_id.unwrap();

        s.queue.request(&job.id, UserRequest::Pause).unwrap();
        w.tick().await;
        assert_eq!(s.state(&job.id).state, JobState::Paused);

        s.queue.request(&job.id, UserRequest::Resume).unwrap();
        w.tick().await;
        assert_eq!(s.state(&job.id).state, JobState::Transferring);

        s.queue.request(&job.id, UserRequest::Cancel).unwrap();
        w.tick().await;
        let j = s.state(&job.id);
        assert_eq!(j.state, JobState::Cancelled);
        assert!(j.request.is_none());
        assert_eq!(
            s.console.0.lock().ops,
            [
                (task, TaskOp::Pause),
                (task, TaskOp::Resume),
                (task, TaskOp::Stop),
                (task, TaskOp::Unregister)
            ]
        );
        assert!(s.files.get(&job.file_token).is_none());
    }

    #[tokio::test]
    async fn paused_item_frees_the_queue() {
        let s = setup();
        let a = s.add("a", None);
        let b = s.add("bb", None);
        let mut w = s.worker();
        w.tick().await;
        s.queue.request(&a.id, UserRequest::Pause).unwrap();
        w.tick().await;
        assert_eq!(s.state(&a.id).state, JobState::Paused);
        assert_eq!(s.state(&b.id).state, JobState::Transferring);
    }

    #[tokio::test]
    async fn offline_console_keeps_item_queued() {
        let s = setup();
        s.console.0.lock().online = false;
        let job = s.add("a", None);
        let mut w = s.worker();
        w.tick().await;
        let j = s.state(&job.id);
        assert_eq!(j.state, JobState::Queued);
        assert!(j.step.pt.contains("esperando o console"), "{}", j.step);
        assert!(
            j.step.en.contains("waiting for the console"),
            "{}",
            j.step.en
        );

        s.console.0.lock().online = true;
        w.tick().await;
        assert_eq!(s.state(&job.id).state, JobState::Transferring);
    }

    #[tokio::test]
    async fn requests_wait_while_console_is_offline() {
        let s = setup();
        let job = s.add("a", None);
        let mut w = s.worker();
        w.tick().await;
        s.console.0.lock().online = false;
        s.queue.request(&job.id, UserRequest::Cancel).unwrap();
        w.tick().await;
        let j = s.state(&job.id);
        assert_eq!(j.state, JobState::Transferring);
        assert_eq!(j.request, Some(UserRequest::Cancel));

        s.console.0.lock().online = true;
        w.tick().await;
        assert_eq!(s.state(&job.id).state, JobState::Cancelled);
    }

    #[tokio::test]
    async fn lost_console_tries_to_reload_payload() {
        let s = setup();
        let job = s.add("a", None);
        let mut w = s.worker();
        w.tick().await;
        let calls = s.console.0.lock().ensure_calls;
        s.console.0.lock().online = false;
        w.tick().await;
        let j = s.state(&job.id);
        assert_eq!(j.state, JobState::Transferring);
        assert!(j.step.pt.contains("console sem resposta"), "{}", j.step);
        assert_eq!(s.console.0.lock().ensure_calls, calls + 1);
    }

    #[tokio::test]
    async fn vanished_task_after_full_transfer_is_done() {
        let s = setup();
        let a = s.add("a", None);
        let mut w = Worker::new(
            s.queue.clone(),
            s.console.clone(),
            s.files.clone(),
            WorkerConfig {
                finish_grace: Duration::from_secs(3600),
                ..config()
            },
        );
        w.tick().await;
        let task = s.state(&a.id).task_id.unwrap();
        s.console.set(task, a.size, a.size);
        w.tick().await;
        s.console.0.lock().tasks.remove(&task);
        w.tick().await;
        assert_eq!(s.state(&a.id).state, JobState::Done);

        // Sumiu no meio: falha.
        let b = s.add("bb", None);
        w.tick().await;
        let task = s.state(&b.id).task_id.unwrap();
        s.console.0.lock().tasks.remove(&task);
        w.tick().await;
        assert_eq!(s.state(&b.id).state, JobState::Failed);
    }

    #[tokio::test]
    async fn resumes_after_restart() {
        let s = setup();
        let job = s.add("a", None);
        {
            let mut w = s.worker();
            w.tick().await;
            s.queue.save();
        }
        let task = s.state(&job.id).task_id.unwrap();

        // "Reinicia" o servidor: fila lida do disco, registro de arquivos novo.
        let queue = Arc::new(Queue::open(&s.dir.join("queue.json")).unwrap());
        let files = FileRegistry::new();
        let mut w = Worker::new(queue.clone(), s.console.clone(), files.clone(), config());
        let served = files
            .get(&job.file_token)
            .expect("volta a servir com o mesmo token");
        assert_eq!(served.parts[0].path, job.path);

        s.console.set(task, job.size / 2, job.size);
        w.tick().await;
        let j = queue.get(&job.id).unwrap();
        assert_eq!(j.state, JobState::Transferring);
        assert!((j.progress.percent - 50.0).abs() < 0.01);
        assert_eq!(s.console.0.lock().installs.len(), 1, "não reinstala");
    }

    #[test]
    fn license_only_dlc_registers_as_ac() {
        // Com PS4AL o console recusa (0x80990004); com PS4AC instala a licença (T035).
        let dir = tempfile::tempdir().unwrap();
        let cid = "UP0001-CUSA00001_00-SOLICENCA0000001";
        let sfo = SfoBuilder::new()
            .text("CONTENT_ID", cid)
            .text("CATEGORY", "ac")
            .build();
        let pkg = PkgBuilder::new(cid)
            .sfo(sfo)
            .content_type(header::CONTENT_TYPE_AL)
            .build();
        let path = dir.path().join("lic.pkg");
        std::fs::write(&path, pkg).unwrap();
        let file = PkgFile::open(&path).unwrap();
        assert_eq!(file.info.kind, PkgKind::DlcLicense);
        assert_eq!(install_params(&file), ("PS4AC", false));
    }

    #[tokio::test]
    async fn split_pkg_is_served_as_one_file() {
        let s = setup();
        let cid = "UP0001-CUSA00002_00-SPLITGAME0000001";
        let sfo = SfoBuilder::new()
            .text("TITLE", "Dividido")
            .text("TITLE_ID", "CUSA00002")
            .text("CONTENT_ID", cid)
            .text("CATEGORY", "gd")
            .text("VERSION", "01.00")
            .build();
        let pkg = PkgBuilder::new(cid).sfo(sfo).body(8192).build();
        let cut = pkg.len() - 3000;
        let first = s.dir.join("Dividido_0.pkg");
        std::fs::write(&first, &pkg[..cut]).unwrap();
        std::fs::write(s.dir.join("Dividido_1.pkg"), &pkg[cut..]).unwrap();
        let file = PkgFile::open(&first).unwrap();
        assert!(file.is_split());
        let job = s.queue.add(NewJob::from_pkg(&file)).unwrap();
        assert_eq!(job.size, pkg.len() as u64);

        let mut w = s.worker();
        w.tick().await;
        assert_eq!(s.state(&job.id).state, JobState::Transferring);
        assert_eq!(s.console.0.lock().installs[0].size, job.size);
        let served = s.files.get(&job.file_token).expect("arquivo servido");
        assert_eq!((served.parts.len(), served.size), (2, job.size));
        s.queue.save();

        // ao reabrir, volta a servir as duas partes no mesmo token
        let queue = Arc::new(Queue::open(&s.dir.join("queue.json")).unwrap());
        let files = FileRegistry::new();
        let _w = Worker::new(queue, s.console.clone(), files.clone(), config());
        let served = files.get(&job.file_token).expect("volta a servir");
        assert_eq!((served.parts.len(), served.size), (2, job.size));
    }
}
