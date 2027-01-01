#!/usr/bin/env python3
"""Мутанты для строк, которые изменил раунд (прототип на Rust): заметят ли проверки подложенную ошибку?

    python3 tools/mutants.py --since <ref>            # каждый изменённый файл rust/src - против своих проверок
    python3 tools/mutants.py --since <ref> --list     # только сосчитать
    python3 tools/mutants.py --since <ref> --file src/board.rs --iterate   # один файл; только выжившие в прошлый раз

    python3 tools/mutants.py --since <ref> --warm -j 3   # с собранными зависимостями: каждый файл на пять минут быстрее

cargo-mutants работает в копиях дерева (рабочее не трогает), но копию снимает в начале прогона - пока он идёт,
rust/ не править. Новый файл, ещё не добавленный в git, проверяется целиком. Выживший - это недостающая проверка
(отдать тестировщику) или равнозначный мутант (сказать почему в docs/HISTORY.md; обычно такую ветку кода можно
упростить). Код возврата 1 - есть выживший или прогон не состоялся. Строки вывода - английские: их цитируют роли.

У C# списки мутантов написаны руками, по областям: python3 TicketBoard.SelfCheck/mutants/mutate.py <areas> -j 3
"""
import argparse
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
RUST = ROOT / "rust"

# какие цели cargo test держат файл (без -C каждый мутант собирает все цели проверок: минута вместо восьми секунд);
# "lib" - модули #[cfg(test)] внутри src (cargo test --lib): без неё их проверки мутантов не видят
CHECKS = {
    "src/app.rs": ["board_look", "board_panel", "ui", "capture", "keys", "lib", "autoexport_app", "autosync_app", "sync_message", "shown_again", "startup_once",
                   "readonly_corrupt", "settings_readonly", "settings_apply", "settings_window", "tray", "finder_memory", "panel_files", "panel_files_save", "card_menu", "panel_conversation", "panel_ask", "panel_export", "tray_board", "board_window",
                   "open_app", "settings_knowledge", "settings_knowledge_midpass", "centre_pass", "centre_push", "centre_review", "similar_window", "own_board", "own_columns"],
    # окно «База знаний»: имя файла без записи здесь значило бы tests/centre.rs — проверки правил, а не окна
    "src/app/centre.rs": ["centre_window", "centre_pass", "centre_push", "centre_settings", "centre_review", "own_board", "own_columns"],
    "src/app/palette.rs": ["palette", "palette_actions", "palette_review", "centre_pass", "centre_review", "own_board", "own_columns", "own_switch", "palette_base"],
    "src/app/ask.rs": ["panel_ask", "panel_export", "palette_actions", "palette_review", "centre_pass", "centre_review", "own_switch"],
    "src/app/panel.rs": ["board_panel", "ui", "finder_ticks", "keys", "lib", "autoexport_app", "autosync_app", "sync_message", "panel_files", "panel_files_save", "panel_conversation", "panel_ask", "panel_export", "similar_window", "own_board"],
    "src/app/attachments.rs": ["panel_files", "panel_files_save", "finder_preview", "own_switch"],
    "src/shell.rs": ["panel_files", "panel_files_save"],
    "src/app/refresh.rs": ["ui", "keys", "lib", "autoexport_app", "autosync_app", "sync_message", "own_board", "own_columns"],
    "src/app/dialog.rs": ["ui", "keys", "lib", "autoexport_app", "autosync_app", "sync_message", "tray"],
    "src/diagnostics.rs": ["diagnostics", "diagnostics_app", "crash"],
    "src/diagnostics/report.rs": ["diagnostics", "diagnostics_app"],
    "src/diagnostics/words.rs": ["diagnostics"],
    "src/app/diagnosis.rs": ["diagnostics_app"],
    "src/journal.rs": ["journal", "diagnostics_app"],
    "src/tables.rs": ["tables"],
    "src/tables/xlsx.rs": ["tables"],
    "src/tables/xls.rs": ["tables"],
    "src/compound.rs": ["mail", "tables"],
    "src/app/silence.rs": ["silent_board", "silent_look", "turn_board", "turn_view", "reply_app"],
    "src/app/update.rs": ["update_window", "reply_app"],
    "src/update.rs": ["update", "update_install"],
    "src/update/install.rs": ["update_install"],
    "src/update/sha256.rs": ["update_install"],
    "src/queries.rs": ["queries", "queries_app"],
    "src/app/queries.rs": ["queries_app"],
    "src/app/conversations.rs": ["ui", "autosync_app", "sync_message", "panel_conversation", "own_switch"],
    "src/app/autosync.rs": ["autosync_app", "autoexport_app", "settings_apply", "open_app", "centre_pass"],
    "src/autosync.rs": ["autosync_read", "autosync_apply", "autosync_app"],
    "src/autosync/read.rs": ["autosync_read", "autosync_app"],
    "src/autosync/apply.rs": ["autosync_apply", "autosync_app"],
    "src/autosync/news.rs": ["autosync_news", "autosync_app", "own_columns"],
    "src/autosync/skip.rs": ["autosync_skip", "autosync_app"],
    "src/autoexport.rs": ["autoexport_app", "autosync_app", "autoexport_open", "settings_knowledge_midpass", "centre_review"],
    "src/keys.rs": ["keys", "lib"],
    "src/board.rs": ["board", "note_files", "board_window", "board_look", "board_panel", "own_board", "own_columns"],
    "src/store.rs": ["store", "startup", "ui", "readonly_corrupt", "startup_once"],
    "src/startup.rs": ["startup", "startup_once", "tray"],
    "src/single.rs": ["startup", "single"],
    "src/app/finder.rs": ["finder", "finder_line", "finder_ticks", "finder_base", "finder_preview", "finder_keys", "finder_review", "finder_lists", "finder_copy", "finder_export", "finder_found", "finder_open", "finder_rows", "finder_memory", "settings_apply", "lib", "panel_conversation", "palette", "palette_actions", "palette_review", "centre_pass", "centre_review", "similar_window", "own_board", "own_columns"],
    # with_flagged зовут F5 и автообновление — его держат их проверки, не tests/rules.rs
    "src/rules.rs": ["rules", "lib", "sync", "refresh", "autosync_apply", "autosync_read"],
    "src/intraservice/mod.rs": ["intraservice", "download", "directories", "search", "export_read", "export_found", "autoexport_pass", "lib"],
    "src/intraservice/body.rs": ["intraservice", "download", "directories", "search", "export_read", "export_found", "autoexport_pass", "lib"],
    "src/intraservice/files.rs": ["intraservice", "download", "directories", "search", "export_read", "export_found", "autoexport_pass", "lib"],
    "src/settings/mod.rs": ["settings", "settings_marking", "settings_write", "settings_readonly", "settings_denied", "download",
                            "autoexport_rules", "ui", "autosync_app", "settings_form", "autoexport_app", "knowledge_open",
                            "settings_knowledge", "settings_presets", "settings_own"],
    "src/settings/form.rs": ["settings_form", "settings_marking", "settings_window", "settings_knowledge", "settings_own"],
    "src/hotkey.rs": ["hotkey", "hotkey_route"],
    "src/conditions.rs": ["conditions", "settings_presets"],
    "src/app/finder/line.rs": ["finder_line", "finder_memory", "finder_lists", "finder", "palette"],
    "src/app/finder/base.rs": ["finder_base", "finder_memory", "open_app", "palette", "palette_review", "centre_pass", "centre_window", "similar_window"],
    "src/conversation.rs": ["conversation", "panel_conversation"],
    "src/export/ask.rs": ["ask", "panel_ask", "centre_folder"],
    "src/app/apply.rs": ["capture", "settings_apply", "settings_window", "tray", "panel_files", "panel_files_save", "panel_export", "tray_board", "board_window", "settings_knowledge_midpass", "settings_knowledge_midpush", "centre_window", "centre_settings", "centre_review", "similar_window", "own_board", "own_columns", "own_switch"],
    "src/app/settings.rs": ["settings_window", "settings_marking", "settings_knowledge", "centre_settings", "own_board", "own_columns"],
    "src/app/repaint.rs": ["shown_again"],
    "src/git.rs": ["git_sync"],
    "src/words.rs": ["words", "similar", "base_index"],
    "src/export/index.rs": ["base_index", "palette_base"],
    "src/export/texts.rs": ["texts", "note_files", "tables_base"],
    "src/centre.rs": ["centre", "note_files", "tables_base"],
    "src/export/texts_queue.rs": ["texts_queue", "note_files", "autoexport_texts", "tables_base"],
    "src/app/palette/base.rs": ["palette_base", "palette_base_layout"],
    "src/similar.rs": ["similar"],
    "src/pages.rs": ["pages", "turn"],
    "src/export/notes.rs": ["note_files", "notes", "notes_pass"],
    "src/reply.rs": ["reply"],
    "src/intraservice/write.rs": ["write"],
    "src/app/reply.rs": ["reply_app", "reply_move", "work_reply"],
    "src/app/reply/look.rs": ["reply_app", "work_reply"],
    "src/app/work.rs": ["finder_lists", "similar_window", "work_jobs", "work_board", "work_card", "work_reply", "work_finder", "work_palette", "diagnostics_app", "update_window"],
    "src/crash.rs": ["crash"],
    "src/clock.rs": ["clock"],
    "src/app/attach_note.rs": ["paste_app", "paste_rules", "paste_look"],
    "src/marking.rs": ["marking", "queries", "tables"],
    "src/app/marking.rs": ["marking_app", "queries_app"],
    "src/app/pages.rs": ["pages_window", "queries_app"],
    "src/export/solution.rs": ["solution"],
    "src/export/read.rs": ["export_back", "palette_base", "solution", "knowledge_open"],
    "src/app/similar.rs": ["similar_window", "similar_layout", "pages_window", "queries_app", "marking_app"],
    "src/knowledge.rs": ["knowledge_open", "note_files", "autoexport_open", "local_time", "turn", "turns", "notes_pass"],
    "src/turns.rs": ["turns", "turn_view", "turn_card"],
    "src/app/turns.rs": ["turn_view", "turn_card", "own_board"],
    "src/link.rs": ["link", "capture", "own_board"],
    "src/capture.rs": ["capture", "own_board"],
    "src/refresh.rs": ["refresh", "own_columns"],
    "src/tray.rs": ["tray", "tray_board", "own_board", "own_columns"],
    "src/autostart.rs": ["tray"],
    "src/search.rs": ["search", "finder_found", "finder_memory", "lib"],
    "src/export.rs": ["export", "download", "export_read", "export_files", "export_rows", "ask", "panel_ask"],
    "src/export/files.rs": ["note_files", "export_files", "export_attachments", "export_rows", "export_table", "autoexport_pass", "export_turn", "lib", "ask", "centre_folder"],
    "src/export/files/names.rs": ["note_files", "export_files", "export_attachments", "export_rows", "export_table", "autoexport_pass", "export_turn", "lib", "ask", "centre_folder"],
    "src/export/files/index.rs": ["note_files", "export_files", "export_attachments", "export_rows", "export_table", "autoexport_pass", "export_turn", "lib", "ask", "centre_folder"],
    "src/disk.rs": ["export_files", "export_attachments", "export_rows", "export_table", "autoexport_pass", "export_turn", "lib", "autosync_skip", "autoexport_app"],
    "src/export/closed.rs": ["autoexport_rules", "autoexport_pass", "autoexport_app"],
    "src/export/table.rs": ["export_table", "lib", "export_back", "solution"],
    "src/export/run.rs": ["export_rows", "export_attachments", "export_found", "export_progress", "finder_export", "autoexport_pass", "export_turn", "lib", "finder_memory", "panel_export", "autoexport_open"],
    "src/export/run/ticket.rs": ["export_rows", "export_attachments", "export_found", "export_progress", "finder_export", "autoexport_pass", "export_turn", "lib", "finder_memory", "panel_export", "autoexport_open"],
    "src/export/run/words.rs": ["export_rows", "export_attachments", "export_found", "export_progress", "finder_export", "autoexport_pass", "export_turn", "lib", "finder_memory", "panel_export", "autoexport_open"],
    "src/export/run/turn.rs": ["export_rows", "export_attachments", "export_found", "export_progress", "finder_export", "autoexport_pass", "export_turn", "lib", "panel_export"],
    "src/export/run/found.rs": ["export_rows", "export_attachments", "export_found", "export_progress", "finder_export", "autoexport_pass", "export_turn", "lib"],
    "src/export/pass.rs": ["autoexport_pass", "autoexport_app"],
    "src/intraservice/charset.rs": ["intraservice"],
    "src/intraservice/errors.rs": ["errors"],
    "src/intraservice/html.rs": ["html"],
    "src/intraservice/parse.rs": ["parse"],
    "src/intraservice/redirect.rs": ["download"],
    "src/intraservice/query.rs": ["query", "export_found"],
}
# это на Linux не запустить ни одной проверкой: цикл событий, вызовы Win32
SKIPPED = {"src/main.rs": "needs a real event loop", "src/clipboard.rs": "Windows only", "src/lib.rs": "module list"}


