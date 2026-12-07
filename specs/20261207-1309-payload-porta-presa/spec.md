# Payload preso sem porta (EADDRINUSE)

Status: concluída · Criada: 2026-12-07 13:09 (-03:00)
Parte da [v1](../20261206-1732-pkg2ps4-v1/spec.md) · Pesquisa de apoio: [research.md](../20261206-1732-pkg2ps4-v1/research.md)

## O quê e por quê
Numa instalação real o `accept` da 12850 falhou, o payload refez o socket de escuta e o `bind`
voltou EADDRINUSE por ~160 tentativas; sem payload respondendo, o PC mandou um segundo e um item
falhou. Esta spec corrige a escuta do payload e guarda as falhas num log no PC (o "tentar de novo"
apaga o erro do item).

## Critérios de aceite
- O socket de escuta tem um dono só e é refeito sem EADDRINUSE.
- Depois do `/api/shutdown` nenhuma requisição é atendida.
- Cada falha de item fica em `failures.log` na pasta de dados.

## Decisões
- 2026-12-07 (T036): **uma thread só no `accept`** (payload 0.2.2). Causa do EADDRINUSE: as 4 threads
  aceitavam no mesmo socket; quando o `accept` de uma falhava (0x804101a3) e ela refazia o socket, as
  outras presas no `accept` antigo o mantinham escutando, e o `bind` novo falhava até elas voltarem.
  `sceNetSocketAbort` **não** acorda com certeza quem está preso no `accept` (conferido: depois do
  `/api/shutdown` da 0.2.1/0.2.2 antigas, ainda atendiam 1–2 requisições). Agora:
  - a thread de escuta é a única dona do socket; põe cada conexão numa fila de 32 (mutex), e as 4
    threads de trabalho a retiram (espera de 10 ms quando vazia). Fila cheia = conexão fechada;
  - socket refeito depois de 3 falhas seguidas do `accept`, pela própria thread de escuta;
    `SO_REUSEADDR` antes do `bind` (não deixa duas escutas na mesma porta, a busca 12850–12853 segue);
  - `/api/shutdown` acorda a escuta com uma conexão a 127.0.0.1 e nada mais é atendido depois;
  - a 2ª instância não tem problema próprio: `0x80990001` no `sceBgftServiceIntInit` é "já iniciado" e
    já era aceito. A tarefa 103 foi desfeita pelo próprio PC (`unregister`) ao tentar de novo;
  - o servidor anota cada falha em `failures.log` (um JSON por linha: hora, item, Title/Content ID,
    tarefa, erro, código) na pasta de dados, porque o "Tentar de novo" apaga o erro do item.
