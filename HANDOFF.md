# Handoff

Atualizado: 2026-12-07 (-03:00)

## Spec ativa
- [Release da v1](specs/20261207-2002-release-v1/spec.md) — em andamento (T061, T062).
- Base: [PKG2PS4 v1](specs/20261206-1732-pkg2ps4-v1/spec.md) — concluída (aceite com o console no T060).
  A lista das mini-specs, todas concluídas, está no fim dela.

## Estado
- v1 aceita com o console (critérios 1–6) e ajustes do T063 aprovados pelo usuário.
- Console de teste: PS4 **Slim** 11.00, GoldHEN 2.4b18.x (via modchip Lucyfox/PPPwn no RJ45; injeção leva
  ~15 min, então evitar qualquer coisa que exija reiniciar). No **Wi-Fi 5 GHz, IP 192.168.0.200**
  (24–39 MB/s); pelo cabo (192.168.0.92) fica em 100 Mbit/s por limitação física (research §11).
  PKGs de teste em `E:\Games\Games\#Downloads\PS4` (só leitura). HD externo (HD de notebook numa case
  USB) como armazenamento estendido em `/mnt/ext0`; caiu uma vez durante o aceite.
- Payload 0.3.0 no console (12850): 1 thread de escuta + 4 de trabalho, rotas exatas (`/health`, `/api/install`,
  `/api/task/{progress,pause,resume,stop,unregister}`, `/api/app/exists`, `/api/storage`, `PUT /api/icon/<cid>`,
  `/api/shutdown`), log em `/data/pkg2ps4-payload.log`.
- PC: `ps4::payload`, `ps4::errors`, `ps4::console`, `ps4::discovery`, `ps4::ftp`, `ps4::installed`, `server::files`,
  `server::jobs`, `server::worker`, `server::installed`, `server::library`, `server::compare`, `server::settings`,
  `server::discovery`, `server::dialog`, `server::api`, `server::ui` (página em `pc/crates/server/ui/`).
  CLI: `inspect`, `install`, `serve`, `library`, `installed`, `discover`, `ftp`, `payload`.

## Próximo passo
- T061: README, build de release (Windows e Linux), ícone do executável.
- T062: suíte de testes e teste de fumaça do executável no Linux (máquina CachyOS). Nenhum dos dois
  precisa do console.

## Para observar (fora da v1)
- Item que falhou por "tarefa sumiu" responde 404 ao token velho se o console retomar a tarefa (ex.: HD
  externo religado). Melhoria possível: manter o token até alguém tirar o item ou tentar de novo.
- DLC só licença: falta conferir dentro de um jogo que o conteúdo liberou (ex.: Season Pass no CoD BO2).
- Descoberta: resposta do console em repouso (`620`) e se o `host-id` muda no cabo.
- Payload: o caminho "`accept` falha e o socket é refeito" não foi reproduzido; na próxima queda do Wi-Fi,
  conferir no log "socket de escuta refeito" sem EADDRINUSE.
- "Console acordou e o payload não voltou" (espera de 20 s e envio único) só tem teste de unidade.
  Instalar com o console em repouso não foi testado. A hipótese "polling de >23 min derruba o payload"
  (research §10) não foi reproduzida nem descartada.
- Partes de teste do PKG dividido em `D:\PKG2PS4-teste`, para o usuário apagar.

## Notas de ambiente
- Builds de teste: `target/t054/` tem regra no Firewall do Windows: compilar com `--target-dir target/t054`
  evita a janela do firewall. A porta 12860 é do `serve` aberto: `install` avulso com `--port 12880`.
- Python no Windows: gravar com `newline=''` (senão vira CRLF).
- Linux: mandar o tar por um `ssh … "cat > /tmp/pc.tgz"` separado e só depois rodar o script com
  `bash -s` (os dois no mesmo stdin = código não chega). Em `~/pkg2ps4-build/src/` fica o **conteúdo** de
  `pc/` (extrair com `--strip-components=1`).
- Testes da interface sem janela: Edge headless com `--remote-debugging-port` e um script Node pelo CDP
  (avaliar `S`/`CONN`, clicar, tirar print); usar `--user-data-dir` próprio e matar só esses processos.
  `/?demo` simula envios sem o console.
- Prints headless: `msedge --headless --timeout=5000 --screenshot=… URL` (o `--virtual-time-budget` trava,
  porque o SSE nunca termina).
- FTP do GoldHEN (research §9, §11): SIZE truncado em 32 bits (usar LIST), sem ABOR, REST falha acima de 2³¹.
