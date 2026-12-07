# PKG dividido como um arquivo só

Status: concluída · Criada: 2026-12-07 17:15 (-03:00)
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
- 2026-12-07 (T034): **validado no console**: DLC "Turf Wars" do Spider-Man (1,89 GB) dividida à mão em
  `_0`/`_1` num ponto ímpar (1 000 012 345 bytes), instalada por `pkg2ps4 install` em 69 s (31–42 MB/s,
  3 conexões), sem erro, e aparece instalada (1,89 GB) na varredura.
- 2026-12-07 (T034): **PKG dividido vai como um arquivo só, não por manifesto CDN** (escolha do usuário).
  O formato do manifesto (`packageDigest`, `hashValue` de cada parte) nunca foi conferido num console, e
  o caminho de um arquivo grande por URL única já está validado (CoD 32,5 GB, Crash 22,7 GB). O
  `server::files::ServedFile` guarda as partes (`PkgPart`) em ordem; cada pedido com Range vira trechos
  por parte, abertos antes de responder (parte sumida = 404). Progresso do PC (bytes distintos) não muda.
  Ao reabrir o `serve`, o worker acha as partes pelo caminho e tamanho do item
  (`pkg2ps4_pkg::parts_on_disk`, sem reler o cabeçalho). `pkg2ps4 install` também aceita a parte `_0`.
  Falta validar no console (`[PS4]`): nenhum PKG da pasta de teste é dividido; dividir um pequeno à mão.
