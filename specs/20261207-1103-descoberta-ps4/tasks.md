# Tarefas — Descoberta do PS4 na rede

Legenda: `[PS4]` = precisa do console. Numeração única no projeto.

- [x] T054 Descoberta automática do PS4 na rede (protocolo de descoberta do PS4, UDP 987, research §17):
      botão "Procurar PS4" nas Configurações e busca automática quando não há IP salvo; lista nome, IP,
      firmware e estado (ligado / em repouso) e o usuário escolhe. Mandar a busca por cada placa de rede
      do PC. Guardar o `host-id` e, se o IP salvo parar de responder, procurar de novo e atualizar sozinho
      (antes, conferir se o `host-id` muda entre Wi-Fi e cabo). Campo manual continua valendo. `[PS4]`
      para validar o repouso. (`ps4::discovery`, `server::discovery`, `POST /api/discover`,
      `pkg2ps4 discover`; spec, Decisões 2026-12-07 T054. Validado com o console ligado no Windows:
      lista, Usar este, IP errado corrigido sozinho. Falta ver o repouso (`620`) e Wi-Fi × cabo.)
