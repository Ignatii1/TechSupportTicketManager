#!/usr/bin/env python3
"""Ворота: все механические проверки изменения одной командой, с коротким ответом.

    python3 tools/gate.py                 # стороны (rust / cs), задетые с origin/main, всё
    python3 tools/gate.py --quick         # без второй цели clippy и без сборки Release - круг во время работы
    python3 tools/gate.py --rust --tests board ui      # только эти цели cargo test
    python3 tools/gate.py --cs --areas board card      # только эти области SelfCheck
    python3 tools/gate.py --all           # обе стороны, что бы ни менялось

Печатает строку на шаг и, если шаг не прошёл, конец его вывода; полные журналы - во временной папке (названа в
конце). Код возврата 0 - только когда прошли все шаги. Исполнители, рецензенты и ведущий запускают одну и ту же
команду: «тесты проходят» по памяти никто не сообщает. Строки вывода - английские: их цитируют файлы ролей.
"""
import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
import unicodedata
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TEXT = (".cs", ".xaml", ".py", ".md", ".rs", ".slint", ".toml", ".yml", ".json", ".tsv")
PARITY = "rust/tests/parity/"
JOBS = 4
# the window checks are the long ones: they start first, so the pool's tail is short
WINDOWS = ("ui", "autosync_app", "autoexport_app", "finder", "repaint", "keys")


def git(*args):
    """Вывод git; ошибка git - это ошибка ворот, а не «ничего не менялось»."""
    run = subprocess.run(["git", *args], cwd=ROOT, capture_output=True, text=True)
    if run.returncode != 0:
        sys.exit(f"GATE: FAIL - git {' '.join(args)}: {run.stderr.strip() or 'exit ' + str(run.returncode)}")
    return run.stdout


def changed(since):
    """Пути, что отличаются от `since` (в коммитах или нет), и новые, ещё не добавленные."""
    names = set(git("diff", "--name-only", since).split("\n"))
    names |= set(git("ls-files", "--others", "--exclude-standard").split("\n"))
    return sorted(n for n in names if n)


def hidden_characters():
    """Знаки категории Cf (RLO, нулевой ширины...) в текстах репозитория: в ревью их не видно - см. AGENTS.md."""
    files = git("ls-files").split("\n") + git("ls-files", "--others", "--exclude-standard").split("\n")
    bad = []
    for name in files:
        path = ROOT / name
        if not name.endswith(TEXT) or not path.is_file():
            continue
        try:
            text = path.read_text(encoding="utf-8")
        except UnicodeDecodeError:
            bad.append(f"{name}: not UTF-8")
            continue
        if any(unicodedata.category(c) == "Cf" for c in text):
            bad.append(f"{name}: a Unicode Cf character")
    return bad


def crlf(names):
    """Переводы строк - LF везде (.gitattributes): образцы мутантов и эталоны сверяются побайтно."""
    bad = []
    for name in names:
        path = ROOT / name
        if name.endswith(TEXT) and path.is_file() and b"\r\n" in path.read_bytes():
            bad.append(f"{name}: CRLF line endings")
    return bad


def run_command(command, cwd, extra=None):
    """(прошла ли команда, её вывод); дебаг-сведения выключены везде, как в AGENTS.md."""
    env = dict(os.environ, CARGO_PROFILE_DEV_DEBUG="0", CARGO_TERM_COLOR="never", DOTNET_NOLOGO="1", **(extra or {}))
    try:
        run = subprocess.run(command, cwd=cwd, env=env, capture_output=True, text=True)
        return run.returncode == 0, run.stdout + run.stderr
    except FileNotFoundError:
        # нет dotnet или cargo (свежий контейнер) - это непрошедший шаг, а не падение ворот
        return False, f"{command[0]}: the program is not installed or not on PATH (see AGENTS.md, Build and verify)"


def parallel(commands, cwd):
    """Команды пачкой по JOBS: (имя, команда) -> одно (прошли ли все, вывод); упавшие - в конце, чтобы их хвост попал на экран."""
    with ThreadPoolExecutor(JOBS) as pool:
        results = list(pool.map(lambda nc: (nc[0], *run_command(nc[1], cwd)), commands))
    results.sort(key=lambda r: not r[1])  # failed ones last: the step prints the tail of the output
    # the names come last: the tail holds one or two logs, and a failure above it looked like none
    failed = [name for name, ok, _ in results if not ok]
    text = "\n".join(f"=== {name}{'' if ok else ' - FAILED'}\n{out}" for name, ok, out in results)
    return not failed, text + (f"\nFAILED ({len(failed)}): {', '.join(failed)}" if failed else "")


