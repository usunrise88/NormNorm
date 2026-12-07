"""Turns the JSON results into Markdown tables: python -I report.py --work DIR [--out tables.md]."""
from __future__ import annotations

import argparse
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from accuracy import ALL  # noqa: E402
from common import read_json, reference_sets  # noqa: E402
from google import CONVENTIONAL, NUMERIC  # noqa: E402

NAMES = {"identity": "без нормализации", "normnorm-main": "NormNorm", "normnorm-ffi": "NormNorm из Python",
         "ru-normalizr": "ru-normalizr", "rutextnorm": "rutextnorm", "runorm-small": "RUNorm small",
         "runorm-medium": "RUNorm medium", "runorm-big": "RUNorm big", "saarus72": "saarus72"}


def num(x: float, digits: int = 1) -> str:
    return f"{x:,.{digits}f}".replace(",", " ").replace(".", ",")


def share(part: int, whole: int) -> str:
    return num(100 * part / whole) if whole else "—"


def table(head: list[str], rows: list[list[str]]) -> str:
    lines = ["| " + " | ".join(head) + " |", "|---|" + "---:|" * (len(head) - 1)]
    lines += ["| " + " | ".join(r) + " |" for r in rows]
    return "\n".join(lines) + "\n"


def google_tables(g: dict) -> str:
    systems = [s for s in ALL if s in g]
    rows = []
    for s in systems:
        r = g[s]
        c = [sum(r["classes"].get(k, [0, 0, 0])[i] for k in NUMERIC) for i in range(3)]
        sentences = r["sentences"]
        lost = 1000 * (r["plain"][0] - r["plain"][1]) / r["plain"][0]
        rows.append([NAMES[s], share(c[1], c[0]), share(c[2], c[0]),
                     share(sentences["all"][1], sentences["all"][0]) + f" ({num(100 * r['ci_all'][0])}–{num(100 * r['ci_all'][1])})",
                     share(*reversed(sentences["with_numbers"])), share(*reversed(sentences["plain_only"])),
                     num(lost), str(r["errors"])])
    first = g[systems[0]]
    numeric = sum(first["classes"].get(k, [0])[0] for k in NUMERIC)
    counts = {k: v[0] for k, v in first["sentences"].items()}
    out = [f"Данные: {g['_data']}\n",
           f"Числовых токенов: {numeric}; предложений: все {counts.get('all')}, с числами {counts.get('with_numbers')}, "
           f"без чисел {counts.get('plain_only')}; обычных русских слов: {first['plain'][0]}; "
           f"токенов с неверным эталоном: {first['broken'][0]}\n",
           table(["Система", "Числовые токены: та же форма, %", "то же значение, %", "Предложения целиком, % (95 % ДИ)",
                  "из них с числами, %", "из них без чисел, %", "Потеряно обычных слов на 1000", "Сбои"], rows)]
    for title, classes in (("Числовые классы: форма / значение, %", NUMERIC),
                           ("Классы, где эталон — условность: форма, %", [*CONVENTIONAL, "PLAIN"])):
        rows = []
        for k in classes:
            n = first["classes"].get(k, [0, 0, 0])[0]
            if not n:
                continue
            cells = []
            for s in systems:
                c = g[s]["classes"].get(k, [0, 0, 0])
                cells.append(f"{share(c[1], c[0])} / {share(c[2], c[0])}" if classes is NUMERIC else share(c[1], c[0]))
            rows.append([f"{k} ({n})", *cells])
        out += [f"\n{title}\n", table(["Класс (токенов)", *[NAMES[s] for s in systems]], rows)]
    out.append("\nСовпали с неверным эталоном: " + ", ".join(f"{NAMES[s]} {g[s]['broken'][1]}" for s in systems) + "\n")
    out.append("Время прогона, с: " + ", ".join(f"{NAMES[s]} {sum(g[s]['run']['passes_sec']):.0f} ({g[s]['run']['device']})"
                                                for s in systems) + "\n")
    return "\n".join(out)


def set_table(a: dict) -> str:
    sets = reference_sets()
    rows = []
    for s in [s for s in ALL if s in a]:
        cells = []
        for x in sets:
            r = a[s][x["key"]]
            cells.append(f"{r['loose']}" + (f" (сбоев {r['errors']})" if r["errors"] else ""))
        rows.append([NAMES[s], *cells])
    return table(["Система", *[x["title"] if "(" in x["title"] else f"{x['title']} ({len(x['cases'])})" for x in sets]], rows) + \
        "\n" + "\n".join(f"* {x['title']} — {x['home']}" for x in sets) + "\n"


def speed_tables(t: dict) -> str:
    rows = []
    for key, r in t.items():
        if not key.startswith("latency:"):
            continue
        _, system, device = key.split(":")
        place = "CPU" if device == "cpu" else "GPU" + (f", {r['dtype']}" if r.get("dtype") not in (None, "float32") else "")
        rows.append([NAMES[system], place, num(r["p50_ms"], 3), num(r["mean_ms"], 3), num(r["p95_ms"], 3),
                     num(r["chars_per_sec"], 0), num(r["load_sec"], 2), num(r["peak_rss_mb"] or 0, 0),
                     num(r["peak_gpu_mb"], 0) if r.get("peak_gpu_mb") else "—"])
    out = [f"Выборка: {t['_sample']}\n",
           table(["Система", "Где", "p50, мс", "среднее, мс", "p95, мс", "знаков/с", "загрузка, с", "пик ОЗУ, МБ", "пик видеопамяти, МБ"], rows)]
    rows = [[NAMES[k.split(":", 1)[1]], num(r["sec"], 3), num(r["chars"] / r["sec"] / 1e6, 2), num(r["peak_rss_mb"], 0)]
            for k, r in t.items() if k.startswith("long:")]
    out += ["\nОдин длинный текст\n", table(["Система", "с", "млн знаков/с", "пик ОЗУ, МБ"], rows)]
    rows = [[k.removeprefix("cold:"), num(r["sec"], 3), str(r["repeats"])] for k, r in t.items() if k.startswith("cold:")]
    out += ["\nХолодный старт до первого ответа\n", table(["Запуск", "с (медиана)", "повторов"], rows)]
    out.append("\nРазмер на диске: " + str(t.get("sizes")) + "\n")
    return "\n".join(out)


def main() -> None:
    a = argparse.ArgumentParser()
    a.add_argument("--work", required=True)
    a.add_argument("--out", default="")
    args = a.parse_args()
    work = Path(args.work)
    parts = []
    for file, title, render in (("google_test.json", "Google, тестовая часть", google_tables),
                                ("accuracy.json", "Эталонные наборы: совпало (без учёта регистра, «ё» и пунктуации)", set_table),
                                ("speed.json", "Скорость и память", speed_tables)):
        if (work / file).exists():
            parts.append(f"## {title}\n\n{render(read_json(work / file))}")
    out = Path(args.out) if args.out else work / "tables.md"
    out.write_text("\n".join(parts), encoding="utf-8")
    print(out)


if __name__ == "__main__":
    main()
