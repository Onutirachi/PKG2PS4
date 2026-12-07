# Handoff

Atualizado: 2026-12-07 (-03:00)

## Spec ativa
[specs/20261206-1732-pkg2ps4-v1](specs/20261206-1732-pkg2ps4-v1/spec.md) — status: em revisão pelo usuário
(já autorizou começar).

## Estado
- Console de teste: PS4 **Slim** 11.00, GoldHEN 2.4b18.x (via modchip Lucyfox/PPPwn no RJ45; injeção leva
  ~15 min, então evitar qualquer coisa que exija reiniciar). No **Wi-Fi 5 GHz, IP 192.168.0.200**
  (24–39 MB/s); pelo cabo (192.168.0.92) fica em 100 Mbit/s por limitação física (research §11).
  PKGs de teste em `E:\Games\Games\#Downloads\PS4` (só leitura).
- Feito: T001, T002, T010–T014, T020–T025, T030–T036, T040–T044, T050–T056, T058–T060, T063.
- **T060 feito** (spec, Decisões 2026-12-07 T060): critérios 1–6 aceitos com o console. Há um HD
  externo (HD de notebook numa case USB) formatado como armazenamento estendido (`/mnt/ext0`), com o
  SotC (jogo + patch 1.01) instalado nele. Esse HD caiu uma vez, quando o `serve` foi reiniciado na pausa
  natural do PS4 em 41,9%. Sem interrupção ele aguentou; o reinício no interno não derrubou nada.
  Observação para depois da v1: item que falhou por "tarefa sumiu" responde 404 ao token velho se o
  console retomar a tarefa (ex.: HD religado).
- Payload 0.3.0 no console (12850): 1 thread de escuta + 4 de trabalho, rotas exatas (`/health`, `/api/install`,
  `/api/task/{progress,pause,resume,stop,unregister}`, `/api/app/exists`, `/api/storage`, `PUT /api/icon/<cid>`,
  `/api/shutdown`), log em `/data/pkg2ps4-payload.log`.
- PC: `ps4::payload`, `ps4::errors`, `ps4::console`, `ps4::discovery`, `ps4::ftp`, `ps4::installed`, `server::files`,
  `server::jobs`, `server::worker`, `server::installed`, `server::library`, `server::compare`, `server::settings`, `server::discovery`, `server::dialog`, `server::api`, `server::ui` (página em `pc/crates/server/ui/`). CLI: `inspect`,
  `install`, `serve`, `library`, `installed`, `discover`, `ftp`, `payload`.
- **`pkg2ps4 serve` validado no console** (research §12): Crash completo (jogo 22,7 GB + patch + 2 DLCs) pela
  API em ~14 min, % do PC = % do console, payload vivo do início ao fim.
- T024: payload sobrevive ao repouso (responde de primeira ao acordar, sem reenvio). No repouso o PS4 sai da
  rede. FTP com o payload ocioso não o derruba.
- Windows Firewall: o primeiro `pkg2ps4 install` abre a janela de permissão do Windows.
- T025: reenvio do payload segue `ps4::console::ResendPolicy` (spec, Decisões 2026-12-07): nunca envia se algum
  payload responde; console voltando do repouso espera 20 s; uma tentativa só quando nenhum responde. Sondagem
  "console na rede" pela 12850 (RST), nunca pela 9090 (research §13).

## Próximo passo
- **T063 feito** (spec, Decisões 2026-12-07 T063): Title ID em todo pacote (rosa = outra
  edição), nome do jogo maior em 700, selos "Armazen. Interno/Externo" coloridos, espaço do console no
  pé do menu lateral (no celular, faixa recolhível embaixo dos três botões) (payload 0.3.0, já enviado ao console). O `serve` aberto agora é o de `target/t054`
  (`serve --ip 192.168.0.200`). Aprovado pelo usuário na tela.
- **T031 feito** (spec, Decisões 2026-12-07 T031): `ps4::console::ensure_payload_on` com `Ports`
  escolhidas; testes de ponta a ponta com BinLoader e payload simulados.
- **T034 validado no console** (spec, Decisões 2026-12-07 T034): PKG dividido vai como **um arquivo
  só**; a DLC Turf Wars do Spider-Man (1,89 GB) dividida em `_0`/`_1` num ponto ímpar instalou. As
  partes de teste em `D:\PKG2PS4-teste` ficaram para o usuário apagar (a trava do Claude Code
  barra `rm -rf` na raiz do disco).
