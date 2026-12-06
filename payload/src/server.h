#pragma once

#define PKG2PS4_PORT 12850

// Laço do servidor HTTP. Só retorna se não conseguir escutar na porta.
void server_run(int port);
