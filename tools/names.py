#!/usr/bin/env python3
"""Настоящие люди в публичном репозитории: нет ли здесь имён из базы знаний пользователя?

    python3 tools/names.py <папка базы> [--since <ref>]     # всё дерево; с --since - только строки, добавленные раундом

Имена берутся из `tickets.csv` базы (заявители, исполнители, участники), ищутся целиком («Фамилия Имя Отчество») и с инициалами. Одна
фамилия - не находка: «Иванов» есть в любой базе. База не читается дальше таблицы, найденное печатается только на экран.
Код возврата 1 - нашлось: заменить выдуманным, а если имя уже закоммичено в ветку раунда - и в её истории, до main.
"""
import argparse
import csv
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def git(*args):
    return subprocess.run(["git", "-C", str(ROOT), *args], capture_output=True, text=True, errors="replace", check=True).stdout


def people(base):
    found = set()
    with open(Path(base) / "tickets.csv", encoding="utf-8-sig", newline="") as f:
        for row in csv.DictReader(f, delimiter=";"):
            for column in ("creator", "executors", "participants"):
                for name in re.split(r"[,;|]", row.get(column) or ""):
                    words = name.split()
                    if len(words) == 3 and all(w[:1].isupper() for w in words):
                        found.add(" ".join(words))
    return found


def forms(name):
    surname, given, middle = name.split()
    return [name, f"{surname} {given[0]}.{middle[0]}.", f"{surname} {given[0]}. {middle[0]}."]


def main():
    p = argparse.ArgumentParser(description="Names of the user's base that got into this repository.")
    p.add_argument("base")
    p.add_argument("--since", help="only the lines added since this commit")
    a = p.parse_args()
    if a.since:
        texts = {f"since {a.since}": "\n".join(x for x in git("diff", a.since).splitlines() if x.startswith("+"))}
    else:
        texts = {n: (ROOT / n).read_text(encoding="utf-8", errors="replace") for n in git("ls-files", "-z").split("\0") if n and (ROOT / n).is_file()}
    known = people(a.base)
    bad = [(where, form) for where, text in texts.items() for name in known for form in forms(name) if form in text]
    for where, form in sorted(set(bad)):
        print(f"{where}: {form}")
    print(f"NAMES: {'FAIL' if bad else 'OK'} ({len(known)} people of the base)")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
