# Tarefas — Descoberta do PS4 na rede

Legenda: `[PS4]` = precisa do console. Numeração única no projeto.

- [ ] T054 Descoberta automática do PS4 na rede (protocolo de descoberta do PS4, UDP 987, research §17):
      botão "Procurar PS4" nas Configurações e busca automática quando não há IP salvo; lista nome, IP,
      firmware e estado (ligado / em repouso) e o usuário escolhe. Mandar a busca por cada placa de rede
      do PC. Guardar o `host-id` e, se o IP salvo parar de responder, procurar de novo e atualizar sozinho
      (antes, conferir se o `host-id` muda entre Wi-Fi e cabo). Campo manual continua valendo. `[PS4]`
      para validar o repouso.
