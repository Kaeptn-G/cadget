#!/bin/sh
# Writes crates/cadget-app/assets/licenses.txt: the licenses of everything in
# the program that others made. Run it after a change of dependencies; a test
# fails while the list is out of date.
# Needs: cargo install cargo-about --features cli
set -eu
cd "$(dirname "$0")/../crates/cadget-app"
out=$(mktemp)
trap 'rm -f "$out"' EXIT
cargo about generate --fail -c ../../packaging/about.toml ../../packaging/about.hbs -o "$out"
# Cadget itself has its own LICENSE.
grep -v '^  cadget-' "$out" >assets/licenses.txt

# What the libraries only have as extra files.
extra() {
    dir=$(cargo metadata --format-version 1 --locked | python3 -c '
import json, os, sys
for p in json.load(sys.stdin)["packages"]:
    if p["name"] == sys.argv[1]:
        print(os.path.dirname(p["manifest_path"]))' "$1")
    printf '\n%s\n%s (in %s)\n\n' "$(printf '%080d' 0 | tr 0 =)" "$3" "$1" >>assets/licenses.txt
    tr -d '\r' <"$dir/$2" >>assets/licenses.txt
}
extra epaint_default_fonts fonts/Hack-Regular.txt "Font Hack"
extra epaint_default_fonts fonts/emoji-icon-font-mit-license.txt "Font emoji-icon-font"
extra epaint_default_fonts fonts/egui-icons.txt "Font egui-icons"
extra dashu-int NOTICE.md "Notice of dashu-int"
