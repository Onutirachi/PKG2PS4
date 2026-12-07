# DLC só licença

Status: em andamento · Criada: 2026-12-07 11:36 (-03:00)
Parte da [v1](../20261206-1732-pkg2ps4-v1/spec.md) · Pesquisa de apoio: [research.md](../20261206-1732-pkg2ps4-v1/research.md)

## O quê e por quê
No teste da interface, a DLC só licença (tipo AL) foi recusada pelo console com 0x80990004,
enquanto o jogo e o patch instalaram. Esta spec descobre como instalar esse tipo de PKG e como
reconhecê-lo como instalado.

## Critérios de aceite
- DLC só licença instala pelo PC.
- A varredura do console reconhece a licença instalada.
- A interface explica o add-on sem nome e com "?" no PS4.

## Decisões
- 2026-12-07: teste da interface pelo usuário: Shadow of the Colossus jogo + patch ok; a DLC só licença
  (tipo AL, 131 KB) foi recusada com 0x80990004. Os parâmetros que mandamos são os mesmos de outros
  instaladores (ps4-webdav-client), e o PS Package Pusher desistiu desse caso. Hipótese a testar (T035):
  copiar o PKG por FTP para o console e instalar pelo caminho local
  (`sceBgftServiceIntDownloadRegisterTaskByStorageEx`), caminho que o ps4-webdav-client usa para arquivos
  locais. Até lá, DLC só licença mostra o aviso e não fica marcável para "Instalar tudo".
