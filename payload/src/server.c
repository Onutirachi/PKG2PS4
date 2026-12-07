// Servidor HTTP do payload: rotas exatas, JSON, uma thread de escuta e várias de trabalho.
//
// Rotas:
//   GET  /health                -> {"ok":true,"service":"pkg2ps4","version":"x","fw":"11.00"}
//   POST /api/install           {url,content_id,title,package_type,is_patch,size,icon?}
//                               -> {"ok":true,"task_id":N}
//   POST /api/task/progress     {task_id} -> campos do progresso
//   POST /api/task/pause|resume|stop|unregister  {task_id}
//   POST /api/app/exists        {title_id} -> {"ok":true,"exists":bool,"size":N}
//   POST /api/storage           {} -> {"ok":true,"internal":{"total":N,"free":N},"external":{...}|null}
//   PUT  /api/icon/<content_id> corpo = PNG -> {"ok":true,"path":"..."}
//   POST /api/shutdown          encerra o servidor
// Erros: {"ok":false,"error":"texto","error_code":N} (error_code = código do sistema, sem sinal).

#include "ps4.h"

#include "install.h"
#include "json.h"
#include "log.h"
#include "server.h"

#define HEADER_MAX 8192
#define BODY_MAX (16 * 1024)
#define ICON_MAX (8 * 1024 * 1024)
#define ICON_DIR "/data/pkg2ps4"
#define ICON_SUBDIR ICON_DIR "/icons"
#define RECV_TIMEOUT_US (15 * 1000 * 1000)

#define SCE_NET_SO_SNDTIMEO 0x1005
#define SCE_NET_SO_RCVTIMEO 0x1006

static volatile int g_running = 1;
static int g_port;
static int g_listen_fd = -1;  // só a thread de escuta usa (depois de server_start)
static ScePthread g_workers[PKG2PS4_WORKERS];

typedef struct {
  int fd;
  char method[8];
  char path[160];
  long content_length;
  // cabeçalho + início do corpo já lidos
  char buf[HEADER_MAX + 1];
  int buf_len;
  int body_off;
  char body[BODY_MAX + 1];
  int body_len;
} request_t;

// ---------------------------------------------------------------- envio

static int send_all(int fd, const char *data, int len) {
  while (len > 0) {
    int n = sceNetSend(fd, data, len, 0);
    if (n <= 0) return -1;
    data += n;
    len -= n;
  }
  return 0;
}

static void respond(int fd, int status, const char *body) {
  const char *reason = status == 200 ? "OK"
                     : status == 400 ? "Bad Request"
                     : status == 404 ? "Not Found"
                     : status == 405 ? "Method Not Allowed"
                     : status == 413 ? "Payload Too Large"
                     : status == 503 ? "Service Unavailable"
                     : "Internal Server Error";
  char head[256];
  int body_len = (int)strlen(body);
  int n = snprintf(head, sizeof(head),
                   "HTTP/1.1 %d %s\r\n"
                   "Content-Type: application/json; charset=utf-8\r\n"
                   "Content-Length: %d\r\n"
                   "Connection: close\r\n\r\n",
                   status, reason, body_len);
  if (send_all(fd, head, n) == 0) send_all(fd, body, body_len);
}

static void respond_error(int fd, int status, const char *message, int code) {
  char body[384];
  char esc[256];
  if (json_escape(message, esc, sizeof(esc)) < 0) strcpy(esc, "erro");
  snprintf(body, sizeof(body), "{\"ok\":false,\"error\":\"%s\",\"error_code\":%u}", esc, (unsigned)code);
  respond(fd, status, body);
}

static void respond_ok(int fd) {
  respond(fd, 200, "{\"ok\":true}");
}

// ---------------------------------------------------------------- leitura

static int ieq_prefix(const char *s, const char *prefix) {
  for (; *prefix; s++, prefix++) {
    char a = *s, b = *prefix;
    if (a >= 'A' && a <= 'Z') a += 32;
    if (b >= 'A' && b <= 'Z') b += 32;
    if (a != b) return 0;
  }
  return 1;
}