def drop_old_checks(exes):
    """Собранные раньше исполняемые файлы этих же проверок: смена версии пересобирает все под новым именем, и прежние полторы сотни по
    50 МБ остаются - 8 ГБ за выпуск. Только имена собранных сейчас проверок: чужое в папке не трогаем."""
    current = {Path(exe).name for _, exe in exes}
    names = {name for name, _ in exes}
    for folder in {Path(exe).parent for _, exe in exes}:
        for old in folder.iterdir():
            stem, dash, mark = old.name.removesuffix(".exe").rpartition("-")
            if dash and stem in names and len(mark) == 16 and old.name not in current and old.suffix in ("", ".exe"):
                old.unlink(missing_ok=True)


# проверки окон стоят на одном дне (`tests/common/window.rs`); те, что считают и рисуют дни, - ещё и на трудных: последний день года,
# воскресенье конца февраля, 29 февраля. 1.18.0 сорвался от того, какого числа его выпускали
DAYS = ("2026-12-31", "2027-02-28", "2028-02-29")
DAY_TARGETS = ("board_panel", "finder_line", "marking_look", "settings_apply", "silent_", "turn_", "ui")


def rust_tests(targets, cwd, exes_out=None):
    """Собрать все проверки одним cargo, запустить их исполняемые файлы по JOBS сразу (cargo test гонял их по одному)."""
    # json-render-diagnostics: исполняемые файлы - JSON в stdout, ошибки компилятора - обычным текстом в stderr
    ok, built = run_command(["cargo", "test", "--no-run", "--message-format=json-render-diagnostics", *targets], cwd)
    exes = []
    for line in built.splitlines():
        if not line.startswith("{"):
            continue
        message = json.loads(line)
        if message.get("reason") == "compiler-artifact" and message.get("profile", {}).get("test") and message.get("executable"):
            exes.append((message["target"]["name"], message["executable"]))
    if not ok or not exes:
        return False, "\n".join(line for line in built.splitlines() if not line.startswith("{"))
    drop_old_checks(exes)
    exes.sort(key=lambda e: not e[0].startswith(WINDOWS))
    if exes_out is not None:
        exes_out.extend(exes)
    return parallel([(name, [exe]) for name, exe in exes], cwd)


def other_days(exes, cwd):
    """Проверки, что считают дни, - на каждом из DAYS."""
    chosen = [(name, exe) for name, exe in exes if name == "ui" or name.startswith(DAY_TARGETS[:-1])]
    return parallel([(f"{name} {day}", ["env", f"TB_DAY={day}", exe]) for day in DAYS for name, exe in chosen], cwd)


class Gate:
    def __init__(self):
        self.logs = Path(tempfile.mkdtemp(prefix="gate-"))
        self.failed = []
        self.count = 0
        self.started = time.time()

    def step(self, name, command=None, cwd=None, check=None, summary=None, work=None, env=None):
        """Команда (или проверка на Python, возвращающая список бед, или `work` - (прошло, вывод)) - и одна строка о ней."""
        self.count += 1
        began = time.time()
        if check is not None:
            problems = check()
            ok, output = not problems, "\n".join(problems)
        elif work is not None:
            ok, output = work()
        else:
            ok, output = run_command(command, cwd, env)
        log = self.logs / (name.replace(" ", "-").replace(":", "") + ".log")
        log.write_text(output, encoding="utf-8")
        note = summary(output) if ok and summary else ""
        print(f"{'ok  ' if ok else 'FAIL'} {name}{' - ' + note if note else ''} ({time.time() - began:.0f} s)", flush=True)
        if not ok:
            self.failed.append(name)
            tail = [line for line in output.splitlines() if line.strip()][-30:]
            print("\n".join("     | " + line for line in tail), flush=True)
        return ok

    def finish(self):
        took = time.time() - self.started
        if self.failed:
            print(f"GATE: FAIL - {', '.join(self.failed)} ({self.count} steps, {took:.0f} s; logs: {self.logs})")
            return 1
        print(f"GATE: OK ({self.count} steps, {took:.0f} s; logs: {self.logs})")
        return 0


def cargo_tests(output):
    passed = failed = 0
    for line in output.splitlines():
        if line.startswith("test result:"):
            words = line.split()
            passed += int(words[3])
            failed += int(words[5])
    return f"{passed} passed" + (f", {failed} failed" if failed else "")


def selfcheck_areas():
    """Area names from the table in SelfCheck's Program.cs."""
    text = (ROOT / "TicketBoard.SelfCheck" / "Program.cs").read_text(encoding="utf-8")
    return re.findall(r'^\s+\("([\w-]+)", ', text, re.M)


