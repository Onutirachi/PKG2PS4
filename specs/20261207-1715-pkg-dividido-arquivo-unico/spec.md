# PKG dividido como um arquivo só

Status: em andamento · Criada: 2026-12-07 17:15 (-03:00)
Parte da [v1](../20261206-1732-pkg2ps4-v1/spec.md) · Pesquisa de apoio: [research.md](../20261206-1732-pkg2ps4-v1/research.md)

## O quê e por quê
O plano da v1 servia PKG dividido (`_0`, `_1`…) por um manifesto JSON no estilo CDN, formato que
nunca foi conferido num console. Troca: o PC serve as partes como um arquivo só, numa URL, com Range
atravessando as partes; o console recebe um PKG comum, caminho já validado com arquivos grandes.

## Critérios de aceite
- Range que cruza partes devolve os bytes certos (testes).
- PKG dividido instala no console.
- Ao reabrir o `serve`, o item acha as partes de novo.

## Decisões
- (nenhuma ainda)
