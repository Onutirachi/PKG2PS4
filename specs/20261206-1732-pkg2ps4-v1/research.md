# Pesquisa — PKG2PS4 v1

Coletada em 2026-12-06. Itens marcados **[não verificado]** precisam de teste no console.

## 1. Payloads existentes (só referência — não copiar código)

| Projeto | Licença | Observação |
|---|---|---|
| cfgcodelab/PS4-RPI-Payload | **nenhuma** (todos os direitos reservados) | origem do payload do projeto de referência |
| neeitr0n/ps4-rpi-payload | MIT, mas relicencia código sem licença | proveniência duvidosa |
| flatz/ps4_remote_pkg_installer | nenhuma | app (não payload); API original na porta 12800 |
| marcussacana/DirectPackageInstaller | GPL-3.0 | payload one-shot |
| pinkyBOZZ/PS-Package-Pusher | MIT, Rust | cliente do RPI 3.58; bom para ver servidor Range e códigos de erro |

Fluxo usado por todos (design, não código):
1. `jailbreak()`; carregar `/system/common/lib/libSceAppInstUtil.sprx` e `libSceBgft.sprx`
   (syscall 594 = dynlib_load_prx, 591 = dynlib_dlsym).
2. `sceAppInstUtilInitialize()`; `sceBgftServiceIntInit({mmap 1 MiB, 0x100000})` — `0x80990001` = já iniciado (ok).
3. Usuário: `sceUserServiceGetForegroundUser`, fallback `0x10000000`.
4. Parâmetros: `entitlement_type=5`, `playgo_scenario_id="0"`, `option=0x10000` (DISABLE_CDN_QUERY_PARAM),
   `id`=content_id, `contentUrl`, `contentName`, `iconPath`, `packageType`, `packageSize`.
5. Jogo/DLC: `sceBgftServiceIntDownloadRegisterTask`; patch: `sceBgftServiceIntDebugDownloadRegisterPkg`.
   Depois `sceBgftServiceDownloadStartTask` (ou variante PlayGo).
6. Progresso: `sceBgftServiceDownloadGetProgress(task_id, &p)` (fallback `...IntDownloadGetProgress`).
   Struct `SceBgftTaskProgress { u32 bits; i32 errorResult; u64 length, transferred, lengthTotal,
   transferredTotal; u32 numIndex, numTotal, restSec, restSecTotal; i32 preparingPercent, localCopyPercent; }`.
7. Controle: pause / resume / stop / unregister por task_id. Para cancelar: stop, esperar ≥1,5 s, unregister.

Defeitos dos payloads existentes a evitar: roteamento por `strstr` no request inteiro; um único thread que
dorme 1 s por loop; o payload baixa o cabeçalho do PKG por conta própria (bloqueia o servidor); título não
escapado no JSON; erros de parse ignorados; tratamento errado de `0x80990015`; bind duplicado em loop infinito.

Limites BGFT (flatz `bgft.h`): `contentUrl` ≤ 0x800, `id` ≤ 0x30, `contentName` ≤ 0x259, `iconPath` ≤ 0x800.
Flags: ENABLE_PLAYGO 0x4, INTERNAL 0x80, DISABLE_CDN_QUERY_PARAM 0x10000.

**PKG dividido (_0, _1…)**: BGFT aceita como `contentUrl` um *manifesto JSON estilo CDN*
(`originalFileSize`, `packageDigest`, `numberOfSplitFiles`, `pieces[{url,fileOffset,fileSize,hashValue}]`)
e baixa as partes sozinho (é o que o flatz faz). Nosso PC pode servir esse manifesto.

### Códigos de erro (fontes divergem)
| Código | Significado |
|---|---|
| 0x80990001 | BGFT já iniciado → ok |
| 0x80990004 | argumento inválido (visto com DLC só-licença registrada como `PS4AL`; §18) |
| 0x80990015 | já existe tarefa antiga (falha/fila) do mesmo conteúdo → unregister ou apagar em Notificações > Downloads |
| 0x80990019 | tarefa não existe |
| 0x80990039, 0x80A30026, 0x80990085 | espaço insuficiente |
| 0x80990086 | downloads antigos na lista de notificações |
| 0x80990088 | mesmo app já instalado (flatz devolve sucesso com task_id −1) |
| 0x80991404 | console recebeu HTTP 404 ao baixar (0x80991xxx ≈ status HTTP **[não verificado]**) |

## 2. Toolchain do payload

