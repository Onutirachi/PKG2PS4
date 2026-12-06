# Handoff

Atualizado: 2026-12-06 (-03:00)

## Spec ativa
[specs/20261206-1732-pkg2ps4-v1](specs/20261206-1732-pkg2ps4-v1/spec.md) — status: em revisão pelo usuário
(já autorizou começar).

## Estado
- Console de teste: PS4 11.00, GoldHEN 2.4, IP **192.168.0.92**. PKGs de teste em
  `E:\Games\Games\#Downloads\PS4` (só leitura).
- Feito: T001, T002, T010–T014, T020, T021, T022, T023, T030, T032, T033, T041.
- Payload 0.2.0 (T021/T022) compilado, ainda não testado no console: 4 threads aceitando na 12850, rotas
  exatas (`/health`, `/api/install`, `/api/task/{progress,pause,resume,stop,unregister}`, `/api/app/exists`,
  `PUT /api/icon/<cid>`, `/api/shutdown`), log com limite. Testes nativos do JSON em `payload/tests/`.
- PC: cliente das rotas (`ps4::payload`), códigos de erro em pt-BR (`ps4::errors`), servidor de arquivos com
  Range e contagem de bytes distintos (`server::files`), CLI `pkg2ps4 install --ip <IP> <pkg>` (porta 12851).
- Fila (T032): `server::jobs` (itens, pedidos, `queue.json`) e `server::worker` (volta de 1 s; trait
  `Console` com `Ps4Console` real e um simulado nos testes). Preparação do payload movida para
  `ps4::console` (usada pela CLI e pelo worker).
- API + SSE (T033): `server::api`; `pkg2ps4 serve --ip <IP>` sobe fila, worker, API (127.0.0.1:12870) e
  arquivos (12860). Ainda sem interface (T050); não testado contra o console (fica para quando o CoD
  terminar).
- Primeira instalação real ok (DLC GTA V, ver research.md §8). No PS4 ainda há um 0.2.0 travado na 12850 (some ao reiniciar); o 0.2.1 está na 12851.
- Windows Firewall: o primeiro `pkg2ps4 install` abre a janela de permissão do Windows (usuário clica
  "Permitir").

## Próximo passo
- CoD Black Ops II instalado ("Pronto para usar" ~1 min após o PC servir 100%). Como o console sinaliza o
  fim pela API ficou sem medir: medir na próxima instalação (o payload estava caído).
- Ao reiniciar o PS4 (quando o usuário quiser): T024 + investigação de §10 (instalar sem FTP; FTP com
  payload ocioso). Se o FTP derrubar o payload, mover a varredura para rotas de leitura no nosso payload.
- Medir a velocidade servindo o PKG da máquina Linux (separar limite do PS4/switch × PC).
- FTP (T041): `ps4::ftp`, validado no console; SIZE do GoldHEN é truncado em 32 bits (usar LIST), não há
  ABOR. Ver research.md §9.
- Instalado (T042, parcial): `ps4::installed` + `pkg2ps4 installed --ip` lista certo, 27 itens em 4,2 s
  (rede ociosa). Durante uma instalação fica lento (~300 ms por resposta: a rede do PC está ocupada com o
  PKG). Tudo é cabeado; os ~12 MB/s podem vir de um elo de 100 Mbit/s ou do bridge do Hyper-V (§9).
- **Incidente (research §10):** durante a instalação do CoD o payload morreu (as duas instâncias) enquanto
  eu rodava varreduras pelo FTP; o download seguiu. Reenviar não funciona (BinLoader aceita mas não roda)
  até reiniciar o PS4.
- Depois: testar `pkg2ps4 serve` com o console (adicionar um PKG pequeno pela API); seguir com T042
  (varredura do instalado pelo FTP) e T040 (biblioteca).
