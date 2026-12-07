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
- 2026-12-07 (T059): ajustes do usuário depois de ver o T058 na tela:
  - **sem contorno de 1 px nos blocos e sem marcador na lateral esquerda** (menu, jogo em envio, avisos,
    toasts): blocos se separam por tom de superfície; avisos levam um quadradinho de cor antes do texto.
    Botões e campos continuam com contorno (mostram o limite do clique);
  - **o cartão "agora" saiu do menu lateral**: virou uma **faixa fixa no pé da página** (capa, jogo, o que
    vai, estado, quantos esperam/falharam, % grande), com a barra de progresso na borda de cima; clicar
    abre o filtro Instalando. Só aparece enquanto há envio ou falha;
  - **modo demonstração**: `/?demo` simula os envios só na página (preparando → enviando → transferindo
    → instalando → instalado, um por vez; o 2º, 5º… falham a 35%), com Pausar, Retomar, Cancelar,
    Tentar de novo e Limpar falhas funcionando. Nada vai ao servidor nem ao console (as chamadas
    `/api/jobs*` são atendidas pela própria página) e uma faixa avisa o modo;
  - **endereços em inglês**: `#library`, `#ps4`, `#settings`, `#installing` (abre o filtro Instalando).
    Os antigos `#biblioteca`, `#config`, `#fila`, `#instalando` são trocados pelos novos ao abrir;
  - lista mais calma: uma divisória só entre jogos (nenhuma entre arquivos), capas de 96 px (56 no
    celular) sem contorno, selos de tipo com fundo apagado da própria cor, e o Instalar **some** quando o
    arquivo já está no PS4 (continua acinzentado com motivo quando falta o jogo base; DLC só licença até o T035);
  - selo **BASE** no lugar de JOGO (o PKG base pode não ser um jogo);
  - nome do jogo **nunca vem de uma DLC**: grupo só com DLCs (jogo base fora da biblioteca e do PS4,
    como God of War Ragnarök CUSA34386, ou DLCs de outra região, como Spider-Man CUSA11993 × CUSA11995)
    leva o Title ID como nome e a etiqueta "jogo base fora da biblioteca e do PS4";
  - **a palavra "fila" saiu da tela**: o usuário manda tudo de uma vez (Instalar tudo) e o PC entrega um
    por vez. Estados: "Esperando a vez" no lugar de "Na fila"; o que espera a vez tem Cancelar (sai da
    lista); falhou/cancelado só tem **Tentar de novo** (sem o X de tirar da fila); "Limpar terminados"
    virou "Limpar falhas" (filtro Instalando). Avisos: "Mandado para o PS4", "N itens mandados para o
    PS4; instalam um por vez", "Esse já está indo para o PS4".
- 2026-12-07 (T059): **"Outros arquivos"** no fim da Biblioteca (recolhido; aberto/fechado
  sobrevive ao redesenho), no lugar de "arquivos com problema". Junta:
  - arquivos cujo Title ID **não tem jogo base em lugar nenhum** (biblioteca, PS4 ou enviando, sem contar
    falho/cancelado): saem da lista principal e aparecem com tipo, nome, Title ID, arquivo, tamanho e
    "Base não encontrada" (dica: "O jogo X não está na biblioteca nem no PS4"), sem Instalar. Jogo com a
    base na biblioteca, mesmo não instalada, fica na lista principal (o Instalar tudo manda a base
    primeiro). No filtro Instalando nada é separado;
  - arquivos ilegíveis (erro de leitura), com o motivo e "Ilegível".
- 2026-12-07 (T059): **DLC de outra edição**. O PARAM.SFO do jogo lista os Title IDs cujas DLCs ele aceita
  (`SERVICE_ID_ADDCONT_ADD_1..7`, ex.: Spider-Man CUSA11995 → `EP9000-CUSA11993_00`; God of War Ragnarök
  CUSA34390 → CUSA34386). Testado no console: a DLC CUSA11993 instala em `/user/addcont/CUSA11993/` e o
  jogo CUSA11995 a reconhece. Regras:
  - `PkgInfo::addcont_title_ids()`; vai em `LibraryItem.addcont` (jogo/atualização; cache da biblioteca
    passou à versão 2 e é relido) e em `InstalledItem.addcont` (jogo instalado; `None` = lido por versão
    antiga, relê uma vez);
  - selo: jogo presente (instalado ou indo) conta como base também para os Title IDs que ele aceita
    (`compare`); o aviso da fila usa o mesmo vínculo vindo do jogo instalado (`base_title_ids`). Limite:
    o aviso da fila não vê o vínculo de um jogo que só está na fila (o selo vê);
  - página: arquivo de Title ID aceito por um jogo e sem jogo base próprio entra no grupo desse jogo,
    com "feita para CUSA…" na linha; na aba No PS4, a DLC instalada também vai para o grupo do jogo.
    Uma primeira versão ligava pela pasta e foi descartada (frágil).
- 2026-12-07 (T059): faixa de envio sem sombra, no mesmo tom do menu lateral. Sem envio em andamento ela
  mostra só "N falha(s)" / "N esperando a vez", sem frase; sem envio nem falha, não aparece.