def selfcheck_all(areas):
    """Build SelfCheck once, then one `dotnet SelfCheck.dll <area>` process per area, JOBS at a time. Each area has its own temp
    DataDir and fake server on a free port, and nothing else is shared (static state dies with its process): see CheckSet.cs."""
    ok, built = run_command(["dotnet", "build", "TicketBoard.SelfCheck", "-v", "q"], ROOT)
    # свежая сборка: папка прежнего net*.0 после смены платформы осталась бы рядом со старым кодом
    dll = max((ROOT / "TicketBoard.SelfCheck" / "bin" / "Debug").glob("*/TicketBoard.SelfCheck.dll"), key=lambda p: p.stat().st_mtime, default=None)
    if not ok or dll is None:
        return False, built
    ok, output = parallel([(area, ["dotnet", str(dll), area]) for area in areas], ROOT)
    return ok, output + (f"\nSelfCheck: OK - {len(areas)} areas\n" if ok else "")


def selfcheck_line(output):
    return ([line for line in output.splitlines() if line.startswith("SelfCheck:")] or [""])[-1]


def main():
    p = argparse.ArgumentParser(description="Every mechanical check of a change.")
    p.add_argument("--rust", action="store_true", help="the Rust prototype")
    p.add_argument("--cs", action="store_true", help="the C# app")
    p.add_argument("--all", action="store_true", help="both sides whatever changed")
    p.add_argument("--quick", action="store_true", help="skip the Windows clippy target and the Release build")
    p.add_argument("--tests", nargs="+", default=[], metavar="T", help="cargo test targets (default: all)")
    p.add_argument("--areas", nargs="+", default=[], metavar="A", help="SelfCheck areas (default: all)")
    p.add_argument("--since", default="origin/main", help="what the change is measured from (default: origin/main)")
    a = p.parse_args()

    # неизвестная точка отсчёта дала бы пустой список изменений и зелёные ворота без единой проверки кода
    git("rev-parse", "--verify", "--quiet", a.since + "^{commit}")
    names = changed(a.since)
    rust = a.rust or a.all or (not a.cs and any(n.startswith("rust/") for n in names))
    cs = a.cs or a.all or (not a.rust and any(n.startswith(("TicketBoard/", "TicketBoard.SelfCheck/")) for n in names))

    gate = Gate()
    gate.step("text: no hidden characters", check=hidden_characters)
    gate.step("text: LF line endings", check=lambda: crlf(names))

    if rust:
        cwd = ROOT / "rust"
        gate.step("rust: shards of the CI", [sys.executable, "../tools/shard.py", "--check", "2"], cwd)
        # уязвимости сверяет CI (`rust.yml`, deps): базу RustSec отсюда не достать; лицензии и источники - и здесь, где поставлен cargo-deny
        if shutil.which("cargo-deny"):
            gate.step("rust: licences and sources", ["cargo", "deny", "--locked", "check", "licenses", "bans", "sources"], cwd)
        gate.step("rust: fmt", ["cargo", "fmt", "--check", "--", "--color", "never"], cwd)
        gate.step("rust: clippy", ["cargo", "clippy", "--all-targets", "--", "-D", "warnings"], cwd)
        if not a.quick:
            gate.step(
                "rust: clippy for Windows",
                ["cargo", "clippy", "--all-targets", "--target", "x86_64-pc-windows-gnu", "--", "-D", "warnings"],
                cwd,
                env={"CARGO_INCREMENTAL": "0"},  # its incremental folders grew to 6 GB
            )
        targets = [arg for t in a.tests for arg in ("--test", t)]
        # исполняемые файлы идут по четыре сразу и все до конца: первая красная цель не прячет следующие
        exes = []
        gate.step("rust: tests" + (f" ({' '.join(a.tests)})" if a.tests else ""), work=lambda: rust_tests(targets, cwd, exes), summary=cargo_tests)
        if not a.quick and exes:
            gate.step("rust: the same on other days", work=lambda: other_days(exes, cwd), summary=cargo_tests)

    if cs:
        if not a.quick:
            gate.step("cs: build", ["dotnet", "build", "-c", "Release", "-v", "q"], ROOT / "TicketBoard")
        gate.step(
            "cs: SelfCheck" + (f" ({' '.join(a.areas)})" if a.areas else ""),
            work=lambda: selfcheck_all(a.areas or selfcheck_areas()),
            summary=selfcheck_line,
        )

    # таблицы сверки лежат у Rust, а сверяет их с кодом C# область parity: правка таблицы запускает её и там, где
    # сторона C# не тронута, - иначе ответ, вписанный руками, прошёл бы ворота
    if any(n.startswith(PARITY) for n in names) and not (cs and (not a.areas or "parity" in a.areas)):
        gate.step("cs: SelfCheck (parity) - the tables changed", ["dotnet", "run", "--project", "TicketBoard.SelfCheck", "--", "parity"], ROOT, summary=selfcheck_line)

    if not rust and not cs:
        print("     no code changed since " + a.since + " - text checks only (use --rust, --cs or --all to force)")
    return gate.finish()


if __name__ == "__main__":
    sys.exit(main())
