# Fila e interface agrupadas por Title ID

Status: concluída · Criada: 2026-12-07 09:31 (-03:00)
Parte da [v1](../20261206-1732-pkg2ps4-v1/spec.md) · Pesquisa de apoio: [research.md](../20261206-1732-pkg2ps4-v1/research.md)

## O quê e por quê
Ao mandar vários PKGs de uma vez (jogo, patch, DLCs), a ordem de chegada não garante que o jogo
base instale antes do resto. A fila passa a agrupar por Title ID e ordenar base → patch → DLC, e avisa
quando falta o jogo base. A interface usa o mesmo agrupamento: um bloco por jogo.

## Critérios de aceite
- Lote misturado entra na fila como base → patch → DLC de cada jogo.
- Item novo nunca passa na frente de um que já começou.
- Patch ou DLC sem jogo base instalado nem na fila recebe o aviso, mas pode ser adicionado.

## Decisões
- 2026-12-07: interface agrupa por Title ID (do CONTENT_ID): um bloco por jogo com ícone e nome (ex.: "Crash
  Bandicoot N. Sane Trilogy") e, aninhados embaixo, updates e DLCs. Base/patch/DLC sempre pelo `CATEGORY` do
  PARAM.SFO (`gd`/`gp`/`ac`), nunca pelo nome do arquivo. Vale para Biblioteca, Fila e No PS4.
- 2026-12-07: ao adicionar vários PKGs, a fila ordena sozinha: agrupa por Title ID e põe base → patch → DLC.
  Patch (e DLC) cujo jogo base não está instalado nem na fila recebe aviso "jogo base ausente" (T043), mas
  pode ser adicionado.
- 2026-12-07 (T044): o item novo entra junto dos itens do mesmo Title ID que **ainda esperam** na fila (nunca
  passa na frente de um que já começou), antes do primeiro de papel maior (base < patch < DLC); sem grupo, vai
  para o fim. PKG de tipo desconhecido não é agrupado. Um lote da API é aberto inteiro e adicionado com os
  jogos base primeiro. Quando a inserção é no meio, a fila emite o evento `order` (ids na ordem). O aviso fica
  no item (`base_missing`) e é recalculado ao adicionar, cancelar, tirar, limpar e quando um base termina;
  base concluído conta como presente, falho/cancelado não. "Instalado" vem de `Queue::set_installed_bases`,
  que o T042 deve chamar após cada varredura.
