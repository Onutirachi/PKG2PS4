# PKG2PS4

Ferramenta para enviar PKGs do PC para um PS4 com GoldHEN e instalar direto, pela rede local.

- **pc/** — servidor em Rust (axum + tokio), um único executável com a interface web embutida.
- **payload/** — nosso payload para o PS4 (enviado ao BinLoader do GoldHEN), que expõe a API HTTP de
  instalação no console. Não usamos binários de terceiros.
- **reference/** — projeto de referência (PS4-rPKG, MIT, por neeitr0n), só local, fora do git.
  Serve para consulta; não copiar o binário do payload dele.

## Máquina Linux de build e testes

- `ssh -i ~/.ssh/ninjoy_cachyos clandini@192.168.0.30` — CachyOS, shell **fish** (use `bash -s <<'EOF'`
  ou `bash -c` para comandos), gcc 16, cargo, sudo sem senha. Pasta de trabalho: `~/pkg2ps4-build/`.
- Payload: `bash payload/build-remote.sh` (do Git Bash no Windows) compila lá e publica o .bin no crate `ps4`.
- Testes no Linux: enviar `pc/` por tar+ssh para `~/pkg2ps4-build/src/` e rodar `cargo test`.

## Comece sempre por aqui

1. Leia `HANDOFF.md` (estado atual e próximo passo).
2. Leia a spec ativa indicada no handoff.

## Specs

- Ficam em `specs/AAAAMMDD-HHMM-slug/` (timestamp de criação, horário local, -03:00).
- A spec da v1 (`pkg2ps4-v1`) é a base: objetivo, requisitos, critérios de aceite e o plano inicial.
- Toda mudança fora do plano (funcionalidade nova, correção que pede investigação, ajuste pedido
  depois de usar) ganha uma **mini-spec** própria, criada antes de começar o código.
- Cada spec tem `spec.md` (o quê e por quê, critérios de aceite, decisões) e `tasks.md`
  (tarefas `T001`, `T002`… com `[ ]` / `[x]`; numeração única no projeto). Mini-spec é curta.
- Decisões tomadas na conversa vão para a spec da mudança (seção "Decisões") antes de terminar a conversa.
- Spec concluída: marcar `Status: concluída` no topo; não apagar.

## Git

- Commits direto na `main`, sem branches nem PR.
- Mensagens em inglês, em Conventional Commits: `tipo(escopo): resumo`, com a tarefa no fim quando
  houver, ex.: `feat(ui): add language switch (T056)`. Tipos: `feat`, `fix`, `docs`, `test`, `refactor`,
  `chore`, `build`. Escopos: `pkg`, `ps4`, `server`, `ui`, `payload`, `spec`.
- Um commit por tarefa (ou por passo que se sustenta sozinho). Ajustes miúdos da mesma tarefa e ideias
  desfeitas antes do commit não viram commits próprios.
- Manter `HANDOFF.md` atualizado no mesmo commit que fecha uma tarefa.

## Idioma

Conversa, specs e interface em português (pt-BR). Commits e identificadores de código em inglês.
