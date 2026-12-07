# Revisão de design da interface

Status: concluída · Criada: 2026-12-07 11:36 (-03:00)
Parte da [v1](../20261206-1732-pkg2ps4-v1/spec.md) · Pesquisa de apoio: [research.md](../20261206-1732-pkg2ps4-v1/research.md)

## O quê e por quê
Depois do redesenho e dos idiomas, uma crítica de design (skill design-critique) por prints em
pt-BR e inglês, no computador e no celular, seguida de rodadas de ajustes decididas com o usuário.

## Critérios de aceite
- Cada ponto da crítica aplicado ou descartado com motivo.
- Nome do arquivo legível em telas estreitas.
- Alvos de toque de 44 px no celular.

## Decisões
- 2026-12-07 (T057): revisão de design (skill design-critique) por prints do Edge headless em pt-BR e
  inglês, 1440 e 390 px, com `/?demo`. Aplicado:
  - **bug**: o "Instalar tudo" mandava o update mais novo e, com ele já indo, passava a oferecer outro
    arquivo da mesma versão (Spider-Man v01.19 normal e `_backport`; Ghost of Tsushima BACKPORT e
    OptionalFix). Agora o `installSet` deixa de fora update de versão igual ou mais velha que a de um
    update já indo para o PS4;
  - **Cancelar com X** (o quadrado vazado confundia com o marcador "Não instalado" e com caixa de marcar);
  - **"Base ausente" virou "Depois da base", em cinza** (marcador vazado): na lista principal o jogo base
    sempre está na biblioteca, então é ordem, não problema. A dica diz que o Instalar tudo do jogo manda
    os dois, a base primeiro. O laranja fica para "Base não encontrada" em Outros arquivos;
  - **celular**: menu em duas linhas (logo e ligação em cima, com o texto "Conectado"; Biblioteca, No PS4
    e Configurações embaixo, dividindo a largura). Antes "Configurações" sumia da faixa;
  - **capas maiores**: 128 px (64 no celular), pedido do usuário;
  - **mouse ou foco no "Instalar tudo" de um jogo** realça os arquivos que ele manda (fundo) e apaga os
    outros do jogo (pedido do usuário);
  - "agora há pouco" virou "há pouco".
- 2026-12-07 (T057): segunda rodada, decidida com o usuário:
  - **"Instalar tudo" com a contagem no rótulo**: "Instalar os 20" no topo (o tamanho fica ao lado) e
    "Instalar os 2" em cada jogo ("Install all 20" / "Install all 2"; com 1, "Instalar 1"). O mesmo
    rótulo nos dois confundia o do topo com o do primeiro jogo;
  - **arquivo em três andares**: em cima a versão (jogo, atualização) ou o nome (DLC); no meio os selos:
    tipo, tamanho, `FW x.xx`, partes e "feita para CUSA…"; embaixo o nome do arquivo. **As colunas de
    tamanho e firmware saíram**: comparar tamanhos de olho não importa (para ter o conteúdo é preciso
    instalar); o tamanho só diz quanto vai ocupar. À direita ficam só a situação e as ações. Sem linhas
    verticais nem cabeçalhos de coluna (descartados: cada valor já diz o que é). A aba No PS4 segue o
    mesmo formato (tipo, tamanho, Interno/HD externo) e Outros arquivos leva o Title ID como selo.
- 2026-12-07 (T057): terceira rodada, pedidos do usuário:
  - selo de **tamanho por último, em amarelo claro** (`--tag-size`, distinto do `--warn`);
  - **selo "SÓ LICENÇA"** na DLC só licença (tipo de conteúdo 0x1C no cabeçalho do PKG, campo `license`:
    confiável, não é palpite pelo tamanho). Continua sendo DLC (selo DLC antes); a dica explica que não
    traz dados (a parte "ainda não instala por aqui" saiu no T035);
  - espaço de 4 px entre os arquivos (o realce do "Instalar os N" não grudava mais as linhas);
  - situação em 14 px, marcador de 10 px com canto de 3 px; **"Não instalado" e "Depois da base" com
    marcador cheio cinza** (o vazado saiu);
  - **colunas da direita estreitas**: situação 184 px e botões 72 px (antes 240 + 148, que deixavam um vão
    e espremiam o nome em tela menor). Na linha que falhou, o "Tentar de novo" avança sobre o fim da
    coluna da situação, que continua alinhada.
  - **ao estreitar, o vão some antes do nome** (usuário, testado em 861 px, onde o nome ficava com
    101 px): situação **fixa em 148 px**, a largura do texto mais longo ("Sending to the console", 143 px),
    sem vão até o botão; o resto vai todo para o nome. Quando a lista tem menos de 500 px (container
    query `rows`, não mais a largura da tela) a situação desce para baixo do nome, como no celular. Capa
    de 96 px abaixo de 1100 px de tela. Medido: nome com 716 px a 1440, 408 a 1100, 268 a 960 e 369
    (situação embaixo) a 861.
  - **ícones no menu lateral** (pedido do usuário), no traço dos outros: pacotes empilhados (Biblioteca),
    controle (No PS4), controles deslizantes (Configurações); cinza, claros no item atual ou com o mouse.
    Abaixo de 420 px de tela o menu fica só com o texto ("Configurações" com ícone não cabia);
  - sobras da crítica, aplicadas depois a pedido do usuário:
    - falha ao ler o console (aba No PS4) numa **faixa de aviso** abaixo do cabeçalho, em vez do texto
      vermelho comprido: "Não foi possível ler o console. A lista é da última leitura, feita há 1 h."
      (ou só a primeira frase, sem leitura anterior); o erro técnico vai embaixo, menor. Frase formal,
      pedida pelo usuário ("não deu para ler" soava como conversa). Some enquanto lê de novo;
    - "Salvar" das Configurações como botão comum (azul só para instalar);
    - celular (até 860 px): botões de cada arquivo, os de ícone do cabeçalho e o "Instalar os N" do jogo
      com **44 px** de alvo de toque.
