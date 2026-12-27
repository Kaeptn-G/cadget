#!/bin/sh
# Adds the Debian packages to the table of downloads in the text of a release
# on GitHub: list-debs.sh v0.1.8. Changes nothing if they are already there.
set -eu
tag=$1
repo=${GH_REPO:-Kaeptn-G/cadget}
url=https://github.com/$repo/releases/download/$tag
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

gh release view "$tag" --repo "$repo" --json body --jq .body >"$work/old.md"
if grep -qF "| [cadget-amd64.deb](" "$work/old.md"; then
    echo "The packages are already in the text of $tag."
    exit 0
fi

row() {
    echo "| [$1]($url/$1) | $2 | [checksum]($url/$1.sha256) |"
}
{
    row cadget-amd64.deb "x64 Debian, Ubuntu"
    row cadget-arm64.deb "ARM64 Debian, Ubuntu"
} >"$work/rows.md"

# Right below the head of the table, before the archives.
awk -v rows="$work/rows.md" '
    { print }
    /^\|  *File  *\|/ { head = 1; next }
    head && /^\|-/ { while ((getline line < rows) > 0) print line; done = 1 }
    { head = 0 }
    END { if (!done) { print "No table of downloads found" > "/dev/stderr"; exit 1 } }
' "$work/old.md" >"$work/new.md"

gh release edit "$tag" --repo "$repo" --notes-file "$work/new.md"