// Lê e interpreta o cabeçalho. Retorna 0, ou o status HTTP de erro.
static int read_header(request_t *r) {
  r->buf_len = 0;
  r->body_off = -1;
  while (r->buf_len < HEADER_MAX) {
    int n = sceNetRecv(r->fd, r->buf + r->buf_len, HEADER_MAX - r->buf_len, 0);
    if (n <= 0) return -1;
    r->buf_len += n;
    r->buf[r->buf_len] = 0;
    char *end = strstr(r->buf, "\r\n\r\n");
    if (end) {
      r->body_off = (int)(end - r->buf) + 4;
      break;
    }
  }
  if (r->body_off < 0) return 413;

  char path[sizeof(r->path)];
  if (sscanf(r->buf, "%7s %159s", r->method, path) != 2) return 400;
  // ignora query string
  char *q = strchr(path, '?');
  if (q) *q = 0;
  strcpy(r->path, path);

  r->content_length = 0;
  for (char *line = strstr(r->buf, "\r\n"); line && line < r->buf + r->body_off; line = strstr(line + 2, "\r\n")) {
    if (ieq_prefix(line + 2, "content-length:")) {
      r->content_length = strtol(line + 2 + 15, NULL, 10);
      if (r->content_length < 0) return 400;
    }
  }
  return 0;
}

// Lê o corpo (pequeno) para r->body. Retorna 0 ou status de erro.
static int read_body(request_t *r) {
  if (r->content_length > BODY_MAX) return 413;
  int have = r->buf_len - r->body_off;
  if (have > r->content_length) have = (int)r->content_length;
  memcpy(r->body, r->buf + r->body_off, have);
  r->body_len = have;
  while (r->body_len < r->content_length) {
    int n = sceNetRecv(r->fd, r->body + r->body_len, (int)r->content_length - r->body_len, 0);
    if (n <= 0) return 400;
    r->body_len += n;
  }
  r->body[r->body_len] = 0;
  return 0;
}

// ---------------------------------------------------------------- rotas

static void route_health(request_t *r) {
  char fw[16] = "?";
  uint16_t v = get_firmware();  // ex.: 1100
  snprintf(fw, sizeof(fw), "%d.%02d", v / 100, v % 100);
  char body[160];
  snprintf(body, sizeof(body), "{\"ok\":true,\"service\":\"pkg2ps4\",\"version\":\"%s\",\"fw\":\"%s\"}",
           PAYLOAD_VERSION, fw);
  respond(r->fd, 200, body);
}

static int body_task_id(request_t *r, int *task_id) {
  long v;
  if (json_get_long(r->body, "task_id", &v) != 1) {
    respond_error(r->fd, 400, "task_id ausente", 0);
    return -1;
  }
  *task_id = (int)v;
  return 0;
}

typedef struct {
  char url[2048];
  char content_id[64];
  char title[600];
  char icon[256];
  char type[16];
} install_fields_t;

static void route_install(request_t *r) {
  install_fields_t *f = malloc(sizeof(install_fields_t));
  if (!f) {
    respond_error(r->fd, 500, "sem memória", 0);
    return;
  }
  long size = 0;
  int is_patch = 0;
  const char *body = r->body;

  if (json_get_string(body, "url", f->url, sizeof(f->url)) != 1 ||
      json_get_string(body, "content_id", f->content_id, sizeof(f->content_id)) != 1 ||
      json_get_string(body, "package_type", f->type, sizeof(f->type)) != 1 ||
      json_get_long(body, "size", &size) != 1) {
    respond_error(r->fd, 400, "campos obrigatórios: url, content_id, package_type, size", 0);
    free(f);
    return;
  }
  if (json_get_string(body, "title", f->title, sizeof(f->title)) != 1) strcpy(f->title, f->content_id);
  if (json_get_string(body, "icon", f->icon, sizeof(f->icon)) != 1) f->icon[0] = 0;
  json_get_bool(body, "is_patch", &is_patch);

  install_request_t req = {
      .url = f->url,
      .content_id = f->content_id,
      .title = f->title,
      .icon_path = f->icon,
      .package_type = f->type,
      .is_patch = is_patch,
      .size = (uint64_t)size,
  };
  int task_id = -1;
  int rc = install_start(&req, &task_id);
  if (rc != 0) {
    respond_error(r->fd, 200, "o console recusou a instalação", rc);
  } else {
    printf_notification("PKG2PS4: instalando\n%s", f->title);
    char out[64];
    snprintf(out, sizeof(out), "{\"ok\":true,\"task_id\":%d}", task_id);
    respond(r->fd, 200, out);
  }
  free(f);
}

