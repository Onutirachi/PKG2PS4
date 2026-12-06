// PKG2PS4 payload: servidor HTTP no PS4 que instala PKGs enviados pelo PC.

#include "ps4.h"

#include "install.h"
#include "log.h"
#include "server.h"

int _main(struct thread *td) {
  initKernel();
  initLibc();
  initNetwork();
  initPthread();
  initSysUtil();

  int jb = jailbreak();
  log_rotate();
  LOG("---- pkg2ps4 %s: _main (jailbreak=%d, fw=%d)", PAYLOAD_VERSION, jb, get_firmware());

  install_setup();
  int port = server_start();
  if (port < 0) {
    printf_notification("PKG2PS4: portas %d-%d ocupadas\nreinicie o PS4", PKG2PS4_PORT,
                        PKG2PS4_PORT + PKG2PS4_PORT_COUNT - 1);
    LOG("main: servidor não iniciou; saindo");
    return 0;
  }
  printf_notification("PKG2PS4 %s carregado\nporta %d", PAYLOAD_VERSION, port);
  LOG("main: pronto");
  // Retorna para liberar o BinLoader; o servidor segue nas threads.
  return 0;
}
