# Tarefas — Política de reenvio do payload

Legenda: `[PS4]` = precisa do console. Numeração única no projeto.

- [x] T025 Política de reenvio do payload: nunca reenviar se algum responde (12850–12853); uma tentativa
      só quando nenhum responde, com espera de 20 s pelo BinLoader depois de acordar; sem repetir a cada 30 s.
      — `ps4::console::ResendPolicy` com testes; no console: `payload send` usa o 0.2.1 que já roda sem
      enviar, e porta sem payload responde "recusada" (research §13). O caminho "acordou sem payload" não foi
      exercitado no console.
