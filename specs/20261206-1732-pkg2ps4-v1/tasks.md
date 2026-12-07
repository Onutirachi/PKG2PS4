# Tarefas — PKG2PS4 v1

Legenda: `[PS4]` = precisa do console e de você (teste em primeiro plano).
A ordem ataca primeiro o maior risco (payload no console) e o que dá para testar sem hardware.

## Fase 0 — Base
- [x] T001 Workspace Rust em `pc/` (crates `pkg`, `ps4`, `server`, binário `pkg2ps4`), lints, `cargo test` rodando.
- [x] T002 Estrutura de `payload/` (Scene-Collective ps4-payload-sdk fixado em 3b20550) e build:
      `payload/build.sh` (Linux) e `payload/build-remote.sh` (do Windows, compila na máquina Linux por SSH
      e publica o .bin em `pc/crates/ps4/payload/`).

## Fase 1 — Leitura de PKG (sem hardware)
- [x] T010 Parser do cabeçalho e da entry table (leitura por seek, nunca o arquivo inteiro).
- [x] T011 Parser PARAM.SFO (utf8, utf8-special, int32; TITLE localizado).
- [x] T012 Extração do icon0.png; tipo (jogo/update/DLC/DLC só licença); PKG dividido agrupado.
- [x] T013 Testes com PKGs sintéticos gerados no teste + CLI `pkg2ps4 inspect <arquivo>`.
- [x] T014 Validar com seus PKGs reais (rodo eu, só preciso da pasta).

## Fase 2 — Payload mínimo `[PS4]`
- [x] T020 Payload "olá": notificação no PS4 + `GET /health` na porta 12850; envio ao BinLoader pela CLI
      (`pkg2ps4 payload send`); log em `/data/pkg2ps4-payload.log`. `[PS4]` validado no 11.00.
- [x] T021 Servidor HTTP do payload: roteamento exato, JSON escapado, multithread, proteção contra dupla
      execução, `/api/shutdown`, refazer socket quando cair. Log com limite de tamanho (sem uma linha por
      conexão).
- [x] T022 `/api/install` (BGFT: jogo, DLC, patch) com metadados vindos do PC; `/api/task/progress`;
      pause/resume/stop/unregister; `/api/app/exists`.
- [x] T023 Teste de instalação real pela CLI (`pkg2ps4 install <arquivo>`) com servidor de arquivos simples. `[PS4]` — DLC ok; CoD BO2 (32,5 GB) ok, % do console = % do PC = barra do PS4. O sinal de fim pelo console ficou sem medir (payload caiu, research §10): medir na próxima instalação.
- [x] T024 Teste de rest mode: payload continua vivo? reconecta? `[PS4]` — vivo e respondendo depois de
      acordar, sem reenvio (research §12). No repouso o console sai da rede.

## Fase 3 — Servidor de arquivos e orquestração (PC)
- [x] T030 Servidor de arquivos: Range completo, HEAD, 416, query string ignorada, tokens aleatórios,
      contagem de bytes por intervalos distintos. Testes.
- [x] T031 Cliente do payload + envio ao BinLoader + códigos de erro BGFT em português. Testes com payload
      simulado. (`ps4::payload`, `ps4::binloader`, `ps4::errors`; `ensure_payload_on` com portas
      escolhidas e testes de ponta a ponta com BinLoader e payload simulados. Spec, Decisões T031.)
- [x] T032 Fila e máquina de estados das tarefas; persistência em disco; retomada após reiniciar o servidor.
      (`server::jobs` + `server::worker`, testado com console simulado.)
- [x] T033 Consulta de progresso no console (1 s) + progresso do lado do PC; eventos SSE.
      (`server::api` + `pkg2ps4 serve`; testado com SSE real e fumaça no Linux.)

## Fase 4 — Biblioteca e instalado
- [x] T040 Pastas da biblioteca: varredura, cache de metadados e ícones, atualização incremental.
      (`server::library` + rotas `/api/library/*` + evento SSE `library` + `pkg2ps4 library <pastas>`;
      pasta real com 42 PKGs: 0,05 s lendo tudo, 0,00 s do cache; downloads em andamento aparecem com
      erro próprio, research §15.)
- [x] T041 Cliente FTP mínimo (PASV, LIST, SIZE, RETR parcial, ABOR) tolerante às manias do FTPS4.
      Testes com servidor FTP simulado. (`ps4::ftp` + `pkg2ps4 ftp ls|size|get`; validado no console, research §9.)
