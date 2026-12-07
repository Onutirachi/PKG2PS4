# Política de reenvio do payload

Status: concluída · Criada: 2026-12-07 09:31 (-03:00)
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
- 2026-12-07: política de reenvio do payload (T025, research §10 e §12). Se algum payload nosso responde
  (qualquer versão, portas 12850–12853), usa esse e nunca envia outro; trocar de versão só com
  `pkg2ps4 payload send --force`. Com nenhum respondendo: console fora da rede → espera; console que voltou à
  rede (acordou) → espera 20 s pelo payload antes de enviar; senão envia **uma vez**. Se o envio não rodar
  (ou falhar no meio), não envia mais até um payload responder: a mensagem pede reiniciar o PS4 e carregar o
  GoldHEN. "Na rede" = a porta 12850 recusa a conexão (o PS4 manda RST; no Windows a recusa leva ~2 s); não
  se toca no BinLoader para sondar. O servidor confere o console a cada 10 s enquanto ele não responde
  (antes 30 s); a CLI começa sem histórico, então envia na hora se o console está na rede.