- **T035 feito** (spec, Decisões 2026-12-07 T035; research §18): DLC só licença vai como `PS4AC` e o
  console grava só a licença (add-on sem nome e com "?", e só com o jogo instalado). Parecia defeito e
  chegou a ser desfeito, mas o Package Installer do GoldHEN faz igual com um AL limpo (GoW Ragnarök),
  então voltou. Varredura lê `/user/license`; dica do selo avisa do "?". Falta você conferir dentro
  de um jogo que o conteúdo liberou (ex.: Season Pass no CoD BO2). O SotC foi apagado pelo usuário
  (reinstalar a base e o patch quando quiser). O payload RPI da referência pode estar rodando na 12800
  até o PS4 desligar.
- Builds de teste: `target/t054/` tem regra no Firewall do Windows (o `target/t034/` não): compilar lá
  com `--target-dir target/t054` evita a janela do firewall (t034/t056/t057 apagados; `target/debug` é o do
  `serve` aberto). Porta 12860 é do `serve` aberto: `install`
  avulso com `--port 12880`.
- **T054 feito** (spec, Decisões 2026-12-07 T054): "Procurar PS4" nas Configurações (lista com nome, IP,
  FW, Ligado/Em repouso, Usar este); sem IP salvo a página procura sozinha e a faixa do topo oferece
  "Usar este"; o `serve` guarda `host-id`/nome e troca o IP sozinho quando o console some e reaparece
  em outro IP (conferido: .201 salvo → .200). CLI `pkg2ps4 discover`. Pedido sai da porta 12987/udp
  (no Linux com ufw/firewalld é preciso liberá-la: o PS4 responde de outra porta e o firewall descarta).
  Falta ver com o console: resposta em repouso (`620`; o console pode sair da rede no repouso) e se
  o `host-id` muda no cabo (não é o MAC do Wi-Fi, então provavelmente não). Para ver na tela, reabrir
  o `serve` com o build novo (o aberto é anterior).
- **T058 feito** (spec, Decisões 2026-12-07 T058): direção visual "Manifesto de carga" no lugar do
  CapturaX: tokens no topo do `app.css`, IBM Plex embutida (`ui/fonts/`, rota `/fonts/*`), logo do
  usuário (`PKG2PS4.svg`) no menu, ícones nos botões óbvios, selo de tipo em cada arquivo, só três
  situações (Instalado, Não instalado, Base ausente). Estrutura do T055 (menu lateral, sem aba Fila,
  filtro Instalando, bloqueios) igual. Conferido só por Edge headless com cópia dos dados e IP falso:
  **falta você olhar na tela real** (`cargo build` e `serve`; a página aberta se recarrega sozinha).
- **T059 feito** (spec, Decisões 2026-12-07 T059): ajustes depois de ver na tela: sem contorno nem
  marcador lateral, faixa de envio no pé da página (saiu o cartão do menu), `/?demo` simula envios sem
  o console, endereços em inglês (`#library`, `#settings`, `#installing`), selo BASE, nome do jogo
  nunca de DLC, sem a palavra "fila" na tela, "Outros arquivos" (sem jogo base + ilegíveis) no fim
  da Biblioteca, barra de progresso grossa, DLC de outra edição ligada ao jogo pelo PARAM.SFO
  (`SERVICE_ID_ADDCONT_ADD_*`; Spider-Man e God of War Ragnarök). Usuário ainda pode pedir ajustes.
- **T056 feito** (spec, Decisões 2026-12-07 T056): página em pt-BR e inglês (idioma do navegador ou
  o escolhido em Configurações › Idioma · Language, guardado no navegador). O que o servidor escreve
  também vai nas duas línguas: crate `pkg2ps4-text` (`Text { pt, en }`, macro `text!`, trait
  `Localized`); a página escolhe com `tx()`. CLI e logs continuam em português. Campo `license` no
  lugar de comparar o `kind`. Biblioteca no estado versão 3: relê os PKGs uma vez ao abrir.
  O `target/debug/pkg2ps4.exe` estava em uso pelo `serve` aberto: o teste foi com `target/t056/`.
