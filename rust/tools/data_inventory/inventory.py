#!/usr/bin/env python3
"""M4.1 inventory: compact.sqlite3 3.5 tables against Rust loader source references.

Usage (from anywhere):
    python rust/tools/data_inventory/inventory.py
    python rust/tools/data_inventory/inventory.py --compact-db <path> --out <md>

The report lists every table in the 3.5 compact database, whether its name is
mentioned as an identifier in `rust/crates/aaemu-game/src` (loaded/queried or
otherwise referenced), and the still-unreferenced tables grouped by prefix.
It is a read-only audit tool; it never modifies the database.
"""

from __future__ import annotations

import argparse
import re
import sqlite3
import sys
from collections import defaultdict
from pathlib import Path

WORDS = re.compile(r"[A-Za-z_][A-Za-z0-9_]*")


def tokenize_sources(src: Path) -> set[str]:
    words: set[str] = set()
    for path in sorted(src.rglob("*.rs")):
        text = path.read_text(encoding="utf-8", errors="ignore")
        words.update(WORDS.findall(text))
    return words


def main(argv: list[str]) -> int:
    script = Path(__file__).resolve()
    rust_dir = script.parents[2]
    repo = script.parents[3]
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--compact-db",
        type=Path,
        default=rust_dir / "crates" / "aaemu-game" / "app" / "Data" / "compact.sqlite3",
    )
    parser.add_argument(
        "--src",
        type=Path,
        default=rust_dir / "crates" / "aaemu-game" / "src",
    )
    parser.add_argument(
        "--out",
        type=Path,
        default=repo / "Docs" / "data-inventory-35.md",
    )
    args = parser.parse_args(argv)

    if not args.compact_db.is_file():
        print(f"compact db not found: {args.compact_db}", file=sys.stderr)
        return 2
    con = sqlite3.connect(f"file:{args.compact_db}?mode=ro", uri=True)
    rows = con.execute(
        "SELECT name FROM sqlite_master WHERE type='table' ORDER BY name"
    ).fetchall()
    tables = [r[0] for r in rows if not r[0].startswith("sqlite_")]

    words = tokenize_sources(args.src)
    referenced = [t for t in tables if t in words]
    unreferenced = [t for t in tables if t not in words]

    info: dict[str, tuple[int, list[str]]] = {}
    for t in tables:
        cols = [r[1] for r in con.execute(f'PRAGMA table_info("{t}")')]
        count = con.execute(f'SELECT COUNT(*) FROM "{t}"').fetchone()[0]
        info[t] = (count, cols)
    con.close()

    groups: dict[str, list[str]] = defaultdict(list)
    for t in unreferenced:
        parts = t.split("_")
        key = "_".join(parts[:2]) if len(parts) > 2 else t
        groups[key].append(t)

    out: list[str] = []
    a = out.append
    a("# Инвентаризация `compact.sqlite3` 3.5 против загрузчиков Rust (M4.1)")
    a("")
    a("Сгенерировано `rust/tools/data_inventory/inventory.py` (только чтение БД).")
    a("")
    a(f"- БД: `{args.compact_db.name}`")
    a(f"- Таблиц (без `sqlite_*`): **{len(tables)}**")
    a(f"- Упоминаются в `rust/crates/aaemu-game/src`: **{len(referenced)}**")
    a(f"- Ещё не упоминаются (кандидаты на порт): **{len(unreferenced)}**")
    a("")
    a("Метод: имя таблицы ищется как отдельный идентификатор в исходниках Rust (SQL-строки,")
    a("имена констант и структур). Упоминание не гарантирует полный порт загрузчика — это")
    a("карта покрытия для M4.2; таблицы без упоминаний точно не загружаются.")
    a("")
    a("## Не упомянутые таблицы по группам")
    a("")
    a("| Группа | Кол-во | Строк (сумма) | Таблицы |")
    a("|---|---:|---:|---|")
    for key in sorted(groups, key=lambda k: (-len(groups[k]), k)):
        members = groups[key]
        total_rows = sum(info[t][0] for t in members)
        a(f"| `{key}` | {len(members)} | {total_rows} | {', '.join('`'+t+'`' for t in members)} |")
    a("")
    a("## Все таблицы БД")
    a("")
    a("| Таблица | Строк | Колонок | В Rust |")
    a("|---|---:|---:|---|")
    for t in tables:
        count, cols = info[t]
        mark = "да" if t in words else "нет"
        a(f"| `{t}` | {count} | {len(cols)} | {mark} |")
    a("")
    a("## Не упомянутые таблицы: колонки")
    a("")
    a("| Таблица | Колонки |")
    a("|---|---|")
    for t in unreferenced:
        a(f"| `{t}` | {', '.join(info[t][1])} |")
    a("")

    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text("\n".join(out) + "\n", encoding="utf-8")
    print(
        f"tables={len(tables)} referenced={len(referenced)} "
        f"unreferenced={len(unreferenced)} -> {args.out}"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
