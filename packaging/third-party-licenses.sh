#!/bin/sh
# Prints the licences of every library in the program, for the release archive.
set -eu
target=$(rustc -vV | sed -n 's/^host: //p')
used=$(cargo tree --locked -p audeze-app -e normal --prefix none --format '{p}' |
    awk '{ print $1 "@" substr($2, 2) }' | sort -u | jq -Rn '[inputs]')
cat <<'EOF'
The program contains these libraries. Where there is a choice of licences, any of
them may be used; for Slint it is GPL-3.0, see LICENSE. A library without a text of
its own here is under the licence named, whose text is with another library below.
EOF
cargo metadata --format-version 1 --locked --filter-platform "$target" |
    jq -r --argjson used "$used" '.packages[]
        | select(.source and ("\(.name)@\(.version)" | IN($used[])))
        | [.name, .version, .license // "see below", (.authors | join(", ")), .repository // "", .manifest_path]
        | join("\u001f")' |
    while IFS="$(printf '\037')" read -r name version license authors repository manifest; do
        printf '\n======== %s %s\nLicence: %s\nAuthors: %s\n%s\n' \
            "$name" "$version" "$license" "${authors:-see the repository}" "$repository"
        find "$(dirname "$manifest")" -maxdepth 1 -type f \
            \( -iname 'licen[sc]e*' -o -iname 'copying*' -o -iname 'notice*' -o -iname 'copyright*' \) |
            sort | while read -r file; do
                printf '\n---- %s\n' "$(basename "$file")"
                cat "$file"
            done
    done
