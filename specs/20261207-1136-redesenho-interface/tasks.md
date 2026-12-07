# Tarefas — Redesenho da interface

Legenda: `[PS4]` = precisa do console. Numeração única no projeto.

- [x] T055 Redesenho (spec, Decisões 2026-12-07): menu lateral, sem aba Fila (progresso e ações na
      Biblioteca, filtro Instalando), Instalar tudo / Instalar por item com regras de bloqueio, título e
      selos de tipo, etiqueta de versão, estilo CapturaX com azul PlayStation, só escuro. Fila sem
      duplicados: o mesmo arquivo esperando/instalando é ignorado; falho/cancelado volta pelo retry.
      (`Queue::enqueue` + `POST /api/jobs` com `added`/`retried`/`ignored`; página reescrita em
      `pc/crates/server/ui/`. Conferido com cópia dos dados reais, IP falso e Edge headless por CDP:
      motivo do bloqueio, Instalar, reenvio ignorado, Instalar tudo do Ghost = jogo + um update, filtro
      Instalando, celular a 390 px. Falta o usuário olhar na tela real.)
