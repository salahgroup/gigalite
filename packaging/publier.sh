#!/bin/bash
set -euo pipefail
in=$1
version=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
tag=v$version
if [[ ${GITHUB_REF:-} == refs/tags/* && ${GITHUB_REF#refs/tags/} != "$tag" ]]; then
  echo "Le tag ${GITHUB_REF#refs/tags/} ne correspond pas à la version $version de Cargo.toml" >&2
  exit 1
fi
changes=$(awk -v v="$version" '/^## /{on = ($2 == v); next} on' CHANGELOG.md)
if [[ -z ${changes//[[:space:]]/} ]]; then
  echo "CHANGELOG.md n'a pas de section pour la version $version" >&2
  exit 1
fi
out=$(mktemp -d)
cp "$in"/GigaLite-Windows/GigaLite.exe "$in"/GigaLite-Windows/GigaLite-installation.exe "$out"
cp "$in"/GigaLite-Linux/gigalite-linux-x86_64.tar.gz "$out"
cp "$in"/GigaLite-macOS/GigaLite.dmg "$out"/gigalite-macos.dmg
sums=$(cd "$out" && sha256sum GigaLite-installation.exe GigaLite.exe gigalite-linux-x86_64.tar.gz gigalite-macos.dmg)
cp THIRD-PARTY-LICENSES.txt "$out"
notes=$(mktemp)
cat > "$notes" <<EOF
$changes

| File | System |
|---|---|
| \`GigaLite.exe\` | Windows 64-bit, portable |
| \`GigaLite-installation.exe\` | Windows 64-bit, installs itself without administrator rights |
| \`gigalite-linux-x86_64.tar.gz\` | Linux x86-64, glibc 2.30 or later |
| \`gigalite-macos.dmg\` | macOS 11 or later, Intel and Apple Silicon |

- License texts of the libraries inside: \`THIRD-PARTY-LICENSES.txt\`.
- The Windows files are not code-signed, so Windows may show an "unknown publisher" warning.
- The macOS application is not notarized by Apple, so macOS blocks it the first time: allow it in System Settings > Privacy & Security > Open Anyway.

SHA-256:

\`\`\`text
$sums
\`\`\`
EOF
options=(--latest)
[[ ${BROUILLON:-} == true ]] && options=(--draft)
gh release create "$tag" "$out"/* --target "$GITHUB_SHA" --title "GigaLite $version" --notes-file "$notes" "${options[@]}"
