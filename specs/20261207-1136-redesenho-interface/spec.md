# Redesenho da interface

Status: em andamento · Criada: 2026-12-07 11:36 (-03:00)
Parte da [v1](../20261206-1732-pkg2ps4-v1/spec.md) · Pesquisa de apoio: [research.md](../20261206-1732-pkg2ps4-v1/research.md)

## O quê e por quê
Depois de usar a interface da v1 (abas e caixas de seleção), o usuário pediu outra organização:
menu lateral, sem aba Fila (progresso e ações na própria Biblioteca), botões Instalar tudo / Instalar
por arquivo com regras de bloqueio, e a fila sem o mesmo arquivo duas vezes.

## Critérios de aceite
- Progresso e ações de cada item na Biblioteca; filtro Instalando mostra o que vai e o que espera.
- Instalar bloqueado mostra o motivo (também no celular).
- O mesmo arquivo mandado de novo é ignorado, ou volta pelo "tentar de novo" se tinha falhado.

## Decisões
- 2026-12-07: o mesmo arquivo não entra duas vezes na fila (o usuário reenviou a DLC que falhou e ela
  duplicou): esperando ou instalando → ignorado; falho ou cancelado → volta pelo retry do mesmo item.
- 2026-12-07: redesenho da interface (T055), pedido do usuário depois de usar:
  - menu lateral no lugar das abas de cima; **sem a aba Fila**: o progresso e as ações de cada item ficam
    na própria Biblioteca, e um filtro **Instalando** mostra o que está sendo enviado ou esperando a vez;
  - sem caixas de seleção: botão grande **Instalar tudo** (por jogo e no topo da lista, para o que
    estiver filtrado) e um botão **Instalar** menor em cada item, acinzentado (com o motivo na dica)
    quando o jogo base não está instalado nem na fila, quando a versão instalada é igual ou mais nova, ou
    quando o tipo não é instalável ainda (DLC só licença, T035). O que já está instalado no console não
    pode ser reenviado;
  - patches do PS4 são cumulativos (o 1.02 já traz o 1.01), então não há trava por "patch anterior";
    entre vários patches do mesmo jogo, "Instalar tudo" manda só o mais novo;
  - no bloco do jogo: título primeiro, selos de tipo (Jogo, Atualização, DLC) à direita; a versão
    instalada vira uma etiqueta ao lado do título junto com o Title ID (some o "Atualiza · instalada
    vX");
  - estilo do design system CapturaX do usuário (tons de superfície sem bordas, sombra `shadow-raised`,
    Inter, cantos de 16 px, textos curtos), com **azul PlayStation** como destaque no lugar do laranja e
    **só tema escuro**;
  - pt-BR e inglês: segue o idioma do navegador, com troca nas Configurações (guardada no navegador).
