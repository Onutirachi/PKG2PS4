#pragma once

// Porta principal; se estiver ocupada (instância antiga travada), usa as seguintes.
// O PC procura o payload em todas elas (pc/crates/ps4: PAYLOAD_PORTS).
#define PKG2PS4_PORT 12850
#define PKG2PS4_PORT_COUNT 4
#define PKG2PS4_WORKERS 4

// Abre a porta e inicia as threads do servidor. Retorna a porta usada, ou -1 se todas estiverem
// ocupadas ou houver erro.
int server_start(void);
