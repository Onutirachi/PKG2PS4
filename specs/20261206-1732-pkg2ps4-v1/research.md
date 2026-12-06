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
| 0x80990004 | argumento inválido (visto com DLC só-licença) |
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
