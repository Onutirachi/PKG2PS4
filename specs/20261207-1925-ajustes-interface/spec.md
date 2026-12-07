# Ajustes de interface: Title ID, armazenamento e espaço

Status: concluída · Criada: 2026-12-07 19:25 (-03:00)
Parte da [v1](../20261206-1732-pkg2ps4-v1/spec.md) · Pesquisa de apoio: [research.md](../20261206-1732-pkg2ps4-v1/research.md)

## O quê e por quê
Pedidos do usuário depois do aceite da v1: Title ID em todo pacote (destacado quando é de outra
edição), nome do jogo maior, selo de onde o pacote está instalado e o espaço livre do console.

## Critérios de aceite
- Todo pacote mostra o próprio Title ID; o de outra edição se destaca.
- Selos "Armazen. Interno" e "Armazen. Externo".
- Espaço total e livre do interno e do externo, lido pelo payload.

## Decisões
- 2026-12-07 (T063, pedido do usuário): ajustes de interface. (1) Todo pacote mostra o próprio Title ID
  num selo; neutro quando é o do grupo, **rosa** quando é de outra edição (a DLC CUSA11993 no grupo do
  CUSA11995), com a explicação no `title`; substitui o texto "feita para CUSA…". Vale na Biblioteca e
  no No PS4. (2) Nome do jogo no bloco: Plex Condensed **700** (arquivo novo, mesmo subconjunto latino
  do Google Fonts que o 600), 23/28 px (`--fs-title`). (3) Selo de onde está no console: "Armazen.
  Interno" em azul e "Armazen. Externo" em laranja. (4) Espaço no console: rota nova no payload
  (**0.3.0**) `POST /api/storage` → `statfs` (syscall 396, struct do FreeBSD 9) em `/user` e
  `/mnt/ext0`; livre = `f_bavail`. O FTP do GoldHEN não informa espaço (sem AVBL/SITE). A varredura do
  No PS4 pergunta depois de cada leitura que deu certo, só se um payload já responde (não envia o
  payload só para isso; o 0.2.2 não tem a rota); sem resposta fica o último valor, salvo em
  `installed.json`. Na página: no pé do menu lateral, como o Windows mostra as unidades (ícone de disco;
  nome, barra e "X livres de Y" empilhados; interno em cima), em cinza com a barra azul padrão (vermelha
  a partir de 90% ocupado): azul/laranja ficam só nos selos dos pacotes. Em tela estreita (≤ 860 px, o
  menu vira faixa no topo) fica embaixo dos três botões, em qualquer aba, recolhido numa linha
  ("Armazenamento … X · Y livres"); tocar abre os dois lado a lado, e aberto/fechado fica guardado no
  navegador. Unidades
  binárias como o resto da interface. Conferido no console: interno 948,7 GB (10^9) com 374,8 livres, externo 499,1 com
  445,6.
