#!/bin/sh
# Installs the fonts the shell draws with into ~/.local/share/fonts:
#   - Material Symbols Rounded (icons, addressed by codepoint)
#   - Rubik (interface text)
set -eu

dest="${XDG_DATA_HOME:-$HOME/.local/share}/fonts/hyprland-shell"
mkdir -p "$dest"

fetch() {
    # $1 url, $2 file name
    if [ -s "$dest/$2" ]; then
        echo "have $2"
        return
    fi
    echo "fetching $2"
    curl -fsSL -o "$dest/$2.part" "$1"
    mv "$dest/$2.part" "$dest/$2"
}

fetch 'https://github.com/google/material-design-icons/raw/master/variablefont/MaterialSymbolsRounded%5BFILL,GRAD,opsz,wght%5D.ttf' \
    'MaterialSymbolsRounded.ttf'
fetch 'https://github.com/google/fonts/raw/main/ofl/rubik/Rubik%5Bwght%5D.ttf' \
    'Rubik.ttf'

fc-cache -f "$dest"
fc-list : family | grep -E '^(Material Symbols Rounded|Rubik)' | sort -u
