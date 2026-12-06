# Handoff

Atualizado: 2026-12-06 (-03:00)

## Spec ativa
[specs/20261206-1732-pkg2ps4-v1](specs/20261206-1732-pkg2ps4-v1/spec.md) — status: em revisão pelo usuário
(já autorizou começar).

## Estado
- Repositório novo (`master`). O projeto de referência fica em `reference/` (com o `.git` original dentro),
  ignorado pelo git.
- Console de teste: PS4 11.00, GoldHEN 2.4. PKGs de teste em `E:\Games\Games\#Downloads\PS4` (só leitura).
- Feito: T001 (workspace Rust em `pc/`), T010–T014 (leitura de PKG + `pkg2ps4 inspect`, validado nos 22 PKGs reais).

## Bloqueio
- T002 (build do payload): o WSL Ubuntu 26.04 não tem gcc/make e o `sudo` pede senha; Docker Desktop parado.
  Aguardando o usuário escolher: instalar `build-essential` no WSL (eu rodo como root via `wsl -u root`)
  ou iniciar o Docker Desktop.

## Próximo passo
- Se o T002 seguir bloqueado: T030 (servidor de arquivos com Range), que não depende do console.
- Depois: T020 (payload "olá" no console — teste em primeiro plano, avisar o usuário antes).
