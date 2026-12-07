# Release da v1

Status: em andamento · Criada: 2026-12-07 20:02 (-03:00)
Parte da [v1](../20261206-1732-pkg2ps4-v1/spec.md) · Pesquisa de apoio: [research.md](../20261206-1732-pkg2ps4-v1/research.md)

## O quê e por quê
Fechar a v1 para publicar: README, executáveis de release para Windows e Linux com ícone, e a
suíte de testes com um teste de fumaça do executável no Linux.

## Critérios de aceite
- README explica o que é, como compilar e como usar.
- Builds de release para Windows e Linux (x86_64), com ícone no executável do Windows.
- `cargo test` passa no Windows e no Linux; o executável de release abre e serve a página no Linux.

## Decisões
- 2026-12-07 (T061): **sem subcomando, o executável roda o `serve`** (duplo clique funciona) e o `serve`
  **abre o navegador** na interface ao iniciar (R8 da v1, que faltava); `--no-browser` desliga. Se a porta
  da interface já está ocupada por outra instância que responde, só abre o navegador nela e sai.
- No Windows o executável continua de console: a janela preta é o sinal de que o servidor está rodando e
  fechá-la encerra. Sem bandeja nem serviço na v1.
- Ícone do Windows: `pc/app/icon.ico` (16–256 px, gerado do `ui/icon.svg`), embutido com `winresource`
  no `build.rs` junto com os dados de versão. No Linux não há ícone no binário.
- Linux: alvo **`x86_64-unknown-linux-musl`** (estático), porque a máquina de build tem glibc 2.44 e um
  binário `gnu` não abriria em distros mais antigas.
- Versão do workspace vai para **1.0.0** (o payload segue com a própria versão).
- Pacotes em `dist/` (fora do git): `pkg2ps4-<versão>-windows-x86_64.zip` e
  `pkg2ps4-<versão>-linux-x86_64.tar.gz`, cada um com o executável, README e LICENSE. Script:
  `scripts/release.sh` (Git Bash; o Linux compila na máquina CachyOS por SSH).
- README em pt-BR; licença MIT em `LICENSE`.
