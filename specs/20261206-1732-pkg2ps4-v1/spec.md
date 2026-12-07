# PKG2PS4 v1 — enviar e instalar PKGs no PS4 pela rede

Status: concluída · Criada: 2026-12-06 17:32 (-03:00)
Pesquisa de apoio: [research.md](research.md)

## Objetivo

Um programa no PC que mostra uma biblioteca dos seus PKGs (com ícone e nome, como na tela do PS4), diz o que
já está instalado no console e envia os escolhidos para o PS4 instalar direto, com progresso fiel ao do
console, que sobrevive a fechar e reabrir a página.

Inspirado no PS4-rPKG (`reference/`), mas reescrito do zero, sem código nem binário dele.

## Componentes

1. **pc/** — executável Rust único (tokio + axum), interface web embutida (HTML/CSS/JS sem build).
   - `pkg`: leitura de cabeçalho PKG, entry table, PARAM.SFO e icon0.png.
   - `server`: servidor de arquivos para o PS4 (Range correto), API da interface, eventos em tempo real (SSE).
   - `ps4`: cliente do nosso payload, envio do payload ao BinLoader, cliente FTP do GoldHEN.
   - Estado persistido em disco (fila, tarefas, pastas da biblioteca, cache de metadados/ícones).
2. **payload/** — nosso payload em C para o BinLoader do GoldHEN (Scene-Collective ps4-payload-sdk),
   que roda um servidor HTTP no console e instala via BGFT.

## Requisitos

### R1. Biblioteca de PKGs
- Usuário cadastra uma ou mais pastas; o servidor varre (recursivo) e lista os `.pkg`.
- Também dá para adicionar arquivos avulsos (diálogo nativo, só quando a interface é acessada no próprio PC).
- Adicionar arquivos **acrescenta**; nunca limpa o que já existe. Duplicados (mesmo caminho) são ignorados.
- Cada PKG mostra: ícone (icon0), título, TITLE_ID, CONTENT_ID, tipo (jogo / update / DLC / DLC só licença),
  versão (APP_VER ou VERSION), tamanho.
- PKG dividido (`_0`, `_1`…) aparece como um item só.
- Metadados e ícones ficam em cache (chave: caminho + tamanho + data de modificação); só lê o arquivo de novo
  se mudar.

### R2. O que já está instalado
- Leitura pelo FTP do GoldHEN (porta 2121), interno e HD externo: jogos, updates e DLCs, com versão, título
  e ícone.
- Na biblioteca, cada PKG ganha um selo: **novo**, **já instalado**, **versão instalada mais antiga**
  (update a aplicar), **versão instalada mais nova**, **jogo base ausente** (update/DLC sem o jogo).
- Também uma aba "No PS4" listando o que está instalado.
- Atualizar sob demanda (botão) e automaticamente depois de cada instalação concluída.

### R3. Envio e instalação
- Fila no servidor: o usuário marca itens e envia; o servidor cuida de tudo em segundo plano
  (nenhuma requisição da interface fica presa esperando o console).
- Antes de enviar: se o payload não responde, o servidor envia nosso payload ao BinLoader (9090, depois 9020)
  e espera ele subir. O usuário vê cada etapa.
- O PC passa ao payload os metadados já lidos (content_id, tipo, tamanho, título, URL do ícone), então o
  payload não precisa ler o PKG.
- PKG dividido: o PC serve as partes como um arquivo só (uma URL, Range atravessando as partes); o
  console recebe um PKG comum. (Antes: manifesto JSON estilo CDN; trocado em 2026-12-07, ver a mini-spec pkg-dividido-arquivo-unico.)
- Resposta do console é sempre verificada; erros do BGFT viram mensagens claras em português
  (ex.: 0x80990015 → "já existe uma tarefa antiga deste conteúdo; remova em Notificações > Downloads").
- Ações por item: pausar, retomar, cancelar (stop + unregister), tentar de novo.
- Tarefa que falhou é removida do console (unregister) para não bloquear nova tentativa.

### R4. Progresso fiel e persistente
- Fonte principal: progresso do próprio console (`transferred`/`length`, `rest_sec`, erro) consultado
  pelo servidor a cada ~1 s enquanto houver tarefa ativa.
- Fonte secundária: bytes servidos pelo PC (soma de intervalos distintos, não posição do último byte),
  usada para velocidade e quando o console não responde.
- Estados: na fila → preparando console → enviando ao console → transferindo → instalando → concluído /
  falhou / pausado / cancelado.
- Estado vive no servidor e é salvo em disco. Ao abrir/atualizar a página, ela recebe o estado completo e
  depois as mudanças por SSE. Reiniciar o servidor também não perde a fila: ao voltar, ele reconsulta as
  tarefas no console pelo task_id.

### R5. Servidor de arquivos correto
- Range: `a-b`, `a-`, `-n`; validação contra o tamanho; 206 / 200 / 416; `Accept-Ranges`; HEAD; ignora
  query string; várias conexões simultâneas; arquivos > 4 GB.
- URLs com token aleatório por item (não derivado do caminho), válidas enquanto o item existir na fila.

### R6. Rede e segurança
- Rotas de arquivo para o PS4: escutam na rede local (o console precisa alcançar).
- Interface e API: por padrão só este PC. Acesso pela rede (celular) é opcional, ligado nas
  configurações, **sem PIN** (decisão de 2026-12-07, T052).
- Nenhum binário de terceiros: o payload é nosso, compilado neste repositório; o PC confere o hash do
  payload embutido.

### R7. Payload
- Servidor HTTP com roteamento por método + caminho exatos, JSON válido e escapado, multithread
  (uma consulta de progresso não espera um registro de tarefa).
- Porta **12850** (não colide com RPIs na 12800/12801); se ocupada por instância antiga travada, usa
  12851–12853. O PC procura nas quatro.
- Log em `/data/pkg2ps4-payload.log` (lido pelo PC via FTP), com limite de tamanho.
- Rotas (v1): `GET /health` (versão do payload), `POST /api/install`, `POST /api/task/progress`,
  `POST /api/task/{pause,resume,stop,unregister}`, `POST /api/app/exists`, `POST /api/shutdown`.
- Não roda duas vezes: se a porta já tem um payload nosso, notifica e sai; versão nova pode pedir
  `/api/shutdown` da antiga.
- Notificação no PS4 ao carregar, ao iniciar e ao terminar cada instalação.
- Se a escuta cair (ex.: rest mode), refaz o socket sozinho.

### R8. Configuração e uso
- IP do PS4 salvo nas configurações; botão "testar conexão" (console, payload, FTP; o BinLoader não é
  sondado, ver Decisões T052).
- Executável abre o navegador na interface ao iniciar; porta configurável por argumento/config.
- Interface em pt-BR e inglês (decisão 2026-12-07); identificadores de código em inglês.
- Roda em **Windows e Linux** (x86_64). Dados em pasta padrão do sistema (`%APPDATA%\pkg2ps4`,
  `~/.local/share/pkg2ps4`). Nada específico de um SO fora de camadas com alternativa (diálogo nativo
  via `rfd`; se indisponível, a biblioteca por pastas cobre).

## Fora do escopo da v1
- Instalar pelo celular sem PC; desinstalar jogos; PS5; ler o conteúdo criptografado do PKG;
  instalar arquivos que não são `.pkg`.

## Critérios de aceite
1. Selecionar 3 PKGs (um jogo, um update, uma DLC) e enviar: os três instalam; a porcentagem na interface
   acompanha a do PS4 (diferença ≤ 2 pontos) e chega a 100% quando o PS4 termina.
2. Fechar a página no meio e reabrir: o progresso continua de onde está, sem voltar a zero.
3. Reiniciar o servidor no meio de uma transferência: ao voltar, a interface mostra o estado certo.
4. Adicionar arquivos com a lista já cheia acrescenta, sem limpar.
5. A biblioteca mostra ícone e nome dos PKGs e marca corretamente o que já está instalado (interno e
   externo), incluindo versão de update.
6. Com o payload desligado (console recém-ligado), o envio carrega o payload sozinho e segue.
7. Testes automáticos: parser PKG/SFO, Range, fila/persistência, cliente FTP e cliente do payload
   (com servidor simulado).

## Decisões
- 2026-12-06: Rust no PC (executável único, interface embutida). Python descartado.
- 2026-12-06: payload próprio em C com Scene-Collective ps4-payload-sdk, compilado na máquina Linux do
  usuário por SSH (sem Docker/WSL);
  nenhum binário do projeto de referência.
- 2026-12-06: o PC lê os metadados do PKG e manda ao payload; o payload não faz parse de PKG.
- 2026-12-06: biblioteca por pastas cadastradas em vez de diálogo do Tkinter.
- 2026-12-06: detecção do instalado via FTP do GoldHEN (2121) + leitura do param.sfo dos .pkg instalados;
  app.db/addcont.db para nomes e tamanhos.
- 2026-12-06: suporte a Windows e Linux desde a v1; testes rodam nos dois (Linux na máquina CachyOS).
- 2026-12-06: o .bin do payload é versionado em `pc/crates/ps4/payload/` com SHA-256 e VERSION, e embutido
  no executável; quem só mexe no PC não precisa de Linux. Proteção de pilha e CET desligadas no build
  (gcc moderno liga por padrão; no PS4 viram chamadas inválidas).
- 2026-12-06: interface sem framework e sem etapa de build (HTML/CSS/JS servidos pelo executável).
- 2026-12-06: fila (T032) — só um item começa ou transfere por vez, na ordem; um item pausado libera a vez.
  Pausar/retomar/cancelar ficam gravados no item e o worker aplica no console na volta seguinte (nenhuma
  requisição da interface espera o console); com o console fora do ar o pedido espera. Cancelar um item
  que ainda não chegou ao console vale na hora.
- 2026-12-06: estado da fila em `queue.json` no diretório de dados, gravado em temporário + renomear; mudança
  de estado grava na hora, progresso no máximo a cada 5 s. Arquivo ilegível vira `queue.bad-<ts>` e a fila
  começa vazia. Ao reiniciar, quem estava começando volta para a fila; quem já tinha tarefa no console volta
  a ser servido com o mesmo token de URL e acompanhado pelo task_id (sem reinstalar).
- 2026-12-06: "concluído" = o console recebeu todos os bytes e não há conexão aberta no PC por 15 s (estado
  "instalando" nesse intervalo); tarefa que some depois de receber tudo também conta como concluída, antes
  disso é falha. A confirmar com a instalação grande (T023).
- 2026-12-06: portas no PC — interface/API **12870 só em 127.0.0.1** (desde o T052: todas as interfaces, com filtro); arquivos para o console **12860** em
  todas as interfaces. Dados em `%APPDATA%\pkg2ps4` (Windows) ou `~/.local/share/pkg2ps4` (Linux).
- 2026-12-06: API da fila — `GET/POST /api/jobs` (POST `{paths:[…]}` acrescenta e devolve `added`/`errors`),
  `POST /api/jobs/{id}/{pause|resume|cancel}`, `DELETE /api/jobs/{id}`, `POST /api/jobs/clear`,
  `GET /api/events` (SSE: primeiro `snapshot` com a lista inteira, depois `job`/`removed`; se a página ficar
  para trás recebe outro `snapshot`).
- 2026-12-06: console fora do ar ao começar um item: volta para a fila e tenta de novo em 30 s. Durante uma
  transferência: tenta recolocar o payload no máximo a cada 30 s e mantém o item como está.
  **Substituída em 2026-12-07 pela política de reenvio (T025), na mini-spec payload-reenvio.**
- 2026-12-07 (T042): o servidor varre o instalado ao abrir, quando o usuário pede, quando um item da fila
  conclui e a cada 10 min (falha: tenta de novo em 1 min). Nunca varre com um item ocupando a vez da fila
  (preparando/enviando/transferindo/instalando): o pedido espera (`waiting_queue`). Motivos: a varredura
  disputa a rede com a transferência e o efeito do FTP sobre o payload durante instalação não foi
  descartado (research §10). O último resultado fica em `installed.json` na pasta de dados e já alimenta o
  aviso "jogo base ausente" ao abrir com o console desligado; um erro mantém os itens da última varredura.
- 2026-12-07 (T040): biblioteca em `server::library`. Pastas (recursivo, sem seguir link de pasta) e
  arquivos avulsos; avulso dentro de pasta cadastrada aparece uma vez só. Cache por caminho com tamanho +
  data de modificação de **cada parte**; PKG inválido fica em cache até o arquivo mudar; erro de leitura,
  download incompleto e PKG dividido incompleto são relidos toda vez. Ícones em `library-icons/` na pasta
  de dados, nomeados pelo hash do conteúdo (servidos em `/api/library/icons/<hash>.png` com cache
  imutável); ícone sem uso é apagado depois da varredura. Estado em `library.json` (pastas, avulsos,
  cache), ilegível vira `library.bad-<ts>`. Varre ao abrir o servidor, quando pastas/avulsos mudam, a
  pedido e quando uma página conecta no SSE se a última varredura tem mais de 30 s; **sem varredura
  periódica** (acordaria HD externo parado). Pasta que sumiu (HD desconectado) continua cadastrada, com
  erro, e seus itens saem da lista; avulso apagado aparece com erro até o usuário tirar. Varre mesmo com a
  fila ocupada (só lê cabeçalhos do disco local). API: `GET /api/library`, `POST /api/library/scan`
  (202), `POST /api/library/folders` e `/folders/remove` (`{path}`), `POST /api/library/files` e
  `/files/remove` (`{paths}`). SSE: `snapshot` traz `library`; evento `library` só inclui `items` quando a
  lista mudou desde o último evento daquela conexão (sem `items`, a página mantém a lista).
- 2026-12-07 (T043): selos calculados no servidor (`server::compare`, função pura sobre biblioteca, último
  instalado e fila). Jogo base compara com o jogo instalado do mesmo Title ID; update com o update instalado
  do mesmo Title ID ou, sem ele, com a versão do jogo; DLC procura a DLC instalada pelo CONTENT_ID. Versão
  igual → `installed`; PKG mais novo → `update`; mais velho → `older` (instalada mais nova); não instalado →
  `new`, ou `base_missing` (update/DLC sem jogo base instalado nem na fila, mesma regra do T044). Versões
  comparadas por número ("1.10" > "01.09"); versão ilegível conta como instalado, exceto update sem update
  instalado, que fica `update`. A fila conta: base na fila (exceto falho/cancelado) é presente; item
  concluído depois da última varredura conta como instalado na versão dele. Sem nenhuma varredura do
  console não há selo (`badge: null`); PKG ilegível ou de tipo desconhecido também não. Cada selo traz
  `installed_version` e `job_id` (item da fila não terminado com o mesmo arquivo). API: `GET
  /api/library/badges` (mapa id → selo); `snapshot` traz `badges`; evento SSE `badges` só quando algum selo
  mudou, logo depois do evento que causou a mudança. Validado com a biblioteca real × console (research §16).
- 2026-12-07 (T050): interface em `pc/crates/server/ui/` (`index.html`, `app.css`, `app.js`, `icon.svg`),
  embutida com `include_str!` e servida em `/` pela mesma porta da API, com `Cache-Control: no-cache`. Tema
  escuro no estilo do PS4. Um bloco por Title ID com ícone e nome: o nome e o ícone vêm do jogo base da
  biblioteca, senão do update, senão do jogo instalado, senão da DLC. Nas linhas, jogo e update mostram
  "Versão X" (o nome do jogo já está no bloco) e DLC mostra o nome dela. Biblioteca e No PS4 em ordem
  alfabética; a Fila na ordem da fila, juntando itens seguidos do mesmo Title ID. Biblioteca: busca, filtros
  (todos / não instalados / atualizações / instalados), seleção por linha ou "marcar tudo" do bloco, "Enviar
  para o PS4" (`POST /api/jobs`); item que já está na fila não é selecionável e mostra "Na fila"; arquivos
  com problema ficam numa seção recolhida no fim. Configurações (por ora): pastas e avulsos digitando o
  caminho; IP, PIN e testar conexão ficam para o T052. A Fila do T050 só mostra estado e progresso; ações e
  reconexão são do T051. Só a aba visível é redesenhada a cada evento.
- 2026-12-07 (T050): ícones do instalado baixados pela própria varredura do console (mesma tarefa, então
  nunca com a fila ocupada), logo depois de uma varredura que deu certo, numa conexão FTP à parte. Cache em
  `installed-icons/` na pasta de dados, nomeado pelo hash do conteúdo como os da biblioteca; `icons` no
  estado do instalado (caminho no console → nome + carimbo) e no `installed.json`. Carimbo = versões dos
  itens que usam o ícone: instalar um update muda o carimbo e o ícone é baixado de novo. Ícone que nenhum
  item usa sai do mapa e do disco. Se a fila começar um item no meio, para; o resto fica para a próxima
  varredura. Servidos em `/api/installed/icons/<nome>.png` com cache imutável. Console de teste: 13
  ícones distintos para 28 itens.
- 2026-12-07 (T051): ações por item na Fila, conforme o estado: na fila → Tirar; preparando/enviando →
  Cancelar; transferindo → Pausar, Cancelar; pausado → Retomar, Cancelar; instalando → nenhuma (o console
  já recebeu tudo); falhou/cancelado → Tentar de novo, Tirar; concluído → Tirar. Cancelar um item que já
  tem tarefa no console pede confirmação. Com um pedido à espera do console, a linha mostra "pausando…",
  "retomando…" ou "cancelando…" no lugar dos botões. **Tentar de novo** (`POST /api/jobs/{id}/retry`, só
  para falhou/cancelado; a tarefa no console já foi removida pelo worker) zera o item (progresso, erro,
  task_id) com **token de URL novo** e o põe de novo na fila como um item novo: no grupo do Title ID entre
  os que esperam, senão no fim (evento `order` quando muda de lugar). Recusa se o mesmo arquivo já voltou à
  fila por outro item.
- 2026-12-07 (T051): a página cuida da própria reconexão do SSE (o `EventSource` desiste em alguns casos e
  não percebe uma conexão morta em silêncio). O servidor manda `{"type":"ping"}` a cada 15 s sem outro
  evento; 40 s sem nada = conexão perdida. Perdida: faixa "Sem ligação com o servidor. Reconectando…", listas
  esmaecidas e ações desligadas; tenta de novo em 1, 2, 3, 5 e depois a cada 10 s, e na hora quando a rede
  volta ou a aba fica visível. A conexão nova começa com `snapshot`, que substitui tudo (revalida). O
  `snapshot` traz `ui`, hash dos arquivos da interface embutida: se mudou desde a última conexão
  (executável novo), a página se recarrega.
- 2026-12-07 (T052): configurações em `server::settings`, gravadas em `settings.json` na pasta de dados
  (IP do PS4 e acesso pela rede). `serve --ip` virou opcional: se vier, substitui o salvo e fica salvo;
  sem IP nenhum o servidor abre assim mesmo, a página mostra o aviso "Informe o IP do PS4" e o worker e a
  varredura dão "IP do PS4 não configurado". O worker (`Ps4Console`) e a varredura (`FtpSource`) leem o IP
  a cada conversa com o console: trocar o IP vale na hora, mesmo no meio de uma transferência (o BGFT
  continua baixando do PC; só a consulta de progresso passa a ir ao IP novo), e começa do zero o cliente
  e a política de reenvio do console anterior. IP novo pede uma varredura do instalado. Só IPv4.
- 2026-12-07 (T052): **testar conexão** (`POST /api/settings/test`, com o IP digitado ou, sem ele, o
  salvo) mostra três linhas: console (responde/na rede/fora), payload (versão e porta; versão diferente
  da embutida é ressalva) e FTP (conecta, entra e sai). **Não toca no BinLoader** (research §13): o
  envio do payload já é automático quando uma instalação começa e nenhum responde (T025); o teste só diz
  "vai ser enviado sozinho". O FTP não é testado com um item da fila ocupando a vez (mesma regra da
  varredura) nem durante a varredura do mesmo console (o FTP do GoldHEN atende uma sessão por vez).
  "Salvar" o IP já roda o teste.
- 2026-12-07 (T052): **acesso pela rede sem PIN** (o usuário preferiu assim). A interface/API passa a
  escutar em **todas as interfaces** na 12870 (substitui "só em 127.0.0.1"); o filtro `settings::guard`
  atende sempre quem vem deste PC (loopback) e os outros aparelhos só com o acesso ligado; desligado,
  eles recebem 403 (página "acesso pela rede desligado" ou JSON na API). Desligar corta na hora o SSE
  das páginas de outros aparelhos. As Configurações mostram o endereço para abrir no outro aparelho
  (IP deste PC na rota até o console). Nada de senha: quem estiver na mesma rede pode mexer na fila.
  SSE: `snapshot` traz `settings` e o evento `settings` avisa as mudanças. Validado da máquina Linux
  (192.168.0.30) contra o PC: 403 → 200 ao ligar → SSE cortado em 2,0 s ao desligar → 403.
- 2026-12-07: arquivo de download em andamento tem mensagem própria: início zerado (pré-alocado) →
  "arquivo ainda vazio no início"; menor que o tamanho do cabeçalho e sem nome `_0` → "arquivo
  incompleto". "PKG dividido incompleto" só para `_0` com partes faltando.
- 2026-12-07: ligação recomendada para o console de teste: Wi-Fi 5 GHz (24–30 MB/s); o cabo dele fica em
  100 Mbit/s por limitação física (research §11).
- 2026-12-07 (T053): o diálogo nativo é do `rfd`, aberto pela rota `POST /api/library/pick`
  (`{kind: files|folder}`) só para quem usa a página no próprio PC (`Peer`); de outro aparelho, 403. Um
  diálogo por vez (409). Linux sem `DISPLAY`/`WAYLAND_DISPLAY`: 503 e os botões não aparecem (o snapshot
  traz `dialog`). `rust-version` subiu para 1.92 (exigência do `rfd`). No teste real o diálogo abriu
  **atrás** do navegador (o Windows não deixa um processo em segundo plano tomar a frente): a correção é
  dar ao diálogo a janela em primeiro plano como dona (`GetForegroundWindow`; validado: abre na frente).
  Para isso o lint `unsafe_code` passou de `forbid` para `deny`, com `allow` só nas duas funções de
  `dialog::foreground`.
- 2026-12-07 (T031): `ps4::console::ensure_payload_on` recebe as portas (`Ports`: payload, BinLoader,
  espera depois do envio); `ensure_payload` usa as reais. Testes de ponta a ponta com BinLoader e
  payload simulados em 127.0.0.1: usa o que responde sem enviar; envia e espera subir; envio sem
  resposta não se repete (`Spent`); BinLoader fechado não gasta a tentativa; `--force` encerra o antigo.
- 2026-12-07 (T060): **aceite com o console, primeira rodada** (SotC jogo + patch + LifeSword no
  armazenamento estendido, The Heist do Spider-Man no fim da fila). Critério 6: payload encerrado pela
  `/api/shutdown` (no lugar de religar o console, que custa ~15 min de injeção); o envio o recarregou
  sozinho. Critério 1: % da página × barra do PS4 medida pelos pixels do print (CapturaX): 18,1 × 17,8–18,5
  e 25,4 × 25,3–25,7 (< 1 ponto). Critério 2 (fechar e reabrir a aba) e 4 (The Heist entrou no fim) ok.
  Critério 3: ao reabrir o `serve`, a interface voltou com o mesmo `task_id` e a % certa e o PS4 retomou o
  download (+287 MB), mas a velocidade caiu até zero e ~1 min depois o console descartou a tarefa
  (0x80990019); o `/mnt/ext0` estava desmontado: o HD externo (HD de notebook numa case USB) caiu. O
  payload não pediu parar/remover. O patch veio a seguir e foi recusado (0x80990117, base ausente).
  Decisão com o usuário: repetir o SotC no externo **sem interromper** (para ver se o HD aguenta) e
  fazer o teste de reiniciar o `serve` no interno.
- 2026-12-07 (T060): **SotC no externo sem interromper: instalou** (jogo + patch, 19:02–19:11, 30–40 MB/s,
  `/mnt/ext0` montado o tempo todo). Varredura: jogo e patch `external`, LifeSword (licença) e The Heist
  `internal`; selos certos (patch 01.01 instalado; Spider-Man 1.19 como update sobre 01.00). Critérios 1 e
  5 ok. O PS4 parou ~30 s em 41,9% também desta vez e seguiu sozinho: é um ponto do PKG que o console
  processa; na primeira rodada o reinício do `serve` caiu nessa pausa e o HD sumiu junto.
- 2026-12-07 (T060): **critério 3 no interno: ok.** Patch 1.19 do Spider-Man (16,3 GB): `serve` fechado
  em 25% (19:16:27) e reaberto ~10 s depois; voltou com o mesmo `task_id` (118) e a % certa e seguiu a
  ~30 MB/s, sem queda, até concluir (19:23:49); selo passou a Instalado 01.19. Logo, reiniciar o
  servidor não derruba a tarefa; a falha da primeira rodada fica com o HD externo (sozinho ou por ficar
  ocioso tempo demais e não voltar a girar com a energia da USB: hipótese, não conferida). **T060
  concluído: critérios 1–6 aceitos.**
- 2026-12-07 (T060, observação): o PS4 guarda a tarefa no próprio disco (`/mnt/ext0/user/bgft`); com o HD
  religado ele retomou a tarefa antiga, mas o servidor já tinha dado o item como falho e responde 404 ao
  token velho, e o console desistiu. Possível melhoria (fora da v1): manter o token de um item que falhou
  por "tarefa sumiu" até alguém tirá-lo ou tentar de novo.

## Mini-specs desta versão
Mudanças que não estavam no plano inicial, cada uma com spec própria:
- [Política de reenvio do payload](../20261207-0931-payload-reenvio/spec.md) — concluída
- [Fila e interface agrupadas por Title ID](../20261207-0931-fila-por-title-id/spec.md) — concluída
- [Descoberta do PS4 na rede](../20261207-1103-descoberta-ps4/spec.md) — concluída
- [Redesenho da interface](../20261207-1136-redesenho-interface/spec.md) — concluída
- [Interface em pt-BR e inglês](../20261207-1136-idiomas-pt-en/spec.md) — concluída
- [Revisão de design da interface](../20261207-1136-revisao-design/spec.md) — concluída
- [DLC só licença](../20261207-1136-dlc-so-licenca/spec.md) — concluída
- [Direção visual “Manifesto de carga”](../20261207-1148-visual-manifesto-de-carga/spec.md) — concluída
- [Payload preso sem porta (EADDRINUSE)](../20261207-1309-payload-porta-presa/spec.md) — concluída
- [PKG dividido como um arquivo só](../20261207-1715-pkg-dividido-arquivo-unico/spec.md) — concluída
- [Ajustes de interface: Title ID, armazenamento e espaço](../20261207-1925-ajustes-interface/spec.md) — concluída
- [Release da v1](../20261207-2002-release-v1/spec.md) — em andamento

## Console de teste
- PS4 no firmware **11.00**, GoldHEN **2.4b18.x** (usuário acha que b18.14, reinjetado em 2026-12-07), via modchip Lucyfox (PPPwn), injeção ~15 min; **PS4 Slim**.
- Payload compilado com offsets de kernel do 11.00 (o SDK cobre). Suporte a outros firmwares vem do SDK,
  mas só o 11.00 é testado.

## Perguntas em aberto
- (respondida) PKGs de teste: `E:\Games\Games\#Downloads\PS4` — só leitura.
