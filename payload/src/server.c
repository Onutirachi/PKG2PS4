// Servidor HTTP mínimo (T020): aceita uma conexão por vez e responde GET /health.

#include "ps4.h"

#include "log.h"
#include "server.h"

#define REQ_MAX 4096

static void send_all(int fd, const char *data, int len) {
  while (len > 0) {
    int n = sceNetSend(fd, data, len, 0);
    if (n <= 0) return;
    data += n;
    len -= n;
  }
}

static void respond(int fd, int status, const char *reason, const char *body) {
  char head[256];
  int body_len = (int)strlen(body);
  int n = snprintf(head, sizeof(head),
                   "HTTP/1.1 %d %s\r\n"
                   "Content-Type: application/json\r\n"
                   "Content-Length: %d\r\n"
                   "Connection: close\r\n\r\n",
                   status, reason, body_len);
  send_all(fd, head, n);
  send_all(fd, body, body_len);
}

static void handle(int fd) {
  char req[REQ_MAX + 1];
  int used = 0;
  // Lê até o fim do cabeçalho.
  while (used < REQ_MAX) {
    int n = sceNetRecv(fd, req + used, REQ_MAX - used, 0);
    if (n <= 0) return;
    used += n;
    req[used] = 0;
    if (strstr(req, "\r\n\r\n")) break;
  }
  req[used] = 0;

  char method[8] = {0};
  char path[256] = {0};
  if (sscanf(req, "%7s %255s", method, path) != 2) {
    respond(fd, 400, "Bad Request", "{\"ok\":false,\"error\":\"requisição inválida\"}");
    return;
  }
  if (strcmp(method, "GET") == 0 && strcmp(path, "/health") == 0) {
    char body[128];
    snprintf(body, sizeof(body), "{\"ok\":true,\"service\":\"pkg2ps4\",\"version\":\"%s\"}",
             PAYLOAD_VERSION);
    respond(fd, 200, "OK", body);
    return;
  }
  respond(fd, 404, "Not Found", "{\"ok\":false,\"error\":\"rota não encontrada\"}");
}

void server_run(int port) {
  int srv = sceNetSocket("pkg2ps4_listen", AF_INET, SOCK_STREAM, 0);
  LOG("server: socket=0x%x", srv);
  if (srv < 0) {
    printf_notification("PKG2PS4: erro ao criar socket");
    return;
  }
  struct sockaddr_in addr;
  memset(&addr, 0, sizeof(addr));
  addr.sin_len = sizeof(addr);
  addr.sin_family = AF_INET;
  addr.sin_port = htons(port);
  addr.sin_addr.s_addr = IN_ADDR_ANY;
  int brc = sceNetBind(srv, (struct sockaddr *)&addr, sizeof(addr));
  int lrc = brc < 0 ? -1 : sceNetListen(srv, 16);
  LOG("server: bind(%d)=0x%x listen=0x%x", port, brc, lrc);
  if (brc < 0 || lrc < 0) {
    printf_notification("PKG2PS4: porta %d ocupada", port);
    sceNetSocketClose(srv);
    return;
  }
  LOG("server: escutando");
  for (;;) {
    struct sockaddr_in client;
    unsigned int client_len = sizeof(client);
    int fd = sceNetAccept(srv, (struct sockaddr *)&client, &client_len);
    if (fd < 0) {
      LOG("server: accept=0x%x", fd);
      sceKernelUsleep(100 * 1000);
      continue;
    }
    LOG("server: conexão aceita fd=%d", fd);
    handle(fd);
    sceNetSocketClose(fd);
  }
}
