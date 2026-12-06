#!/usr/bin/env bash
# Compila o payload numa máquina Linux por SSH e traz o .bin de volta (uso no Windows, Git Bash).
#   PKG2PS4_BUILD_HOST  usuário@host   (padrão: clandini@192.168.0.30)
#   PKG2PS4_BUILD_KEY   chave SSH      (padrão: ~/.ssh/ninjoy_cachyos)
set -euo pipefail
cd "$(dirname "$0")"

HOST=${PKG2PS4_BUILD_HOST:-clandini@192.168.0.30}
KEY=${PKG2PS4_BUILD_KEY:-$HOME/.ssh/ninjoy_cachyos}
REMOTE_DIR=pkg2ps4-build/payload
SSH=(ssh -i "$KEY" -o BatchMode=yes "$HOST")

tar -cf - --exclude=build Makefile build.sh VERSION src tests \
  | "${SSH[@]}" "bash -c 'mkdir -p ~/$REMOTE_DIR && cd ~/$REMOTE_DIR && find . -mindepth 1 -maxdepth 1 ! -name build -exec rm -rf {} + && tar -xf - && bash build.sh'"
mkdir -p build
"${SSH[@]}" "cat ~/$REMOTE_DIR/build/pkg2ps4-payload.bin" > build/pkg2ps4-payload.bin
echo "copiado: payload/build/pkg2ps4-payload.bin ($(wc -c < build/pkg2ps4-payload.bin) bytes)"

# Publica no crate ps4, que embute o payload no executável (com hash e versão conferidos em teste).
DEST=../pc/crates/ps4/payload
cp build/pkg2ps4-payload.bin "$DEST/pkg2ps4-payload.bin"
sha256sum build/pkg2ps4-payload.bin | cut -d' ' -f1 > "$DEST/pkg2ps4-payload.bin.sha256"
cp VERSION "$DEST/VERSION"
echo "publicado em pc/crates/ps4/payload/"