- [x] T042 Varredura do instalado (interno + externo): app/patch/addcont, param.sfo dos .pkg instalados,
      ícones do appmeta, app.db/addcont.db só leitura. `[PS4]` para validar.
      (`ps4::installed` + `pkg2ps4 installed`: 27 itens em 4,2 s com a rede ociosa. No servidor:
      `server::installed` varre ao abrir, a pedido, ao concluir item e a cada 10 min, nunca com a fila
      ocupada; `GET /api/installed`, `POST /api/installed/scan`, evento SSE `installed`; alimenta
      `set_installed_bases`. Validado no console: 28 itens em ~4 s, payload vivo depois (research §14).)
- [x] T043 Comparação biblioteca × instalado (selos: novo, instalado, update, mais novo, base ausente).
      (`server::compare` + `GET /api/library/badges` + `badges` no snapshot e evento SSE `badges`;
      biblioteca real × console conferida, research §16.)

## Fase 5 — Interface
- [x] T050 Layout: abas Biblioteca / Fila / No PS4 / Configurações; blocos com ícone e nome no estilo PS4;
      um bloco por jogo (Title ID) com updates e DLCs aninhados embaixo. A aba No PS4 usa o `installed`
      do SSE; falta servir os ícones do instalado (`icon_path`, via FTP, com cache no PC).
      (`pc/crates/server/ui/` + `server::ui`; ícones do instalado baixados pela varredura em
      `installed-icons/`, rota `/api/installed/icons/`. Conferido com a biblioteca real × console por
      prints do Edge headless; a Fila com um IP falso.)
- [x] T051 Fila com progresso ao vivo (SSE), ações por item, reconexão automática do SSE.
      (Botões por estado; `Queue::retry` + `POST /api/jobs/{id}/retry`; SSE com `ping` a cada 15 s e `ui`
      no `snapshot`; reconexão própria da página. Conferido com servidor de teste e Edge headless por CDP:
      cair → "reconectando", voltar → reconecta e recarrega se a interface mudou; cliques reais em Tentar
      de novo e Tirar. Falta o uso com o console de verdade, no T060.)
- [x] T052 Configurações: IP do PS4, pastas, testar conexão, acesso pela rede (sem PIN, decisão do usuário).
      (`server::settings` + `settings.json`; `GET/POST /api/settings`, `POST /api/settings/test`; evento
      SSE `settings`; filtro de acesso pela rede. Testado contra o console (.200: console, payload 0.2.1 e
      FTP ok), da máquina Linux pela rede e com Edge headless por CDP.)
- [x] T053 Diálogo nativo "adicionar arquivos" (só no próprio PC).
      (`server::dialog` com `rfd` + `POST /api/library/pick`, botões só no próprio PC; a janela em primeiro
      plano é a dona do diálogo, que assim abre na frente do navegador. Validado pelo usuário no Windows.)

## Fase 6 — Fechamento
- [x] T060 Teste de aceite completo (critérios 1–6 da spec). `[PS4]` (Feito com o console: SotC jogo + patch no
      armazenamento estendido, DLCs e patch 1.19 do Spider-Man no interno; reinício do `serve` no meio da
      transferência no interno. Spec, Decisões 2026-12-07 T060.)
- [ ] T061 README, build de release (Windows e Linux), ícone do executável.
- [ ] T062 Rodar a suíte de testes e um teste de fumaça do executável no Linux (WSL).

Tarefas das mini-specs: [payload-reenvio](../20261207-0931-payload-reenvio/tasks.md), [fila-por-title-id](../20261207-0931-fila-por-title-id/tasks.md), [descoberta-ps4](../20261207-1103-descoberta-ps4/tasks.md), [redesenho-interface](../20261207-1136-redesenho-interface/tasks.md), [idiomas-pt-en](../20261207-1136-idiomas-pt-en/tasks.md), [revisao-design](../20261207-1136-revisao-design/tasks.md), [dlc-so-licenca](../20261207-1136-dlc-so-licenca/tasks.md), [visual-manifesto-de-carga](../20261207-1148-visual-manifesto-de-carga/tasks.md), [payload-porta-presa](../20261207-1309-payload-porta-presa/tasks.md), [pkg-dividido-arquivo-unico](../20261207-1715-pkg-dividido-arquivo-unico/tasks.md), [ajustes-interface](../20261207-1925-ajustes-interface/tasks.md).
