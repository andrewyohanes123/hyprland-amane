#!/usr/bin/env python3
"""Builds assets/emoji.tsv from Unicode's emoji-test.txt.

Usage: scripts/gen-emoji.py path/to/emoji-test.txt > assets/emoji.tsv
       (download it from https://unicode.org/Public/emoji/latest/emoji-test.txt)

Keeps fully-qualified emoji, drops the "Component" group and skin-tone variants
so the picker shows one cell per emoji. Output lines: emoji<TAB>group<TAB>name
"""
import sys

SKIN_TONES = {chr(c) for c in range(0x1F3FB, 0x1F400)}

def main(path):
    group = ""
    for line in open(path, encoding="utf-8"):
        line = line.rstrip("\n")
        if line.startswith("# group:"):
            group = line.split(":", 1)[1].strip()
            continue
        if not line or line.startswith("#") or group == "Component":
            continue
        fields, _, comment = line.partition("#")
        if "fully-qualified" not in fields:
            continue
        # comment looks like: " 😀 E1.0 grinning face"
        parts = comment.strip().split(" ", 2)
        if len(parts) < 3:
            continue
        emoji, name = parts[0], parts[2]
        if any(c in SKIN_TONES for c in emoji):
            continue
        print(f"{emoji}\t{group}\t{name}")

if __name__ == "__main__":
    main(sys.argv[1])
