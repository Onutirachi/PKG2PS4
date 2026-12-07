#!/usr/bin/env bash
# Gera os pacotes de release em dist/ (uso no Windows, Git Bash):
#   dist/pkg2ps4-<versão>-windows-x86_64.zip     compilado aqui (MSVC, com ícone)
#   dist/pkg2ps4-<versão>-linux-x86_64.tar.gz    compilado na máquina Linux por SSH (musl, estático)
# Cada pacote leva o executável, README.md e LICENSE.
#   PKG2PS4_BUILD_HOST  usuário@host   (padrão: clandini@192.168.0.30)
#   PKG2PS4_BUILD_KEY   chave SSH      (padrão: ~/.ssh/ninjoy_cachyos)
set -euo pipefail
cd "$(dirname "$0")/.."

HOST=${PKG2PS4_BUILD_HOST:-clandini@192.168.0.30}
KEY=${PKG2PS4_BUILD_KEY:-$HOME/.ssh/ninjoy_cachyos}
SSH=(ssh -i "$KEY" -o BatchMode=yes "$HOST")
REMOTE_DIR=pkg2ps4-build/release
LINUX_TARGET=x86_64-unknown-linux-musl

VERSION=$(grep -m1 '^version' pc/Cargo.toml | cut -d'"' -f2)
WIN_NAME=pkg2ps4-$VERSION-windows-x86_64
LINUX_NAME=pkg2ps4-$VERSION-linux-x86_64
mkdir -p dist
echo "== PKG2PS4 $VERSION"

echo "== Windows"
cargo build --release --locked --manifest-path pc/Cargo.toml -p pkg2ps4
python - "$WIN_NAME" <<'EOF'
import sys, zipfile
name = sys.argv[1]
with zipfile.ZipFile(f"dist/{name}.zip", "w", zipfile.ZIP_DEFLATED) as z:
    z.write("pc/target/release/pkg2ps4.exe", f"{name}/pkg2ps4.exe")
    z.write("README.md", f"{name}/README.md")
    z.write("LICENSE", f"{name}/LICENSE")
EOF

echo "== Linux ($HOST)"
# O tar vai num ssh separado: no mesmo stdin do `bash -s`, o script não chega inteiro.
tar -czf - --exclude=./pc/target ./pc README.md LICENSE | "${SSH[@]}" "cat > /tmp/pkg2ps4-release.tgz"
"${SSH[@]}" "bash -s" <<EOF
set -euo pipefail
mkdir -p ~/$REMOTE_DIR && cd ~/$REMOTE_DIR
# Mantém só o target (compilação incremental) e troca o resto pelo código enviado.
find . -mindepth 1 -maxdepth 1 ! -name target -exec rm -rf {} +
tar -xzf /tmp/pkg2ps4-release.tgz && rm /tmp/pkg2ps4-release.tgz
mv pc/* . && rmdir pc
rustup target add $LINUX_TARGET >/dev/null 2>&1
cargo build --release --locked -p pkg2ps4 --target $LINUX_TARGET
rm -rf pkg && mkdir -p pkg/$LINUX_NAME
cp target/$LINUX_TARGET/release/pkg2ps4 README.md LICENSE pkg/$LINUX_NAME/
tar -C pkg -czf $LINUX_NAME.tar.gz --owner=0 --group=0 $LINUX_NAME
file target/$LINUX_TARGET/release/pkg2ps4
EOF
"${SSH[@]}" "cat ~/$REMOTE_DIR/$LINUX_NAME.tar.gz" > "dist/$LINUX_NAME.tar.gz"

echo "== Pacotes"
(cd dist && sha256sum "$WIN_NAME.zip" "$LINUX_NAME.tar.gz" | tee "pkg2ps4-$VERSION.sha256")
ls -l dist