static void route_progress(request_t *r) {
  int task_id;
  if (body_task_id(r, &task_id) < 0) return;
  install_progress_t p;
  int rc = install_progress(task_id, &p);
  if (rc != 0) {
    respond_error(r->fd, 200, "falha ao consultar o progresso", rc);
    return;
  }
  char out[512];
  snprintf(out, sizeof(out),
           "{\"ok\":true,\"task_id\":%d,\"bits\":%u,\"error_code\":%u,"
           "\"length\":%lu,\"transferred\":%lu,\"length_total\":%lu,\"transferred_total\":%lu,"
           "\"num_index\":%u,\"num_total\":%u,\"rest_sec\":%u,\"rest_sec_total\":%u,"
           "\"preparing_percent\":%d,\"local_copy_percent\":%d}",
           task_id, p.bits, (unsigned)p.error_result, (unsigned long)p.length,
           (unsigned long)p.transferred, (unsigned long)p.length_total,
           (unsigned long)p.transferred_total, p.num_index, p.num_total, p.rest_sec, p.rest_sec_total,
           p.preparing_percent, p.local_copy_percent);
  respond(r->fd, 200, out);
}

static void route_task_op(request_t *r, task_op_t op) {
  int task_id;
  if (body_task_id(r, &task_id) < 0) return;
  int rc = install_task_op(task_id, op);
  if (rc != 0) {
    respond_error(r->fd, 200, "o console recusou a operação", rc);
    return;
  }
  respond_ok(r->fd);
}

static void route_app_exists(request_t *r) {
  char title_id[16];
  if (json_get_string(r->body, "title_id", title_id, sizeof(title_id)) != 1) {
    respond_error(r->fd, 400, "title_id ausente", 0);
    return;
  }
  int exists = 0;
  uint64_t size = 0;
  int rc = install_app_exists(title_id, &exists, &size);
  if (rc != 0) {
    respond_error(r->fd, 200, "falha ao consultar o aplicativo", rc);
    return;
  }
  char out[96];
  snprintf(out, sizeof(out), "{\"ok\":true,\"exists\":%s,\"size\":%lu}", exists ? "true" : "false",
           (unsigned long)size);
  respond(r->fd, 200, out);
}

// statfs do FreeBSD 9 (syscall 396), que é o do PS4. Só os campos usados; o resto fica na folga.
typedef struct {
  uint32_t version;
  uint32_t type;
  uint64_t flags;
  uint64_t bsize;
  uint64_t iosize;
  uint64_t blocks;
  uint64_t bfree;
  int64_t bavail;
  uint8_t rest[512];  // f_files em diante (a struct inteira tem 472 bytes)
} statfs9_t;

// Escreve {"total":N,"free":N} em out, ou null se o volume não estiver montado.
// Livre = o que um usuário comum pode gravar (f_bavail), como o sistema mostra.
static void volume_json(const char *path, char *out, int cap) {
  statfs9_t st;
  memset(&st, 0, sizeof(st));
  int rc = syscall(396, path, &st);
  if (rc != 0 || st.bsize == 0 || st.blocks == 0) {
    snprintf(out, cap, "null");
    return;
  }
  uint64_t total = st.blocks * st.bsize;
  uint64_t avail = st.bavail > 0 ? (uint64_t)st.bavail * st.bsize : 0;
  snprintf(out, cap, "{\"total\":%lu,\"free\":%lu}", (unsigned long)total, (unsigned long)avail);
}

static void route_storage(request_t *r) {
  char in[96], ex[96], out[256];
  volume_json("/user", in, sizeof(in));
  volume_json("/mnt/ext0", ex, sizeof(ex));
  snprintf(out, sizeof(out), "{\"ok\":true,\"internal\":%s,\"external\":%s}", in, ex);
  respond(r->fd, 200, out);
}

