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
- Feito: T001, T002, T010–T014, T020–T025, T030, T032, T033, T040–T044.
- Payload 0.2.1 no console (12850): 4 threads, rotas exatas (`/health`, `/api/install`,
  `/api/task/{progress,pause,resume,stop,unregister}`, `/api/app/exists`, `PUT /api/icon/<cid>`,
  `/api/shutdown`), log em `/data/pkg2ps4-payload.log`.
- PC: `ps4::payload`, `ps4::errors`, `ps4::console`, `ps4::ftp`, `ps4::installed`, `server::files`,
  `server::jobs`, `server::worker`, `server::installed`, `server::library`, `server::compare`, `server::api`. CLI: `inspect`,
  `install`, `serve`, `library`, `installed`, `ftp`, `payload`.
- **`pkg2ps4 serve` validado no console** (research §12): Crash completo (jogo 22,7 GB + patch + 2 DLCs) pela
  API em ~14 min, % do PC = % do console, payload vivo do início ao fim.
- T024: payload sobrevive ao repouso (responde de primeira ao acordar, sem reenvio). No repouso o PS4 sai da
  rede. FTP com o payload ocioso não o derruba.
- Windows Firewall: o primeiro `pkg2ps4 install` abre a janela de permissão do Windows.
- T025: reenvio do payload segue `ps4::console::ResendPolicy` (spec, Decisões 2026-12-07): nunca envia se algum
  payload responde; console voltando do repouso espera 20 s; uma tentativa só quando nenhum responde. Sondagem
  "console na rede" pela 12850 (RST), nunca pela 9090 (research §13).

## Próximo passo
- T040 feito: `server::library` (pastas recursivas + avulsos, cache por caminho/tamanho/data de cada parte,
  ícones em `library-icons/` por hash, estado em `library.json`). Varre ao abrir, ao mudar pastas, a pedido
  e quando a página conecta (se > 30 s); sem varredura periódica. API `/api/library*` e evento SSE
  `library` (sem `items` quando a lista não mudou). Spec, Decisões 2026-12-07 (T040); research §15.
- T042 feito: `server::installed` varre o console (ao abrir, a pedido, ao concluir item, a cada 10 min; nunca
  com a fila ocupada). API `/api/installed*`, evento `installed`, `installed.json`.
- T043 feito: `server::compare` dá o selo de cada item da biblioteca (`new`, `installed`, `update`, `older`,
  `base_missing`, ou `null` sem varredura do console), com `installed_version` e `job_id`. `GET
  /api/library/badges`, `badges` no `snapshot`, evento SSE `badges` só quando muda. Regras na spec, Decisões
  2026-12-07 (T043); conferido com a biblioteca real × console (research §16). DLC com Title ID de outra
  região que o jogo (ex.: CUSA11993 × CUSA11995) não casa: observar.
- **Próximo: T050** (interface: abas, blocos por Title ID, selos do evento `badges`; a aba No PS4 ainda
  precisa servir os ícones do instalado pelo FTP, com cache).
- T044: a fila agrupa por Title ID e põe base → patch → DLC só entre os itens que esperam; evento SSE
  `order` quando a inserção é no meio (a interface do T051 deve reordenar por ele).
- Em aberto: o caminho "console acordou e o payload não voltou" (espera de 20 s e envio único) só tem teste
  de unidade; observar quando acontecer de verdade. Instalar com o console em repouso (precisa "Permanecer
  conectado à Internet" e "Rest Mode Support" do GoldHEN; não testado). Hipótese "polling de >23 min derruba o payload" (§10) não foi
  reproduzida nem descartada.
- Notas do FTP (§9, §11): SIZE truncado em 32 bits (usar LIST), sem ABOR, REST falha acima de 2³¹.
