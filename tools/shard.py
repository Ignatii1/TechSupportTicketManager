#!/usr/bin/env python3
"""Часть проверок Rust для одной машины CI: `python3 tools/shard.py 1 2` - первая из двух, готовыми доводами для `cargo test`.

Цели раздаются по кругу в алфавитном порядке; всё, что не `tests/*.rs` (проверки внутри src, сам exe, примеры), - в первой части.
`python3 tools/shard.py --check N` - части вместе дают все цели ровно по разу.
"""

import sys
from pathlib import Path

TESTS = Path(__file__).resolve().parent.parent / "rust" / "tests"


def targets() -> list[str]:
    return sorted(p.stem for p in TESTS.glob("*.rs"))


def shard(part: int, of: int) -> list[str]:
    if not 1 <= part <= of:
        sys.exit(f"части {part} из {of} нет")
    args = ["--lib", "--bins", "--examples"] if part == 1 else []
    return args + [arg for name in targets()[part - 1 :: of] for arg in ("--test", name)]


def main() -> None:
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    if sys.argv[1] == "--check":
        of = int(sys.argv[2])
        got = sorted(a for part in range(1, of + 1) for a in shard(part, of) if not a.startswith("--"))
        if got != targets() or not got:
            sys.exit(f"части расходятся с целями: {len(got)} против {len(targets())}")
        print(f"shard: {len(got)} целей в {of} частях, каждая один раз")
    else:
        print(" ".join(shard(int(sys.argv[1]), int(sys.argv[2]))))


if __name__ == "__main__":
    main()
