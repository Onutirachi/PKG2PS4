#!/usr/bin/env bash
# Compila o payload no Linux. Baixa e compila o SDK (versão fixa) em build/sdk na primeira vez.
set -euo pipefail
cd "$(dirname "$0")"

SDK_REPO=https://github.com/Scene-Collective/ps4-payload-sdk.git
SDK_COMMIT=3b20550   # 2026-12-04 "Add 14.04 support"
SDK_DIR=build/sdk
VERSION=${VERSION:-$(cat VERSION)}

if [ ! -f "$SDK_DIR/.pkg2ps4-$SDK_COMMIT" ]; then
  rm -rf "$SDK_DIR"
  git clone -q "$SDK_REPO" "$SDK_DIR"
  git -C "$SDK_DIR" -c advice.detachedHead=false checkout -q "$SDK_COMMIT"
  # Mesmas flags do SDK, mais as proteções desligadas (ver Makefile).
  make -C "$SDK_DIR/libPS4" -j"$(nproc)" -s \
    CFLAGS="-Iinclude -Os -std=c11 -ffunction-sections -fdata-sections -fno-builtin -nostartfiles -nostdlib -w -masm=intel -march=btver2 -mtune=btver2 -m64 -mabi=sysv -mcmodel=small -fpie -fPIC -fno-stack-protector -fcf-protection=none -fno-stack-clash-protection -fno-asynchronous-unwind-tables" \
    2>&1 | grep -v "mnemonic suffix" || true
  test -f "$SDK_DIR/libPS4/libPS4.a"
  touch "$SDK_DIR/.pkg2ps4-$SDK_COMMIT"
fi

bash tests/run.sh
make -s clean
make -s -j"$(nproc)" VERSION="$VERSION" PS4SDK="$SDK_DIR"

BIN=build/pkg2ps4-payload.bin
# Nenhuma referência a símbolos de proteção de pilha pode sobrar.
# (o SDK define as variáveis __stack_chk_*; o que não pode é código usá-las)
if objdump -d -M intel build/pkg2ps4-payload.elf | grep -E "(call|jmp|mov).*<__stack_chk" >/dev/null; then
  echo "erro: código do payload usa __stack_chk_*" >&2; exit 1
fi
# O payload roda num endereço desconhecido e nada corrige ponteiros gravados em dados estáticos
# (ex.: tabela de strings ou de funções). O gcc põe esses dados em .data.rel*/.got: proibidos.
if readelf -SW build/pkg2ps4-payload.elf | grep -E "\.data\.rel|\.got" >/dev/null; then
  echo "erro: payload tem dados com ponteiros absolutos (tabelas estáticas de ponteiros):" >&2
  readelf -SW build/pkg2ps4-payload.elf | grep -E "\.data\.rel|\.got" >&2
  exit 1
fi
if objdump -d build/pkg2ps4-payload.elf | grep -q "endbr64"; then
  echo "erro: payload tem instruções CET (endbr64)" >&2; exit 1
fi
echo "ok: $BIN ($(stat -c %s "$BIN") bytes, versão $VERSION)"
sha256sum "$BIN"
