# Política de reenvio do payload

Status: em andamento · Criada: 2026-12-07 09:31 (-03:00)
Parte da [v1](../20261206-1732-pkg2ps4-v1/spec.md) · Pesquisa de apoio: [research.md](../20261206-1732-pkg2ps4-v1/research.md)

## O quê e por quê
No teste de repouso (T024) o payload sobreviveu, mas a regra da v1 (recolocar o payload a cada
30 s com o console fora do ar) podia mandar um segundo payload por cima de um vivo, ou insistir num
BinLoader que não responde e travar o console. Esta spec define quando o PC envia o payload: nunca se
algum payload nosso responde, e uma tentativa só quando nenhum responde.

## Critérios de aceite
- Payload respondendo em qualquer porta 12850–12853 nunca recebe outro por cima.
- Console voltando do repouso: espera 20 s pelo payload antes de enviar.
- Envio que não sobe não se repete até um payload responder; a mensagem pede reiniciar o PS4.
- Testes de unidade da política (`ps4::console::ResendPolicy`).

## Decisões
- (nenhuma ainda)
