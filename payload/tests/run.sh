#!/usr/bin/env bash
# Testes nativos (Linux) das partes do payload que não dependem do console.
set -euo pipefail
cd "$(dirname "$0")"
mkdir -p ../build/tests
gcc -std=c11 -Wall -Wextra -Werror -fsanitize=address,undefined -g -I. \
  test_json.c ../src/json.c -o ../build/tests/test_json
../build/tests/test_json
