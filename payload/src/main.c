// PKG2PS4 payload: servidor HTTP no PS4 que instala PKGs enviados pelo PC.

#include "ps4.h"

#include "log.h"
#include "server.h"

static ScePthread g_server_thread;

static void *server_thread(void *arg) {
  LOG("thread: iniciou");
  server_run(PKG2PS4_PORT);
  LOG("thread: server_run retornou");
  return NULL;
}

int _main(struct thread *td) {
  initKernel();
  initLibc();
  initNetwork();
  initPthread();
  initSysUtil();

  int jb = jailbreak();
  LOG("---- pkg2ps4 %s: _main (jailbreak=%d, fw=0x%x)", PAYLOAD_VERSION, jb, get_firmware());

  printf_notification("PKG2PS4 %s carregado\nporta %d", PAYLOAD_VERSION, PKG2PS4_PORT);
  LOG("main: notificação enviada");

  int rc = scePthreadCreate(&g_server_thread, NULL, server_thread, NULL, "pkg2ps4_server");
  LOG("main: scePthreadCreate=0x%x", rc);
  if (rc != 0) {
    printf_notification("PKG2PS4: falha ao iniciar o servidor (0x%x)", rc);
  }
  // Retorna logo para liberar o BinLoader; o servidor segue na thread.
  LOG("main: retornando");
  return 0;
}