**Escolha: Scene-Collective ps4-payload-sdk** (https://github.com/Scene-Collective/ps4-payload-sdk).
- Único que gera `.bin` cru aceito pelo BinLoader do GoldHEN (9090). Mantido (fw 3.00–14.04).
- gcc + objcopy no Linux → WSL Ubuntu ou o Dockerfile do próprio SDK.
- Tem sockets sceNet, scePthread, `printf_notification`, `jailbreak()`. Bgft/AppInstUtil resolvidos em
  runtime (syscall 594/591).
- **Sem arquivo de licença.** Uso pessoal ok; se um dia distribuir, rever.
- Alternativa: ps4-payload-dev/sdk (John Törnblom) — ELF para elfldr, GPLv3; aceitação pelo BinLoader
  do GoldHEN **[não verificado]**.

Residência: `_main` cria thread com `scePthreadCreate` e retorna 0 (libera o BinLoader). Em qual processo
roda e se sobrevive a rest mode **[não verificado]**.
Evitar dupla execução: antes do bind, `GET /health` em 127.0.0.1; se responder, notificar e sair.

GoldHEN: última release 2.4b18 (fw até 11.00). Firmware > 11.00 usa lua-loader/elfldr.

## 3. Como o BGFT baixa por HTTP (observado no RPI 3.58, mesmo serviço)
- Sem HEAD. Antes da instalação, 2 GETs pequenos com Range (cabeçalho) em conexões separadas.
- Depois: `bytes=65536-11010047` e blocos de **exatamente 512 MiB**, em uma conexão keep-alive.
- Sempre um único intervalo `a-b`; offsets > 4 GB ok; ao retomar, `bytes=<n>-` (aberto).
- Pode acrescentar **query string** na URL → servidor deve ignorar `?…`.
- Responder 206 + Content-Range + Content-Length; 200 + Content-Length; 416 + `bytes */size`;
  `Accept-Ranges: bytes`; suportar várias conexões simultâneas.
- Tarefa concluída continua registrada com 100%; tarefa com falha bloqueia reinstalação (0x80990015)
  → fazer unregister quando falhar.

## 4. Formato PKG (big-endian)

Cabeçalho:
| Off | Tipo | Campo |
|---|---|---|
| 0x000 | u32 | magic `7F 43 4E 54` |
| 0x010 | u32 | entry_count |
| 0x018 | u32 | entry_table_offset |
| 0x040 | char[0x24] | content_id (`UP0001-CUSA09311_00-XXXXXXXXXXXXXXXX`); title_id em 0x47 (9) |
| 0x074 | u32 | content_type: 0x1A GD (jogo/patch), 0x1B AC (DLC), 0x1C AL (DLC só licença), 0x1E DP (delta patch) |
| 0x078 | u32 | content_flags (patch: 0x00100000, 0x40000000, 0x60000000…) |
| 0x430 | u64 | package_size |

Tabela de entradas: `entry_count` × 0x20 bytes: `u32 id, filename_offset, flags1, flags2, offset, size; u64 pad`.
`flags1 & 0x80000000` = criptografada (pular). IDs: **0x1000 param.sfo**, **0x1200 icon0.png**,
0x1220 pic0.png, 0x1006 pic1.png. Em fPKG e em PKG oficial, param.sfo e icon0 vêm em claro.

PARAM.SFO (little-endian, magic `\0PSF`): header 0x14 (`version, key_table_start, data_table_start,
entry_count`), índice de 0x10 por entrada (`u16 key_off, u16 fmt, u32 len, u32 max_len, u32 data_off`).
fmt 0x0004 utf8 sem NUL, 0x0204 utf8 com NUL, 0x0404 int32.
Chaves: TITLE (TITLE_00..29 localizados), TITLE_ID, CONTENT_ID, CATEGORY, APP_VER, VERSION, SYSTEM_VER, APP_TYPE.
CATEGORY: `gd` jogo, `gp` patch, `ac` DLC/tema, outros `gd*`/`gp*` apps e patches de app.

PKG dividido: divisão crua de bytes, ordenada pelo número após o último `_`. Metadados vêm da parte 0;
soma das partes = package_size.

Referências: LibOrbisPkg (`PKG/PkgReader.cs`, `Entry.cs`, `Enums.cs`, `SFO/ParamSfo.cs`), shadPS4
(`src/core/file_format/psf.cpp`).

## 5. Conteúdo instalado no PS4

**FTP do GoldHEN, porta 2121**, qualquer usuário/senha. Código fechado, linhagem FTPS4: usar só
PASV + LIST + SIZE + RETR (+ ABOR). Respostas podem terminar em `\n`; `SIZE` pode vir `213: n`;
LIST trunca tamanhos > 4 GiB (usar SIZE). Tentar MLSD/FEAT/REST só como bônus.

| Conteúdo | Interno | Externo |
|---|---|---|
| Jogo | `/user/app/<TID>/app.pkg` | `/mnt/ext0/user/app/<TID>/app.pkg` |
| Patch | `/user/patch/<TID>/patch.pkg` | `/mnt/ext0/user/patch/<TID>/patch.pkg` |
| DLC | `/user/addcont/<TID>/<label16>/ac.pkg` | `/mnt/ext0/user/addcont/...` |
| Meta (icon0.png, param.sfo) | `/system_data/priv/appmeta/<TID>/`, `/user/appmeta/<TID>/` | `.../appmeta/external/<TID>/` |
| Bancos | `/system_data/priv/mms/app.db`, `addcont.db` (cobrem os dois discos) | |

- Versão real: ler o param.sfo (entrada 0x1000) do cabeçalho de `app.pkg` / `patch.pkg` / `ac.pkg`
  instalados por RETR parcial (o appmeta pode ficar desatualizado depois de um patch). Usar o maior APP_VER.
- app.db: tabelas `tbl_appbrowse_<userId>` (titleId, contentId, titleName, category, contentSize,
  hddLocation…) e `tbl_appinfo(titleId,key,val)`. addcont.db: tabela `addcont(title_id, dir_name,
  content_id, title, …)`. Copiar e abrir **só leitura**; pode estar levemente desatualizado; nunca gravar.
  Baixar também `-wal`/`-journal` se existirem.
- DLC `ac.pkg` < 5 MB ≈ só licença (AL).
- Payload próprio pode expor `sceAppInstUtilAppExists(titleId,&exists)` como fallback (só jogo base;
  também acusa placeholders incompletos).

## 6. Observado nos PKGs reais do usuário (2026-12-06)

Pasta de teste: `E:\Games\Games\#Downloads\PS4` (22 PKGs, ~290 GB; nenhum dividido). Todos leram certo
em 0,14 s no total (`pkg2ps4 inspect`).
- Jogos: tipo 0x1A, flags 0x0A000000, CATEGORY `gd`.
- Updates/backports: tipo 0x1A, flags 0x62300000 ou 0x62100000, CATEGORY `gp`; APP_VER = versão do update.
- DLC com dados: tipo 0x1B; DLC só licença: tipo 0x1C (poucos KB). VERSION 01.00; sem SYSTEM_VER.
- Update e jogo do mesmo título têm o **mesmo CONTENT_ID**: diferenciar por tipo (CATEGORY).
- Um update (Crash 1.07 backport) **não tem icon0** → a interface usa o ícone de outro PKG do mesmo TITLE_ID.
- SYSTEM_VER dos backports continua o original (ex.: 8.50 num backport para 5.05): só informativo.
- Alguns títulos têm espaços duplos ("Trilogy  Stormy") → normalizar espaços na exibição.

## 7. Primeiro teste no console (T020, 2026-12-06)

PS4 11.00 + GoldHEN 2.4, IP 192.168.0.92. O PC que envia é 192.168.0.10.
- O payload antigo do projeto de referência (RPI do neeitr0n) continuava residente na **porta 12800**.
  O nosso payload passou a usar a **12850** para não colidir com nenhum RPI (flatz 12800, rawblue 12801).
- Depois de carregar o RPI antigo e o nosso por cima, o BinLoader ficou num estado ruim: aceitava o envio
  (notificação "payload recebido de 192.168.0.10"), mas o payload não executava (nem o log era criado).
  **Reiniciar o PS4 e recarregar o GoldHEN resolveu.** Não sabemos qual dos envios causou isso.
- Com o console limpo, o payload 0.1.1 subiu em 0,5 s: `jailbreak()=0`, `get_firmware()=0x44c` (1100),
  thread criada, bind/listen ok, `/health` estável.
- Log do payload em `/data/pkg2ps4-payload.log`, lido por FTP (`curl ftp://<ps4>:2121/data/...`).
  Funciona e foi essencial para diagnosticar.
- GoldHEN mostra a notificação "payload recebido de <ip>" a cada envio ao BinLoader.
- Diferenças da 0.1.0 para a 0.1.1 (não sabemos se alguma era necessária, porque o console também foi
  reiniciado): notificar antes de criar a thread; identificador da thread global e sem detach; accept com
  estrutura de endereço em vez de NULL.

## 8. Primeira instalação real (T023, 2026-12-06)

DLC "GTA V: Pre-order Cash Bonus" (PS4AC, 1,6 MB) instalada com `pkg2ps4 install` e payload 0.2.1:
- No 11.00 todas as funções resolvem: `sceBgftServiceIntDownloadRegisterTask`,
  `...IntDebugDownloadRegisterPkg`, `sceBgftServiceDownloadStartTask` (**não há** variante PlayGo),
  `...GetProgress`, pause/stop/unregister, `sceAppInstUtilAppExists`, `sceUserServiceGetForegroundUser`.
- `sceUserServiceInitialize` devolve 0x80960003 (já iniciado pelo processo) — inofensivo.
- Tarefa registrada (task 91) e concluída em ~1 s; progresso do console 100% (prep 100, cópia 100).
  O campo `bits` varia (0x3BD67DCE → 0x3BD67DD3); significado desconhecido.
- O Windows Firewall não impediu o PS4 de baixar do PC na porta 12860.
- **Bug encontrado:** tabelas estáticas com ponteiros (rotas, nomes de função) quebram no payload, que
  roda em endereço desconhecido sem relocação. O 0.2.0 respondia 404 em todas as rotas POST. Corrigido no
  0.2.1 e o build agora falha se houver seções `.data.rel*`/`.got`.
- Payload antigo travado na porta: o novo usa a próxima livre (12850–12853) e o PC procura em todas.
  Evita reiniciar o PS4 quando uma versão antiga não aceita `/api/shutdown`.

## 9. FTP do GoldHEN na prática (T041, 2026-12-06)
- Banner: `220 GoldHEN FTP server v2.2`. `USER anonymous` responde **230** direto (sem PASS). Sem EPSV
  (502); PASV responde com o IP real do console. `TYPE I`, `CWD` (absoluto e relativo), `PWD`, `REST`,
  `RETR`, `ABOR` funcionam; leitura parcial com ABOR deixa a conexão de controle usável.
- **SIZE é truncado em 32 bits**: `/user/app/CUSA00411/app.pkg` tem 44.755.910.656 bytes no LIST e
  1.806.237.696 no SIZE (= valor mod 2³²). Tamanho confiável só pelo LIST.
- `LIST` traz `.` e `..`; linhas no formato `drwx------ 2 0 0 512 Dec  6 2026 CUSA00411`.
- `/user/app/<TITLE_ID>/` tem `app.pkg`, `app.pbm`, `app.json`, `app.xml`. Em `/user/app` também aparecem
  pastas de sistema (`NPXS39041`), de PS2 (`SLUS21351`) e `gbt`.
- `/mnt` lista `ext0` (tamanho 0 neste momento), `usb0`…`usb7`, `disc`, `pfs`, `sandbox`, `rnps`.
- **Não implementa ABOR** (responde `502` uns 300 ms depois). Para ler só o começo de um arquivo: fechar a
  conexão de dados e esperar a `426 Connection closed; transfer aborted.` Mandar ABOR desalinha as
  respostas seguintes (o 502 atrasado vira resposta do próximo comando).
- Uma sessão por vez: uma conexão nova logo depois de outra pode ser recusada por alguns instantes.
- Varredura completa (`pkg2ps4 installed`): com a rede ociosa, **27 itens em 4,2 s** (nomes e versões
  certos). Durante a instalação do CoD a mesma varredura levou 149 s: cada resposta levava ~300 ms porque o
  PC estava mandando o PKG a toda velocidade e os outros pacotes esperavam na fila (ping Windows→PS4 287 ms e
  Linux→PC 313 ms durante a transferência; 0 ms depois). Tudo é cabeado (confirmado pelo usuário).
- O PC sai para a rede pelo switch virtual do Hyper-V (`vEthernet (Ethernet Bridge)` sobre a Intel I225-V
  de 1 Gbps). A instalação ficou em ~12 MB/s (~100 Mbit/s): suspeitar de um elo de 100 Mbit/s (porta do
  switch/cabo do PS4) ou do bridge; medir servindo o mesmo PKG da máquina Linux.
- Testes do Windows pelo Git Bash: caminhos como `/user/app` passados ao executável viram
  `C:/Program Files/Git/user/app`; usar `MSYS_NO_PATHCONV=1`.

## 10. Payload morreu durante a instalação grande (2026-12-06)
- CoD Black Ops II (32,5 GB, task 92): o payload 0.2.1 respondeu ao progresso a cada segundo até 1382 s
  (49,7%). Em 1386 s pararam de responder **as duas instâncias** (0.2.0 travado na 12850 e 0.2.1 na
  12851): todas as portas 12850–12853 fecharam. Nada no log do payload depois do registro da tarefa.
- O download (BGFT) continuou sozinho: o PC seguiu servindo o arquivo normalmente.
- Nesse intervalo eu rodava varreduras pelo FTP do GoldHEN (leituras parciais de `app.pkg` de 20–80 GB,
  com ABOR que o servidor não implementa; uma conexão recusada e um timeout de 10 s logo antes).
- Reenviar o payload depois disso: o BinLoader (9090) aceita os bytes, mas o `_main` não roda (nenhuma
  linha no log, nenhuma porta aberta) — o mesmo sintoma de §7, que só passou reiniciando o PS4.
- Resultado: o PC terminou de servir os 32,5 GB em 2773 s (~11,7 MB/s médios) e, ~1 min depois, o PS4
  mostrava "Pronto para usar. Call of Duty®: Black Ops II" em Notificações. A instalação real funciona de
  ponta a ponta mesmo sem o payload acompanhando; a fase "instalando" depois da transferência é curta.
- Hipóteses: (a) o processo que hospeda os payloads do GoldHEN caiu ou travou, levando as duas instâncias;
  (b) algo no nosso payload (ex.: chamadas de progresso por ~23 min) derrubou o processo; (c) o uso do FTP
  afetou o mesmo processo. Investigar no T024: depois de reiniciar, (1) instalar sem usar FTP e ver se o
  payload sobrevive; (2) com o payload ocioso, rodar a varredura pelo FTP e ver se ele sobrevive.

## 11. Onde está o limite de ~12 MB/s (2026-12-06)
Medido com o payload caído (sem risco para o teste de §10), lendo 300 MB de `/user/app/CUSA00411/app.pkg`
pelo FTP do GoldHEN:
- PS4 → PC (Windows, `pkg2ps4 ftp get`): ~11 MB/s.
- PS4 → Linux (curl, placa em 1000 Mb/s): 11,7 MB/s.
- Linux → PC (SSH, aes128-gcm, 500 MB): 111 MB/s.

O PC e o bridge do Hyper-V passam de gigabit; o PS4 entrega ~100 Mbit/s nas duas direções e para qualquer
máquina. O gargalo está no elo do PS4 (porta do switch, cabo ou negociação da placa do console). Não é
problema do programa. Sugerir ao usuário trocar o cabo/porta do PS4 e conferir o LED de velocidade do switch.
Obs.: curl no FTP do GoldHEN precisa de `--disable-epsv` e de offset abaixo do SIZE truncado (§9).
- Depois de o usuário recrimpar o cabo do PS4: mesmos números (PS4 → PC ~11 MB/s, PS4 → Linux 11,7 MB/s).
  Próximo a isolar: porta do switch (usar a do PC) e cabo (usar o do PC).
- 2026-12-07: segunda recrimpagem e depois troca do cabo: continua PS4 → PC ~11 MB/s, PS4 → Linux 11,7 MB/s.
  Cabo descartado. Falta isolar a porta/equipamento no caminho (testar o PS4 na porta do PC) e, por último,
  a placa do console.
- Em repouso o PS4 sai da rede (sem ping, 9090 e 2121 fechadas); depois de acordar o FTP do GoldHEN veio
  desligado e precisou ser religado no menu (dado para o T024).
- Causa provável: o GoldHEN entra por um modchip (Lucyfox Pico Mini B, PPPwn) soldado internamente nos
  terminais do RJ45 do PS4. Mesmo desligado depois da injeção, ele continua eletricamente nos pares
  (derivação/capacitância), o que costuma impedir gigabit (4 pares, alta frequência) e deixar só 100 Mbit/s
  (2 pares). Bate com: troca de cabo sem efeito, PC e Linux iguais, teto exato de 11,7 MB/s. Confirmar pelo
  LED/página do switch ou trocando a porta. Limite de hardware: o programa não muda; esperar ~11,7 MB/s.
- Wi-Fi do PS4 (IP 192.168.0.200, mesmo teste): PS4 → PC ~4,1 MB/s, PS4 → Linux 3,6 MB/s, ping 5–6 ms.
  Mesmo em 100 Mbit/s, o cabo é ~3× mais rápido; recomendar cabo para PKGs grandes. O IP muda conforme a
  interface (cabo .92, Wi-Fi .200): a configuração do IP precisa ser fácil de trocar (T052).
- Console: **PS4 Slim** (porta gigabit). Cabo conferido pelo usuário com testador (8 vias ok) e num notebook
  (~500 Mbit/s, o plano contratado). Conclusão: o limite de 100 Mbit/s está dentro do console: o modchip
  soldado nos terminais do RJ45 ou dano da solda num par do conector/transformador. Não tem solução por
  software. Confirmação sugerida: "Testar conexão à Internet" do PS4 com cabo (esperado ~90–95 Mbit/s).
  O Slim tem Wi-Fi 5 GHz: medir de novo forçando 5 GHz.
- Wi-Fi 5 GHz pelo hotspot do Windows (MediaTek MT7922, PS4 em 192.168.137.89; o PS4 não enxerga o 5 GHz do
  roteador do usuário): **PS4 → PC 22,6 MB/s, PC → PS4 19,0 MB/s** (STOR de 300 MB em /data, apagado depois).
  A 1ª leitura logo após conectar deu 11,9 MB/s. Confirma que o PS4 passa de 100 Mbit/s: o limite do cabo é
  físico na porta do console. Sugestão ao usuário: 5 GHz do roteador em canal 36–48 (fora de DFS) com nome
  próprio. Script do hotspot (temporário) no scratchpad da sessão (WinRT NetworkOperatorTetheringManager).
- FTP do GoldHEN: `RETR` com REST de 3.000.000.000 respondeu **550**; com 1.200.000.000 funciona. O REST
  parece limitado a 2³¹ (assinado 32 bits). Ler o fim de um app.pkg maior que 2 GB pelo FTP não funciona.
- **5 GHz do roteador** (usuário forçou a faixa; PS4 em 192.168.0.200, ping 2–6 ms): PS4 → PC 25–28 MB/s,
  PC → PS4 24,0 MB/s, PS4 → Linux 27,6 MB/s. Mais que o dobro do cabo (~11,7). Passa a ser a ligação
  recomendada neste console enquanto a porta de rede estiver limitada. Hotspot do PC desligado.

## 12. T024 — repouso e payload (2026-12-07)
- Depois do incidente de §10 o PS4 passou por repouso (sem reiniciar). Ao acordar, BinLoader e FTP precisaram
  ser religados no menu do GoldHEN. Enviar o payload 0.2.1 (Wi-Fi, 192.168.0.200): BinLoader aceitou, o
  `_main` não rodou (nenhuma linha nova no log, portas 12850–12853 fechadas). **O repouso não limpa o estado
  que impede novos payloads de rodar**. Correção: o usuário confirmou que o PS4 **tinha sido reiniciado**
  (e o HEN reinjetado) antes, durante os testes de cabo; depois disso houve repouso. Então o "aceita e não
  roda" não é só resto do incidente de §10.
- Reinício + HEN reinjetado (Wi-Fi, .200): BinLoader 9090 e FTP abertos. Li o log pelo FTP (veio vazio) e
  mandei o payload: a conexão à 9090 falhou no meio e **o console travou e reiniciou**. Não se sabe se foi o
  payload, o FTP logo após a injeção, ou instabilidade do HEN recém-injetado.
- A referência (RPI, cfgcodelab/neeitr0n) usa o mesmo padrão nosso (`_main` cria thread e retorna 0), uma
  thread só, accept não bloqueante com sleep de 1 s e refaz o socket em erro. Ela pede no GoldHEN
  "Enable BinLoader Server" **e "Enable Rest Mode Support"**, e o RPI sobrevive ao repouso (instala em repouso
  com "Permanecer conectado à Internet").
- A injeção do HEN (Lucyfox/PPPwn) leva ~15 min. Objetivo do usuário: nunca precisar reiniciar/reinjetar
  por causa do nosso payload; usar repouso em vez de desligar.
- Reinício + GoldHEN 2.4b18.x novo (usuário acha b18.14), Wi-Fi .200: payload 0.2.1 enviado **uma vez**, sem
  ler FTP antes: subiu na 12850 na hora.
- **Instalação pela fila (`pkg2ps4 serve` + API), sem FTP:** Crash Bandicoot completo (jogo 22,7 GB, patch
  1.07, 2 DLCs) em ~14 min (tasks 94, 96, 97, 98), 24–39 MB/s, % do PC = % do console o tempo todo. Payload
  respondeu do começo ao fim (3 de 57 `/health` com timeout de 3 s durante a transferência, com o Wi-Fi
  cheio). Jogo: PC terminou de servir em ~700 s, "concluído" ~15 s depois (regra dos 15 s sem conexão).
  Obs.: não passou dos 23 min do incidente (§10); a hipótese "polling longo derruba" segue aberta, mas
  14 min de progresso a cada segundo passaram sem problema.
- **FTP com o payload ocioso:** 5 varreduras seguidas (`pkg2ps4 installed`, 29 itens em ~6 s cada) e o
  payload seguiu respondendo depois de cada uma. O FTP sozinho não derruba o payload.
- **Repouso (T024):** com o payload 0.2.1 ocioso, PS4 em repouso por ~3 min: ficou fora da rede o tempo todo
  (1 ping em 12 respondeu; payload, 9090 e 2121 mudos). Não se confirmou se "Permanecer conectado à Internet"
  e o "Rest Mode Support" do GoldHEN estavam ligados. Ao acordar: **o payload respondeu de primeira, sem
  reenvio**; `/api/app/exists` e `/api/task/progress` funcionaram; BinLoader e FTP voltaram ligados.
  Instalar *durante* o repouso (como a referência anuncia) fica sem testar.
- Conclusão sobre "precisa reiniciar": o envio único com o HEN recém-carregado funciona e o payload aguenta
  repouso, instalação longa e FTP. O "aceita e não roda" apareceu depois de reenvios sobre instâncias
  existentes e após repouso com o payload morto. Regra: **nunca reenviar se algum payload responde; reenviar
  no máximo uma vez quando nenhum responde** (hoje o worker tenta a cada 30 s durante a transferência).

## 13. T025 — sondar o console sem tocar no BinLoader (2026-12-07)
- Para saber se o console está na rede quando nenhum payload responde, conectamos na 12850. Com o payload
  0.2.1 na 12850, as portas livres 12852 e 12853 do PS4 (Wi-Fi, .200) responderam **conexão recusada**
  (RST), em ~2,05 s no Windows (ele repete o SYN depois do RST); no Linux a recusa é imediata. Console
  fora da rede dá tempo esgotado ou "host inalcançável".
- Não sondamos a 9090: não se sabe o que o BinLoader faz com uma conexão que fecha sem bytes, e qualquer
  conexão a ele pode ser tratada como envio de payload.
- `pkg2ps4 payload send` (sem `--force`) com o 0.2.1 rodando: usou o existente e não enviou nada.

## 14. T042 — varredura do instalado pelo servidor (2026-12-07)
- `pkg2ps4 serve` com o console no Wi-Fi (.200), fila vazia: a varredura ao abrir terminou em ~4 s com 28
  itens (inclui o NPXS39041 de sistema, que tem `app.pkg`); `installed.json` com 11,8 KB. `POST
  /api/installed/scan` devolveu 202 e o SSE mandou o evento `installed` com o resultado novo.
- Payload 0.2.1 respondeu `/health` logo depois das duas varreduras (mais um caso de FTP com o payload
  ocioso sem derrubá-lo, como no T024).

## 15. T040 — biblioteca na pasta real (2026-12-07)

`pkg2ps4 library "E:\Games\Games\#Downloads\PS4" --data <tmp>`: 42 PKGs (o usuário está baixando mais
jogos durante o teste). Primeira varredura 0,05 s (arquivos já no cache do sistema), segunda 0,00 s com
31 do cache e 11 relidos (os incompletos, que por regra não ficam em cache). 7,0 MB de ícones e estado.
- 14 com erro, todos downloads em andamento: cabeçalho todo zerado (arquivo pré-alocado do tamanho
  final, ex.: God of War Ragnarok 95,8 GB) ou arquivo menor que o `package_size` do cabeçalho (Bloodborne
  29,4 de 31,4 GB). Antes viravam "não é um PKG" e "PKG dividido incompleto"; agora têm mensagem própria.
- Nomes como `1_EP9000-…-A0100-V0100.pkg` (prefixo numérico) não são confundidos com PKG dividido.
- Updates sem icon0 (Crash 1.07, Shadow of the Colossus 1.01) e uma DLC de licença sem ícone: a interface
  usa o ícone do jogo base do mesmo Title ID (§6).
- Dois updates do RDR2 1.32 em arquivos diferentes aparecem como dois itens (mesmo CONTENT_ID e versão):
  esperado, o caminho é a chave.

## 16. T043 — selos com a biblioteca real × console (2026-12-07)

`pkg2ps4 serve` numa pasta de dados temporária, pasta `E:\Games\Games\#Downloads\PS4` cadastrada pela API,
varredura do console (28 itens) e `GET /api/library/badges`. Todos os selos conferem com o que está no PS4:
- GTA V, Crash (jogo, patch 1.07, 2 DLCs de fase), RDR2 (jogo, patch 1.32 nos dois arquivos, 2 DLCs) e os
  três GTA Definitive (jogo + patch 1.04): `installed`.
- CoD BO2: jogo `installed`; patch 1.10 `update` (console em 1.00, sem patch); as duas DLCs `new`.
- Bloodborne e Shadow of the Colossus (jogo): `new`; patch e DLC do Colossus: `base_missing`.
- DLCs do God of War (CUSA07412) `base_missing`: o jogo base dele é um download em andamento (sem selo).
- `3_EP9000-CUSA11993_00-00000000PREORDER.pkg` tem Title ID CUSA11993, e o jogo do mesmo lote é CUSA11995:
  DLC com Title ID de outra região não casa com o jogo e ficaria `base_missing` mesmo com ele instalado.
  Não tratado (o PKG do jogo ainda está baixando); observar quando acontecer.
- Itens com erro (downloads em andamento) ficam sem selo.

## 17. Descoberta do PS4 na rede (2026-12-07, para o T054)
- O PS4 responde ao protocolo de descoberta do próprio sistema (o do Remote Play / Second Screen), sem
  GoldHEN nem payload. O PC manda por UDP, em broadcast, para a porta **987**:
  `SRCH * HTTP/1.1
device-discovery-protocol-version:00020020
`.
- Teste do Windows (broadcast para 255.255.255.255 e 192.168.0.255): o console de teste (Wi-Fi, .200)
  respondeu em 0,10 s:
  `HTTP/1.1 200 Ok` · `host-id:2CCC44563FEE` · `host-type:PS4` · `host-name:PS4-341` ·
  `host-request-port:997` · `device-discovery-protocol-version:00020020` · `system-version:11008001`.
- `system-version` 11008001 = firmware 11.00. Pelo que se sabe do protocolo, em repouso a resposta é
  `620 Server Standby` (só se o console continuar na rede no repouso); **não testado**.
- `host-id` **não** é o MAC da placa ativa: com o console no Wi-Fi (.200), o ARP dá `e8:d8:19:a4:f0:91`
  e o `host-id` é `2CCC44563FEE` (prefixo Sony 2C:CC:44). Provavelmente o MAC do cabo ou um ID fixo;
  mudança entre Wi-Fi e cabo não conferida (T054).
- O console responde **de uma porta qualquer** (ex.: 58925), não da 987, para a porta de origem do
  pedido, também a pedido direto (unicast). Firewall com estado não liga a resposta ao pedido: no
  Linux de build (ufw ativo) nada chega, nem por broadcast nem direto. No Windows chega. Saída: porta
  de origem fixa (12987) para o usuário liberar.
- Pode falhar com isolamento de clientes no roteador ou se o broadcast sair pela placa errada (VPN,
  Hyper-V).

## 18. DLC só licença (AL) e o índice de licenças (T035, 2026-12-07)
- **Resultado: `PS4AC` serve; só licença é o normal.** O Package Installer do GoldHEN (Debug Settings,
  PKG em `/data/pkg`, que ele lê) instalando o Preorder Armor do GoW Ragnarök (AL nunca antes no
  console, com título e ícone no PKG) gravou só `GOWRAGNAROKPREOR` no `.idx` e a notificação
  concluída: nada em `addcont`, `addcont.db` ou `appmeta`. Igual ao nosso `PS4AC`.
- Antes disso parecia defeito: fica só a licença; o add-on aparece no PS4 sem nome e com ícone "?"
  (falta a linha do `addcont.db` e o `icon0.png` em `/user/appmeta/addcont/<TID>/<rótulo>/`, que as
  DLCs com dados têm). Os três add-ons de teste (SotC LifeSword, CoD BO2 Season Pass e Cosmetic Pack)
  ficaram assim no console.
- A referência (payload RPI do PS4-rPKG, `{"type":"direct"}`, que decide os parâmetros sozinho) também
  recusa a LifeSword com 0x80990004 ("Failed to register package"). O bônus do GTA que o usuário instalou
  por ela é DLC com dados (0x1B), não AL.
- Os add-ons quebrados não se apagam sozinhos no PS4: só apagando o jogo inteiro (usuário).
- `sceBgftServiceIntDebugDownloadRegisterPkg` com `PS4AL` → 0x80990006. `sceAppInstUtilInstallByPackage`
  não existe por nome no `libSceAppInstUtil.sprx` do 11.00 (dlsym nulo).
- Registro pelo BGFT com `package_type` `PS4AL` → 0x80990004 na hora do registro (3 de 3 PKGs AL).
  O mesmo PKG com `PS4AC` → aceito, o console baixa (GETs normais com `downloadId`), bits finais 0x1D3,
  `notification.db` com `state=3&runstate=4` (igual às DLCs com dados).
- Onde fica: **não** cria `/user/addcont/<TID>/<rótulo>` e não entra em `addcont.db`. Entra em
  `/user/license/free<prefixo>.idx` e `.rif` (o `.rif` cresce 1 KB por entrada). Fake PKG usa o nome
  `free…`; não sabemos o nome com licença de verdade.
- Formato do `.idx` (little-endian): `ridx`, u32 quantidade de entradas em 4, 1 byte, prefixo do
  content ID (`EP9000-CUSA08809_00`) em 9; entradas de 48 bytes a partir de 0x20: rótulo (16 bytes),
  u64 posição no `.rif` (0x400·n), u64 tamanho (0x400), u64 1, zeros. Uma entrada por conteúdo: jogo e
  cada DLC (com dados ou não). Tamanho = 32 + 48·n.
- Prefixo sem jogo (DLC de outra edição, CUSA11993 com o jogo CUSA11995): o `.idx` só tem as DLCs.
