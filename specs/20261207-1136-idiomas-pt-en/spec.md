# Interface em pt-BR e inglês

Status: concluída · Criada: 2026-12-07 11:36 (-03:00)
Parte da [v1](../20261206-1732-pkg2ps4-v1/spec.md) · Pesquisa de apoio: [research.md](../20261206-1732-pkg2ps4-v1/research.md)

## O quê e por quê
Pedido do usuário ("traduz tudo"): a página e as mensagens do servidor nas duas línguas,
seguindo o idioma do navegador ou a escolha nas Configurações.

## Critérios de aceite
- Idioma do navegador por padrão; troca nas Configurações, guardada no navegador.
- Toda mensagem do servidor chega nas duas línguas; a página mostra a sua.
- CLI e logs continuam em português.

## Decisões
- 2026-12-07 (T056): **interface em pt-BR e inglês, inclusive o que o servidor escreve** (pedido do
  usuário: "traduz tudo"):
  - idioma da página: o do navegador (`pt-*` → pt-BR; qualquer outro → inglês) ou o escolhido no painel
    "Idioma · Language" das Configurações, guardado no `localStorage` (`pkg2ps4.lang`); trocar
    recarrega a página. Dicionários em `ui/i18n.js` (`t()`, contagens com `{ one, other }`,
    `data-i18n`/`data-i18n-html`/`data-i18n-attr` no HTML);
  - mensagens do servidor (erros, etapas do envio, teste de conexão, erros de pasta/arquivo/leitura do
    PS4, erros da API) levam **as duas línguas**: crate novo `pkg2ps4-text`, tipo `Text { pt, en }`
    (JSON `{"pt","en"}`; lê também texto simples, do estado gravado antes) e macro `text!`. O mesmo
    servidor atende páginas em línguas diferentes e grava mensagens em disco, por isso não é o servidor
    que escolhe a língua; a página mostra a sua com `tx()`;
  - os erros dos crates têm `Localized::text()`; o `Display` continua em português (CLI e logs, e o
    `failures.log` grava o português). Erro de E/S: frase própria para os casos comuns
    (`pkg2ps4_text::io`), senão o texto do sistema nas duas;
  - mensagens do payload (em português, `payload/src/server.c`) são traduzidas no PC
    (`describe_payload_message`), sem recompilar o payload;
  - o diálogo de arquivos do Windows recebe a língua da página (`lang` no `POST /api/library/pick`);
  - a página de "acesso pela rede desligado" traz os dois textos;
  - DLC só de licença: campo `license` no item da biblioteca e da fila (a página não compara mais o
    `kind`, que continua em português para a CLI). Biblioteca com estado versão 3: relê os PKGs uma vez.