- **T057 feito** (spec, Decisões 2026-12-07 T057): crítica de design e ajustes com o usuário. Correção do
  "Instalar tudo" (update de mesma versão ia duas vezes); Cancelar com X; "Depois da base" em cinza;
  menu do celular em duas linhas e ícones no menu; capas de 128 px (96 abaixo de 1100 px); realce do que
  o "Instalar os N" do jogo manda; contagem nos rótulos; arquivo em três andares (nome; selos de tipo,
  SÓ LICENÇA, FW e tamanho em amarelo; arquivo); situação fixa em 148 px e, com a lista abaixo de 500 px,
  embaixo do nome. Depois, as sobras da crítica: falha ao ler o console numa faixa de aviso com frase
  formal, "Salvar" sem azul, alvos de toque de 44 px no celular. Nada pendente da crítica.
  O `serve` aberto do usuário precisa ser reaberto com o build novo para ver.
- **T036 feito** (spec, Decisões 2026-12-07 T036): payload 0.2.2 com uma thread só no `accept` (o
  `sceNetSocketAbort` não acorda quem está preso nele), `SO_REUSEADDR`, shutdown limpo; o servidor anota
  falhas em `failures.log` na pasta de dados. Não reproduzido: o `accept` falhar e o socket ser refeito
  (queda do Wi-Fi); quando acontecer, conferir no log do payload "socket de escuta refeito" sem
  EADDRINUSE. O `serve` (debug) aberto desde as 13:33 embute a 0.2.1: reabrir com o build novo.
- T053 feito e validado: diálogo do `rfd` pela `POST /api/library/pick`, só no próprio PC, abre na frente
  do navegador (janela em primeiro plano como dona; `unsafe_code` agora `deny` com `allow` local).
- **Próximo**: T061 (README, build de release Windows e Linux, ícone do executável) e T062 (suíte de testes
  e fumaça no Linux, na máquina CachyOS). Nenhum dos dois precisa do console.
- Python no Windows: gravar com `newline=''` (senão vira CRLF).
- Linux: mandar o tar por um `ssh … "cat > /tmp/pc.tgz"` separado e só depois rodar o script com
  `bash -s` (os dois no mesmo stdin = código não chega). Em `~/pkg2ps4-build/src/` fica o **conteúdo** de
  `pc/` (extrair com `--strip-components=1`).
- T051 feito: Fila com botões por estado (Pausar, Retomar, Cancelar com confirmação, Tirar, Tentar de novo),
  `POST /api/jobs/{id}/retry` (`Queue::retry`: zera o item, token de URL novo, volta ao grupo do Title ID
  ou ao fim). SSE com `ping` a cada 15 s e `ui` (hash da interface) no `snapshot`; a página reconecta
  sozinha (1–10 s, 40 s sem nada = perdida), mostra a faixa "Sem ligação…" e recarrega se o executável
  mudou. Spec, Decisões 2026-12-07 (T051).
- Testes da interface sem janela: Edge headless com `--remote-debugging-port` e um script Node pelo CDP
  (avaliar `S`/`CONN`, clicar, tirar print); usar `--user-data-dir` próprio e matar só esses processos.
- Prints headless: `msedge --headless --timeout=5000 --screenshot=… URL` (o `--virtual-time-budget` trava,
  porque o SSE nunca termina).
- T040 feito: `server::library` (pastas recursivas + avulsos, cache por caminho/tamanho/data de cada parte,
  ícones em `library-icons/` por hash, estado em `library.json`). Spec, Decisões 2026-12-07 (T040).
- T042 feito: `server::installed` varre o console (ao abrir, a pedido, ao concluir item, a cada 10 min; nunca
  com a fila ocupada). API `/api/installed*`, evento `installed`, `installed.json`.
- T043 feito: `server::compare` dá o selo de cada item da biblioteca. DLC com Title ID de outra região que o
  jogo (ex.: CUSA11993 × CUSA11995) não casa: observar.
- T044: a fila agrupa por Title ID e põe base → patch → DLC só entre os itens que esperam; evento SSE
  `order` quando a inserção é no meio (a interface do T051 deve reordenar por ele).
- Em aberto: o caminho "console acordou e o payload não voltou" (espera de 20 s e envio único) só tem teste
  de unidade; observar quando acontecer de verdade. Instalar com o console em repouso (precisa "Permanecer
  conectado à Internet" e "Rest Mode Support" do GoldHEN; não testado). Hipótese "polling de >23 min derruba o payload" (§10) não foi
  reproduzida nem descartada.
- Notas do FTP (§9, §11): SIZE truncado em 32 bits (usar LIST), sem ABOR, REST falha acima de 2³¹.