static int valid_content_id(const char *s) {
  int n = 0;
  for (; *s; s++, n++) {
    char c = *s;
    if (!((c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') || (c >= '0' && c <= '9') || c == '-' || c == '_'))
      return 0;
  }
  return n > 0 && n <= 48;
}

// Grava o corpo (PNG) direto em arquivo, sem guardar em memória.
static void route_icon(request_t *r, const char *content_id) {
  if (!valid_content_id(content_id)) {
    respond_error(r->fd, 400, "content_id inválido", 0);
    return;
  }
  if (r->content_length <= 0 || r->content_length > ICON_MAX) {
    respond_error(r->fd, 413, "ícone vazio ou grande demais", 0);
    return;
  }
  mkdir(ICON_DIR, 0777);
  mkdir(ICON_SUBDIR, 0777);
  char path[128];
  snprintf(path, sizeof(path), ICON_SUBDIR "/%s.png", content_id);
  int out = open(path, O_WRONLY | O_CREAT | O_TRUNC, 0666);
  if (out < 0) {
    respond_error(r->fd, 500, "não foi possível gravar o ícone", out);
    return;
  }
  long remaining = r->content_length;
  int have = r->buf_len - r->body_off;
  if (have > remaining) have = (int)remaining;
  if (have > 0) write(out, r->buf + r->body_off, have);
  remaining -= have;
  while (remaining > 0) {
    int want = remaining > BODY_MAX ? BODY_MAX : (int)remaining;
    int n = sceNetRecv(r->fd, r->body, want, 0);
    if (n <= 0) break;
    write(out, r->body, n);
    remaining -= n;
  }
  close(out);
  if (remaining > 0) {
    unlink(path);
    respond_error(r->fd, 400, "ícone incompleto", 0);
    return;
  }
  char esc[160], body[224];
  json_escape(path, esc, sizeof(esc));
  snprintf(body, sizeof(body), "{\"ok\":true,\"path\":\"%s\"}", esc);
  respond(r->fd, 200, body);
}

static void poke_acceptor(void);

static void route_shutdown(request_t *r) {
  LOG("server: encerramento pedido");
  respond_ok(r->fd);
  g_running = 0;
  poke_acceptor();
  printf_notification("PKG2PS4 encerrado");
}

#define REPLY_ERROR(...)        \
  do {                          \
    respond_error(__VA_ARGS__); \
    return;                     \
  } while (0)

// Rotas POST. Sem tabela estática de ponteiros: o payload roda em endereço desconhecido e ponteiros
// gravados em dados não seriam corrigidos (ver build.sh). Por isso, comparação direta no código.
enum {
  R_NONE,
  R_INSTALL,
  R_PROGRESS,
  R_PAUSE,
  R_RESUME,
  R_STOP,
  R_UNREGISTER,
  R_EXISTS,
  R_STORAGE,
  R_SHUTDOWN
};

static int post_route(const char *p) {
  if (strcmp(p, "/api/install") == 0) return R_INSTALL;
  if (strcmp(p, "/api/task/progress") == 0) return R_PROGRESS;
  if (strcmp(p, "/api/task/pause") == 0) return R_PAUSE;
  if (strcmp(p, "/api/task/resume") == 0) return R_RESUME;
  if (strcmp(p, "/api/task/stop") == 0) return R_STOP;
  if (strcmp(p, "/api/task/unregister") == 0) return R_UNREGISTER;
  if (strcmp(p, "/api/app/exists") == 0) return R_EXISTS;
  if (strcmp(p, "/api/storage") == 0) return R_STORAGE;
  if (strcmp(p, "/api/shutdown") == 0) return R_SHUTDOWN;
  return R_NONE;
}

static void dispatch(request_t *r) {
  const char *p = r->path;

  if (strcmp(p, "/health") == 0) {
    if (strcmp(r->method, "GET") != 0) REPLY_ERROR(r->fd, 405, "use GET", 0);
    route_health(r);
    return;
  }
  if (strncmp(p, "/api/icon/", 10) == 0) {
    if (strcmp(r->method, "PUT") != 0) REPLY_ERROR(r->fd, 405, "use PUT", 0);
    LOG("server: PUT %s (%ld bytes)", p, r->content_length);
    route_icon(r, p + 10);
    return;
  }
  int route = post_route(p);
  if (route == R_NONE) REPLY_ERROR(r->fd, 404, "rota não encontrada", 0);
  if (strcmp(r->method, "POST") != 0) REPLY_ERROR(r->fd, 405, "use POST", 0);
  int st = read_body(r);
  if (st != 0) REPLY_ERROR(r->fd, st, "corpo inválido", 0);
  if (route != R_PROGRESS && route != R_STORAGE) LOG("server: POST %s %s", p, r->body);
  switch (route) {
    case R_INSTALL: route_install(r); break;
    case R_PROGRESS: route_progress(r); break;
    case R_PAUSE: route_task_op(r, TASK_PAUSE); break;
    case R_RESUME: route_task_op(r, TASK_RESUME); break;
    case R_STOP: route_task_op(r, TASK_STOP); break;
    case R_UNREGISTER: route_task_op(r, TASK_UNREGISTER); break;
    case R_EXISTS: route_app_exists(r); break;
    case R_STORAGE: route_storage(r); break;
    case R_SHUTDOWN: route_shutdown(r); break;
  }
}

static void handle(request_t *r) {
  int to = RECV_TIMEOUT_US;
  sceNetSetsockopt(r->fd, SOL_SOCKET, SCE_NET_SO_RCVTIMEO, &to, sizeof(to));
  sceNetSetsockopt(r->fd, SOL_SOCKET, SCE_NET_SO_SNDTIMEO, &to, sizeof(to));
  int st = read_header(r);
  if (st > 0) {
    respond_error(r->fd, st, "requisição inválida", 0);
    return;
  }
  if (st < 0) return;
  dispatch(r);
}

// ---------------------------------------------------------------- socket de escuta

static int open_listener(int port) {
  int fd = sceNetSocket("pkg2ps4_listen", AF_INET, SOCK_STREAM, 0);
  if (fd < 0) {
    LOG("server: socket=0x%x", fd);
    return fd;
  }
  // Reabrir a porta logo depois de fechar: conexões em TIME_WAIT não podem bloquear o bind. Não deixa
  // duas escutas na mesma porta (sem SO_REUSEPORT), então a busca da porta livre segue valendo.
  int one = 1;
  int rrc = sceNetSetsockopt(fd, SOL_SOCKET, SCE_NET_SO_REUSEADDR, &one, sizeof(one));
  if (rrc < 0) LOG("server: SO_REUSEADDR=0x%x", rrc);
  struct sockaddr_in addr;
  memset(&addr, 0, sizeof(addr));
  addr.sin_len = sizeof(addr);
  addr.sin_family = AF_INET;
  addr.sin_port = htons(port);
  addr.sin_addr.s_addr = IN_ADDR_ANY;
  int brc = sceNetBind(fd, (struct sockaddr *)&addr, sizeof(addr));
  int lrc = brc < 0 ? -1 : sceNetListen(fd, 32);
  LOG("server: bind(%d)=0x%x listen=0x%x", port, brc, lrc);
  if (brc < 0 || lrc < 0) {
    sceNetSocketClose(fd);
    return -1;
  }
  return fd;
}

// ---------------------------------------------------------------- aceitação e threads
//
// Uma thread só (a de escuta) chama accept e é a única dona do socket de escuta; as threads de
// trabalho pegam as conexões de uma fila curta. Antes as 4 threads aceitavam no mesmo socket: quando
// uma o refazia, as outras presas no accept o mantinham escutando (sceNetSocketAbort não as acorda
// com certeza, conferido no console) e o bind novo dava EADDRINUSE por minutos (T036).

#define CONN_QUEUE 32

static ScePthread g_acceptor;
static ScePthreadMutex g_queue_lock;
static int g_queue[CONN_QUEUE];
static int g_queue_head;
static int g_queue_len;

static int queue_push(int fd) {
  int ok = 0;
  scePthreadMutexLock(&g_queue_lock);
  if (g_queue_len < CONN_QUEUE) {
    g_queue[(g_queue_head + g_queue_len) % CONN_QUEUE] = fd;
    g_queue_len++;
    ok = 1;
  }
  scePthreadMutexUnlock(&g_queue_lock);
  return ok;
}

static int queue_pop(void) {
  int fd = -1;
  scePthreadMutexLock(&g_queue_lock);
  if (g_queue_len > 0) {
    fd = g_queue[g_queue_head];
    g_queue_head = (g_queue_head + 1) % CONN_QUEUE;
    g_queue_len--;
  }
  scePthreadMutexUnlock(&g_queue_lock);
  return fd;
}

// Acorda a thread de escuta com uma conexão a nós mesmos (no encerramento: ela vê g_running = 0).
static void poke_acceptor(void) {
  int fd = sceNetSocket("pkg2ps4_poke", AF_INET, SOCK_STREAM, 0);
  if (fd < 0) return;
  struct sockaddr_in addr;
  memset(&addr, 0, sizeof(addr));
  addr.sin_len = sizeof(addr);
  addr.sin_family = AF_INET;
  addr.sin_port = htons(g_port);
  addr.sin_addr.s_addr = 0x0100007f;  // 127.0.0.1 em ordem de rede
  int rc = sceNetConnect(fd, (struct sockaddr *)&addr, sizeof(addr));
  LOG("server: conexão para acordar a escuta=0x%x", rc);
  sceNetSocketClose(fd);
}

static void *acceptor(void *arg) {
  int failures = 0;
  while (g_running) {
    if (g_listen_fd < 0) {
      sceKernelUsleep(500 * 1000);
      if (!g_running) break;
      g_listen_fd = open_listener(g_port);
      if (g_listen_fd >= 0) LOG("server: socket de escuta refeito fd=%d", g_listen_fd);
      continue;
    }
    struct sockaddr_in client;
    unsigned int client_len = sizeof(client);
    int cfd = sceNetAccept(g_listen_fd, (struct sockaddr *)&client, &client_len);
    if (!g_running) {
      if (cfd >= 0) sceNetSocketClose(cfd);
      break;
    }
    if (cfd < 0) {
      failures++;
      LOG("server: accept=0x%x (falha %d)", cfd, failures);
      sceKernelUsleep(200 * 1000);
      if (failures >= 3) {
        // Ninguém mais usa o socket: fechar libera a porta na hora (TIME_WAIT: SO_REUSEADDR).
        sceNetSocketClose(g_listen_fd);
        g_listen_fd = open_listener(g_port);
        LOG("server: socket de escuta refeito fd=%d", g_listen_fd);
        failures = 0;
      }
      continue;
    }
    failures = 0;
    if (!queue_push(cfd)) {
      LOG("server: fila de conexões cheia, conexão recusada");
      sceNetSocketClose(cfd);
    }
  }
  if (g_listen_fd >= 0) {
    sceNetSocketClose(g_listen_fd);
    g_listen_fd = -1;
  }
  LOG("server: escuta encerrada");
  return NULL;
}

static void *worker(void *arg) {
  // Buffers grandes no heap: a pilha das threads do sistema é pequena.
  request_t *r = malloc(sizeof(request_t));
  if (!r) return NULL;
  while (g_running) {
    int cfd = queue_pop();
    if (cfd < 0) {
      sceKernelUsleep(10 * 1000);
      continue;
    }
    r->content_length = 0;
    r->body_len = 0;
    r->fd = cfd;
    handle(r);
    sceNetSocketClose(cfd);
  }
  // Conexões que ficaram na fila no encerramento.
  for (int fd; (fd = queue_pop()) >= 0;) sceNetSocketClose(fd);
  free(r);
  return NULL;
}

int server_start(void) {
  scePthreadMutexInit(&g_queue_lock, NULL, "pkg2ps4_queue");
  // Uma instância antiga travada pode estar segurando a porta: tenta as seguintes.
  for (int i = 0; i < PKG2PS4_PORT_COUNT && g_listen_fd < 0; i++) {
    g_port = PKG2PS4_PORT + i;
    g_listen_fd = open_listener(g_port);
  }
  if (g_listen_fd < 0) return -1;
  int rc = scePthreadCreate(&g_acceptor, NULL, acceptor, NULL, "pkg2ps4_accept");
  LOG("server: thread de escuta rc=0x%x", rc);
  if (rc != 0) {
    sceNetSocketClose(g_listen_fd);
    g_listen_fd = -1;
    return -1;
  }
  for (int i = 0; i < PKG2PS4_WORKERS; i++) {
    char name[32];
    snprintf(name, sizeof(name), "pkg2ps4_worker%d", i);
    rc = scePthreadCreate(&g_workers[i], NULL, worker, NULL, name);
    LOG("server: thread %d rc=0x%x", i, rc);
  }
  return g_port;
}
