# Handoff

Atualizado: 2026-12-06 (-03:00)

## Spec ativa
[specs/20261206-1732-pkg2ps4-v1](specs/20261206-1732-pkg2ps4-v1/spec.md) — status: em revisão pelo usuário
(já autorizou começar).

## Estado
- Console de teste: PS4 11.00, GoldHEN 2.4, IP **192.168.0.92**. PKGs de teste em
  `E:\Games\Games\#Downloads\PS4` (só leitura).
- Feito: T001, T002, T010–T014, T020, T021, T022, T030.
- Payload 0.2.0 (T021/T022) compilado, ainda não testado no console: 4 threads aceitando na 12850, rotas
  exatas (`/health`, `/api/install`, `/api/task/{progress,pause,resume,stop,unregister}`, `/api/app/exists`,
  `PUT /api/icon/<cid>`, `/api/shutdown`), log com limite. Testes nativos do JSON em `payload/tests/`.
- PC: cliente das rotas (`ps4::payload`), códigos de erro em pt-BR (`ps4::errors`), servidor de arquivos com
  Range e contagem de bytes distintos (`server::files`), CLI `pkg2ps4 install --ip <IP> <pkg>` (porta 12851).
- Primeira instalação real ok (DLC GTA V, ver research.md §8). No PS4 ainda há um 0.2.0 travado na 12850 (some ao reiniciar); o 0.2.1 está na 12851.
- Windows Firewall: o primeiro `pkg2ps4 install` abre a janela de permissão do Windows (usuário clica
  "Permitir").

## Próximo passo
- T023: instalação real pela CLI (primeiro plano, combinar com o usuário), observando o progresso do console
  × PC para ajustar a detecção de "concluído".
