# Tarefas — Payload preso sem porta (EADDRINUSE)

Legenda: `[PS4]` = precisa do console. Numeração única no projeto.

- [x] T036 Payload preso sem porta (2026-12-07, base do Spider-Man falhou na 1ª tentativa): o `accept` da
      12850 falhou (0x804101a3), o payload refez o socket de escuta e o `bind` voltou EADDRINUSE
      (0x80410130) por ~160 tentativas, provavelmente por conexões em TIME_WAIT na porta e sem
      `SO_REUSEADDR`. Sem payload respondendo, o PC mandou outro (0.2.1, subiu na 12851,
      `sceBgftServiceIntInit=0x80990001`); a tarefa 103 começou e o item falhou (mensagem perdida no
      retry); a 104 foi até o fim. Fazer: `SO_REUSEADDR` antes do `bind` em `open_listener`; investigar
      a 2ª instância (BGFT já iniciado pela 1ª); o servidor guardar cada falha num log na pasta de dados
      (o retry apaga o erro do item). `[PS4]`
      (Payload 0.2.2: uma thread só no `accept` + fila para as 4 de trabalho, `SO_REUSEADDR`, shutdown
      acorda a escuta por 127.0.0.1; `failures.log` na pasta de dados. Spec, Decisões 2026-12-07 T036.
      No console: 20 requisições em paralelo ok, nada atendido depois do shutdown, reenvio logo depois
      volta à 12850. O caminho "accept falha e refaz" não foi reproduzido: observar na próxima queda
      do Wi-Fi.)
