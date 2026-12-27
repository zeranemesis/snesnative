#!/bin/bash
# Builds what can be given to someone: dist/snes-recomp.zip. Run it with Git Bash.
set -e
cd "$(dirname "$0")"
rm -rf dist; mkdir -p dist/snes-recomp
# No DLL to install, and no path of this PC in the program.
export CARGO_ENCODED_RUSTFLAGS="$(printf '%s\x1f%s\x1f%s' '-Ctarget-feature=+crt-static' "--remap-path-prefix=$(cygpath -w "$PWD")=snes-recomp" "--remap-path-prefix=$(cygpath -w ~)=~")"
cargo build --offline --release --target-dir target/livraison
cp target/livraison/release/snes-recomp.exe LISEZMOI.md README.en.md LICENSE LICENCES.txt dist/snes-recomp/
if grep -qaiE "$(id -un)|VCRUNTIME140" dist/snes-recomp/snes-recomp.exe; then echo "ECHEC: le programme contient un nom de session ou demande une DLL"; exit 1; fi
(cd dist && /c/Windows/System32/tar.exe -a -cf snes-recomp.zip snes-recomp && sha256sum snes-recomp.zip | tee snes-recomp.zip.sha256)
ls -l dist/snes-recomp dist/snes-recomp.zip
