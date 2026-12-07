# DLC só licença

Status: concluída · Criada: 2026-12-07 11:36 (-03:00)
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
  (Resolvido de outro jeito no T035: registrar como `PS4AC`; ver Decisões T035.)
- 2026-12-07 (T035): **DLC só licença (AL, 0x1C) vai registrada como `PS4AC`** (com `PS4AL` o console
  recusa com 0x80990004; a referência RPI também). O console baixa e grava **só a licença** em
  `/user/license` (`.idx`/`.rif`): sem pasta em `addcont`, sem linha no `addcont.db`, sem ícone; no PS4
  o add-on aparece sem nome e com "?" (só com o jogo instalado). O usuário achou que era defeito e o
  código chegou a ser desfeito, mas o **Package Installer do GoldHEN** com um AL nunca instalado
  (God of War Ragnarök Preorder Armor, com título e ícone no PKG) deixou exatamente o mesmo rastro:
  é o comportamento normal, e o código voltou. A dica do selo SÓ LICENÇA avisa disso. A varredura
  do console (`ps4::installed`) lê os `.idx` de licença: só de Title ID com jogo instalado (ou edição
  que ele aceita) e só quando há mais entradas que jogo + DLCs com pasta; cada rótulo a mais vira DLC
  instalada sem versão e sem tamanho, com o nome do PKG da biblioteca na aba No PS4. Também não deram
  certo: `sceBgftServiceIntDebugDownloadRegisterPkg` com `PS4AL` (0x80990006) e
  `sceAppInstUtilInstallByPackage` (não exportado no 11.00). Licença não some ao apagar o jogo (o PS4
  guarda licenças de jogos apagados), e o add-on não se apaga sozinho: só com o jogo inteiro.
  Não confirmado: o conteúdo liberado dentro de um jogo.
