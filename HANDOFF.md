# Handoff

Atualizado: 2026-12-07 (-03:00)

## Spec ativa
- [Política de reenvio do payload](specs/20261207-0931-payload-reenvio/spec.md) — em andamento
- [Fila e interface agrupadas por Title ID](specs/20261207-0931-fila-por-title-id/spec.md) — em andamento

Base: [specs/20261206-1732-pkg2ps4-v1](specs/20261206-1732-pkg2ps4-v1/spec.md) — status: em revisão pelo usuário
(já autorizou começar).

## Estado
- Console de teste: PS4 **Slim** 11.00, GoldHEN 2.4b18.x (via modchip Lucyfox/PPPwn no RJ45; injeção leva
  ~15 min, então evitar qualquer coisa que exija reiniciar). No **Wi-Fi 5 GHz, IP 192.168.0.200**
  (24–39 MB/s); pelo cabo (192.168.0.92) fica em 100 Mbit/s por limitação física (research §11).
  PKGs de teste em `E:\Games\Games\#Downloads\PS4` (só leitura).
- Feito: T001, T002, T010–T014, T020–T024, T030, T032, T033, T041.
- Payload 0.2.1 no console (12850): 4 threads, rotas exatas (`/health`, `/api/install`,
  `/api/task/{progress,pause,resume,stop,unregister}`, `/api/app/exists`, `PUT /api/icon/<cid>`,
  `/api/shutdown`), log em `/data/pkg2ps4-payload.log`.
- PC: `ps4::payload`, `ps4::errors`, `ps4::console`, `ps4::ftp`, `ps4::installed`, `server::files`,
  `server::jobs`, `server::worker`, `server::api`. CLI: `inspect`, `install`, `serve`, `installed`, `ftp`,
  `payload`.
- **`pkg2ps4 serve` validado no console** (research §12): Crash completo (jogo 22,7 GB + patch + 2 DLCs) pela
  API em ~14 min, % do PC = % do console, payload vivo do início ao fim.
- T024: payload sobrevive ao repouso (responde de primeira ao acordar, sem reenvio). No repouso o PS4 sai da
  rede. FTP com o payload ocioso não o derruba.
- Windows Firewall: o primeiro `pkg2ps4 install` abre a janela de permissão do Windows.

## Próximo passo
- **T025** (política de reenvio do payload): hoje o worker tenta recolocar o payload a cada 30 s durante a
  transferência. Reenvios sobre instâncias existentes parecem deixar o BinLoader no estado "aceita e não
  roda" (e talvez travaram o console uma vez). Mudar para: nunca reenviar se algum payload responde
  (12850–12853); uma tentativa só quando nenhum responde. Ver research §10 e §12.
- Depois: T044 (fila ordena base → patch → DLC por Title ID), T042 (ligar o instalado ao servidor), T040
  (biblioteca), T050 (interface com um bloco por jogo e updates/DLCs aninhados; decisões de 2026-12-07 na spec).
- Em aberto: instalar com o console em repouso (precisa "Permanecer conectado à Internet" e "Rest Mode
  Support" do GoldHEN; não testado). Hipótese "polling de >23 min derruba o payload" (§10) não foi
  reproduzida nem descartada.
- Notas do FTP (§9, §11): SIZE truncado em 32 bits (usar LIST), sem ABOR, REST falha acima de 2³¹.
