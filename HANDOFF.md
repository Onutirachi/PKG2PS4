# Handoff

Atualizado: 2026-12-06 (-03:00)

## Spec ativa
[specs/20261206-1732-pkg2ps4-v1](specs/20261206-1732-pkg2ps4-v1/spec.md) — status: em revisão pelo usuário
(já autorizou começar).

## Estado
- Console de teste: PS4 11.00, GoldHEN 2.4, IP **192.168.0.92**. PKGs de teste em
  `E:\Games\Games\#Downloads\PS4` (só leitura).
- Feito: T001, T002, T010–T014, **T020 (payload rodando no console, porta 12850)**.
- Testes passam no Windows e no Linux (CachyOS, ver CLAUDE.md).
- Aprendizados do teste no console: `research.md` §7 (porta 12800 ocupada pelo RPI antigo; BinLoader travado
  até reiniciar o PS4; log do payload por FTP).

## Próximo passo
- T021 (servidor HTTP do payload completo) e T022 (instalação via BGFT) — depois T023 (instalação real,
  teste em primeiro plano: combinar com o usuário).
- Em paralelo, sem console: T030 (servidor de arquivos com Range).