def git(*args):
    run = subprocess.run(["git", *args], cwd=RUST, capture_output=True, text=True)
    if run.returncode != 0:
        sys.exit(f"MUTANTS: FAIL - git {' '.join(args)}: {run.stderr.strip() or 'exit ' + str(run.returncode)}")
    return run.stdout


def checks_of(source, extra=()):
    """Цели проверок файла: из карты, по имени файла и те, что добавлены руками (--checks)."""
    stem = Path(source).stem
    own = CHECKS.get(source) or ([stem] if (RUST / "tests" / f"{stem}.rs").exists() else [])
    # своих целей нет — гоняются все проверки: добавленные руками этого не сужают
    return own + [t for t in extra if t not in own] if own else []


def lines(path):
    return [line for line in path.read_text(encoding="utf-8").splitlines() if line.strip()] if path.exists() else []


def warm_copy(to, needed):
    """Копия rust/ вместе с собранным target. Время файлов сохраняется - по нему cargo и видит, что зависимости собраны;
    у самого cargo-mutants (--copy-target) оно теряется, и всё собирается заново. Проверок полторы сотни по 50 МБ, прогону нужны
    единицы (`needed`): остальные собранные не копируются - две полные копии однажды чуть не съели диск."""
    others = {t.stem for t in (RUST / "tests").glob("*.rs")} - needed
    skip = shutil.ignore_patterns("incremental", "examples", "x86_64-pc-windows-gnu", "mutants.out*")

    def ignore(folder, names):
        unneeded = {n for n in names if n.rpartition("-")[0] in others} if folder.endswith("deps") else set()
        return skip(folder, names) | unneeded
    shutil.rmtree(to, ignore_errors=True)
    shutil.copytree(RUST, to, symlinks=True, ignore=ignore)
    shutil.copytree(RUST / "examples", to / "examples")
    return to


