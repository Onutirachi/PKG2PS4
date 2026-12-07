# Payload preso sem porta (EADDRINUSE)

Status: em andamento · Criada: 2026-12-07 13:09 (-03:00)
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
- (nenhuma ainda)
