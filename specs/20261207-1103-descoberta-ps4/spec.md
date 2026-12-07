# Descoberta do PS4 na rede

Status: em andamento · Criada: 2026-12-07 11:03 (-03:00)
Parte da [v1](../20261206-1732-pkg2ps4-v1/spec.md) · Pesquisa de apoio: [research.md](../20261206-1732-pkg2ps4-v1/research.md)

## O quê e por quê
Digitar o IP do console é chato, e o IP muda (DHCP, Wi-Fi × cabo). O PC procura o PS4 pelo
protocolo de descoberta do próprio sistema (UDP 987), o usuário escolhe na lista, e o servidor
acompanha o console pelo `host-id` quando ele aparece em outro IP.

## Critérios de aceite
- "Procurar PS4" lista nome, IP, firmware e estado (ligado / em repouso); o usuário escolhe.
- Sem IP salvo, a página procura sozinha uma vez e oferece "Usar este".
- Console salvo que reaparece em outro IP é seguido sozinho.
- O campo manual do IP continua valendo.

## Decisões
- (nenhuma ainda)