def main():
    p = argparse.ArgumentParser(description="Mutants for the changed lines of rust/src.")
    p.add_argument("--since", required=True, help="the commit the round started from")
    p.add_argument("--file", nargs="+", default=[], help="only these files (src/...)")
    p.add_argument("--list", action="store_true", help="count the mutants, run nothing")
    p.add_argument("--iterate", action="store_true", help="only the mutants that survived the previous run (same --out)")
    p.add_argument("-j", type=int, default=4, help="copies in parallel (default 4)")
    p.add_argument("--out", help="where cargo-mutants keeps its results (default: a new temp folder)")
    p.add_argument("--timeout", type=int, help="seconds a mutant's checks may run (a mutant that loops costs this much)")
    p.add_argument("--warm", action="store_true",
                   help="own copies with the built rust/target, a shard in each: no rebuild of the dependencies (5 min a file); "
                        "build the checks first (cargo test --no-run); needs -j times the size of rust/target on disk")
    p.add_argument("--checks", nargs="+", default=[], metavar="T",
                   help="extra cargo test targets for every file (when a file's checks live elsewhere too; lib = unit tests in src)")
    p.add_argument("--only", nargs="+", default=[], metavar="T", help="exactly these cargo test targets instead of the map's (a round's own checks: minutes)")
    a = p.parse_args()
    if a.only:
        CHECKS.update({source: a.only for source in a.file})
    if a.warm and a.iterate:
        p.error("--warm runs shards, and a shard doesn't know what another one caught: no --iterate with it")

    # пошаговая сборка включена, что бы ни стояло в окружении: после первой сборки копии мутант пересобирает только своё (секунды; без неё - больше минуты)
    env = dict(os.environ, CARGO_PROFILE_DEV_DEBUG="0", CARGO_TERM_COLOR="never", CARGO_INCREMENTAL="1")
    # неизвестная точка отсчёта дала бы «ничего не менялось» и зелёный итог
    git("rev-parse", "--verify", "--quiet", a.since + "^{commit}")
    diff = git("diff", "--relative", a.since, "--", "src")
    in_diff = {line[6:] for line in diff.splitlines() if line.startswith("+++ b/src/")}
    # новый файл, которого git ещё не знает, в diff не попадает - его мутанты берутся по всему файлу
    untracked = {name for name in git("ls-files", "--others", "--exclude-standard", "--", "src").split("\n") if name.endswith(".rs")}
    sources = sorted(in_diff | untracked)
    if a.file:
        unknown = [f for f in a.file if f not in sources]
        if unknown:
            print(f"MUTANTS: FAIL - not among the files changed since {a.since}: {', '.join(unknown)} (changed: {', '.join(sources) or 'none'})")
            return 1
        sources = [s for s in sources if s in a.file]
    if not sources:
        print(f"MUTANTS: nothing changed in rust/src since {a.since}")
        return 0
    out = Path(a.out) if a.out else Path(tempfile.mkdtemp(prefix="mutants-"))
    out.mkdir(parents=True, exist_ok=True)
    patch = out / "round.diff"
    patch.write_text(diff, encoding="utf-8")

    needed = {t for source in sources for t in checks_of(source, a.checks)}
    trees = [] if a.list or not a.warm else [warm_copy(out / f"tree-{k}", needed) for k in range(a.j)]
    missed_total, rows = [], []
    for source in sources:
        if source in SKIPPED:
            rows.append((source, f"skipped: {SKIPPED[source]}"))
            continue
        base = ["cargo", "mutants", "-f", source, *([] if source in untracked else ["--in-diff", str(patch)])]
        whole = " (a new file: all of it)" if source in untracked else ""
        if a.list:
            listed = subprocess.run([*base, "--list"], cwd=RUST, env=env, capture_output=True, text=True).stdout
            rows.append((source, f"{len([m for m in listed.splitlines() if m.strip()])} mutants{whole}, checks: {' '.join(checks_of(source, a.checks)) or 'ALL (no test target of its own)'}"))
            continue
        where = out / source.replace("/", "_")
        only = [arg for t in checks_of(source, a.checks) for arg in (("-C=--lib",) if t == "lib" else ("-C=--test", f"-C={t}"))]
        command = [*base, *only, *(["--timeout", str(a.timeout)] if a.timeout else [])]
        print(f"... {source}{whole} against {' '.join(checks_of(source, a.checks)) or 'all checks'}", flush=True)
        # (где идёт, что добавлено к команде, куда пишет): прогон один — или по одному на копию, каждой своя доля мутантов
        parts = ([(tree, ["--in-place", "--shard", f"{k}/{len(trees)}"], where / str(k)) for k, tree in enumerate(trees)]
                 or [(RUST, ["-j", str(a.j), *(["--iterate"] if a.iterate else [])], where)])
        log = out / (source.replace("/", "_") + ".log")
        where.mkdir(exist_ok=True)
        with log.open("w", encoding="utf-8") as told:
            runs = [subprocess.Popen([*command, *extra, "-o", str(to)], cwd=tree, env=env, stdout=told, stderr=subprocess.STDOUT) for tree, extra, to in parts]
        codes = [run.wait() for run in runs]
        results = [to / "mutants.out" for _, _, to in parts if (to / "mutants.out").exists()]
        if not any(codes) and not results:
            # в изменённых строках нечего подменять (комментарий, use, константа) - cargo-mutants ничего не запускает
            rows.append((source, "no mutants in the changed lines"))
            continue
        if any(code not in (0, 2, 3) for code in codes) or not results:
            # 2 - есть выжившие, 3 - зависшие; прочее - прогон, который ничего не проверил (сломанная основа, нет места)
            rows.append((source, f"RUN FAILED (exit {', '.join(map(str, codes))}) - see {log}"))
            missed_total.append(f"{source}: the run failed")
            continue
        caught, missed, timeout, unviable = ([m for r in results for m in lines(r / f"{kind}.txt")] for kind in ("caught", "missed", "timeout", "unviable"))
        # зависший мутант считается пойманным (проверка заметила тем, что не кончилась) - как у прогона C#
        rows.append((source, f"{len(caught) + len(timeout)} of {len(caught) + len(timeout) + len(missed)} caught" + (f", {len(unviable)} don't build" if unviable else "")))
        missed_total += missed

    for tree in trees:
        shutil.rmtree(tree, ignore_errors=True)
    for source, text in rows:
        print(f"{source:34} {text}")
    for m in missed_total:
        print("  SURVIVED " + m)
        # строка, в которую подложена ошибка, - то, что нужно тестировщику для недостающей проверки
        where = m.split(":")
        if len(where) > 2 and where[1].isdigit() and (RUST / where[0]).is_file():
            source = (RUST / where[0]).read_text(encoding="utf-8").splitlines()
            if int(where[1]) <= len(source):
                print("           | " + source[int(where[1]) - 1].strip())
    print(f"MUTANTS: {'FAIL - ' + str(len(missed_total)) + ' survived' if missed_total else 'OK'} (results: {out})")
    return 1 if missed_total else 0


if __name__ == "__main__":
    sys.exit(main())
