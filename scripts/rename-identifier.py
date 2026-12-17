#!/usr/bin/env python3
"""Renames a word inside Rust identifiers, in code only: comments and string literals keep
their text. `rename-identifier.py game encounter src/*.rs` turns `game`, `Game`, `drawn_game`
and `games` into `encounter`, `Encounter`, `drawn_encounter` and `encounters`."""

import re
import sys


def rename_code(code: str, old: str, new: str) -> str:
    pattern = re.compile(r"[A-Za-z_][A-Za-z0-9_]*")
    lower, upper = old.lower(), old.capitalize()

    def swap(m: re.Match) -> str:
        word = m.group(0)
        word = re.sub(rf"(?<![A-Za-z]){lower}(?=s?(?![a-z]))", new.lower(), word)
        word = re.sub(rf"(?<![A-Za-z]){upper}(?=s?(?![a-z]))", new.capitalize(), word)
        return word

    return pattern.sub(swap, code)


def rename(text: str, old: str, new: str) -> str:
    out, code, i = [], [], 0
    flush = lambda: (out.append(rename_code("".join(code), old, new)), code.clear())
    while i < len(text):
        c = text[i]
        if text.startswith("//", i) or text.startswith("/*", i):
            end = text.find("\n", i) if text[i + 1] == "/" else text.find("*/", i) + 2
            end = len(text) if end <= i else end
            flush()
            out.append(text[i:end])
            i = end
        elif c == '"' or (text.startswith('r"', i) or text.startswith('r#"', i)) and not (
            i > 0 and (text[i - 1].isalnum() or text[i - 1] == "_")
        ):
            if c == "r":
                hashes = text[i + 1 : text.index('"', i)]
                close = '"' + hashes
                start = i + 2 + len(hashes)
                end = text.index(close, start) + len(close)
            else:
                j = i + 1
                while text[j] != '"':
                    j += 2 if text[j] == "\\" else 1
                end = j + 1
            flush()
            out.append(text[i:end])
            i = end
        elif c == "'" and re.match(r"'(\\.|[^\\'])'", text[i:]):
            m = re.match(r"'(\\.|[^\\'])'", text[i:])
            flush()
            out.append(m.group(0))
            i += len(m.group(0))
        else:
            code.append(c)
            i += 1
    flush()
    return "".join(out)


if __name__ == "__main__":
    old, new, *paths = sys.argv[1:]
    for path in paths:
        with open(path) as f:
            text = f.read()
        renamed = rename(text, old, new)
        if renamed != text:
            with open(path, "w") as f:
                f.write(renamed)
            print(path)
