# Direção visual “Manifesto de carga”

Status: concluída · Criada: 2026-12-07 11:48 (-03:00)
Parte da [v1](../20261206-1732-pkg2ps4-v1/spec.md) · Pesquisa de apoio: [research.md](../20261206-1732-pkg2ps4-v1/research.md)

## O quê e por quê
O estilo do redesenho (T055) tinha "cara de feita por IA". Nova direção visual com identidade
própria, a página como guia de embarque: filetes no lugar de sombras, IBM Plex embutida, logo do
usuário, azul só para instalar. Inclui os ajustes pedidos ao ver na tela (T059), entre eles a DLC de
outra edição ligada ao jogo pelo PARAM.SFO.

## Critérios de aceite
- Tokens de cor, tamanho e espaço no topo do `app.css`, contraste AA em todo texto.
- Fontes embutidas no executável; nada carregado de fora.
- `/?demo` simula os envios sem console.
- DLC aceita pelo jogo com outro Title ID aparece no grupo desse jogo.

## Decisões
- 2026-12-07 (T058): direção visual **"Manifesto de carga"**, pedida pelo usuário (a página tinha "cara
  de feita por IA"); **substitui o estilo CapturaX** do T055. Continua só escuro, azul PlayStation:
  - a página como guia de embarque: filetes de 1 px no lugar de sombras (sombra só nos avisos que ficam por
    cima), cantos de 6/8 px, jogos como seções separadas por filete (não cartões iguais); só o jogo que
    está indo para o PS4 ganha superfície e filete azul;
  - fontes IBM Plex (OFL) **embutidas no executável** (`ui/fonts/`, rota `/fonts/*`, ~80 KB, só latino):
    Plex Sans Condensed 600 nos títulos, Plex Sans 400/600 no texto, Plex Mono 500 nos dados (Title ID,
    versão, tamanho, %, caminhos). Tokens de cor, tamanho (12/14/16/20/28/40) e espaço (base 4) no topo
    do `app.css`, com o contraste anotado (AA em todo texto);
  - o azul só para instalar (botão de cada arquivo em azul, "Instalar tudo" cheio) e para a carga em
    trânsito; no menu, o bloco "agora" mostra o % grande em mono e a rota `PC ━━ PS4` com traços que
    andam enquanto transfere (só no bloco "agora": a ligação com o servidor não diz nada do PS4);
  - logo do usuário (`PKG2PS4.svg` na raiz, letras pretas e "2" azul) embutido no menu com as cores do
    tema: letras em `--text`, "2" em `--accent`. Ícone da aba: o "2" do logo, claro sobre o azul;
  - **ícones nos botões** quando a função é óbvia (Atualizar, Instalar do arquivo, Pausar, Retomar,
    Cancelar = quadrado de parar, Tirar da fila = X, Remover pasta/arquivo = lixeira, Adicionar arquivos
    = +, Escolher pasta/arquivo ao lado do campo); texto no `aria-label` e na dica. Ficam com palavra:
    Instalar tudo, Tentar de novo, Limpar terminados, Salvar, Testar conexão, Adicionar pasta/arquivo,
    filtros e menu;
  - **selo de tipo em cada arquivo** (JOGO, ATUALIZAÇÃO, DLC, em mono com contorno) no lugar dos selos
    no cabeçalho do jogo; a linha mostra a versão (jogo e atualização) ou o nome (DLC). Embaixo do nome
    do jogo, uma linha de etiqueta: `CUSA… · vX no PS4 · N pacotes`;
  - **só três situações** por arquivo: Instalado, Não instalado, Base ausente. Atualização mais nova que
    a do console aparece como Não instalado (a versão do PS4 fica na dica); mais velha que a do console,
    como Instalado (a dica diz que o PS4 tem uma mais nova). "Só licença" saiu da coluna; a DLC só
    licença continua com o Instalar bloqueado e o motivo no aviso. As regras de bloqueio e os filtros
    (inclusive "Atualizações") não mudaram;
  - marcador de situação é um quadrado (cheio = Instalado/Base ausente/Falhou, vazado = Não instalado),
    como os blocos do logo; Atualizar gira enquanto lê.
