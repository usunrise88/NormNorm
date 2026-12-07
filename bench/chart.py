"""Draws the comparison chart of the README from the JSON results, as two SVG files (light and dark theme):

python -I bench/chart.py --work bench/results/2026-12-03 --out docs/images
"""
from __future__ import annotations

import argparse
import math
import sys
from html import escape
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import read_json  # noqa: E402
from google import NUMERIC  # noqa: E402

SYSTEMS = [("normnorm-main", "NormNorm"), ("rutextnorm", "rutextnorm"), ("ru-normalizr", "ru-normalizr"),
           ("saarus72", "saarus72"), ("runorm-small", "RUNorm small"), ("runorm-medium", "RUNorm medium"),
           ("runorm-big", "RUNorm big")]
OURS = "normnorm-main"
COLUMNS = [("value", "Число верно, %"), ("form", "Число дословно, %"), ("sentences", "Предложение целиком, %"),
           ("ms", "Время на предложение")]

# NormNorm in the accent hue, the rest in grey. Surfaces are those of GitHub's light and dark themes.
THEMES = {
    "light": {"surface": "#ffffff", "ink": "#1f2328", "muted": "#59636e", "grid": "#e7e9ec", "axis": "#c4c8cd",
              "ours": "#257de0", "rest": "#a7adb5"},
    "dark": {"surface": "#0d1117", "ink": "#e6edf3", "muted": "#9198a1", "grid": "#262c34", "axis": "#484f58",
             "ours": "#338ced", "rest": "#656d77"},
}

WIDTH, HEIGHT = 880, 288
NAMES_END, FIRST, COLUMN, PLOT = 120, 132, 184, 116  # names end here; columns start here; column width; plot length
TOP, ROW, BAR = 36, 26, 14
LOG_FROM, LOG_TO = -3, 3  # 1 µs … 1 s, in milliseconds


def comma(x: float, digits: int) -> str:
    return f"{x:.{digits}f}".replace(".", ",")


def duration(ms: float) -> str:
    if ms < 0.01:
        return f"{ms * 1000:.0f} мкс"
    if ms < 1:
        return f"{comma(ms, 2)} мс"
    if ms < 10:
        return f"{comma(ms, 1)} мс"
    return f"{ms:.0f} мс"


def measures(work: Path) -> tuple[dict[str, dict[str, float]], int]:
    google, speed = read_json(work / "google_test.json"), read_json(work / "speed.json")
    out = {}
    for key, _ in SYSTEMS:
        r = google[key]
        total, form, value = (sum(r["classes"].get(c, [0, 0, 0])[i] for c in NUMERIC) for i in range(3))
        done, right = r["sentences"]["all"]
        out[key] = {"value": 100 * value / total, "form": 100 * form / total, "sentences": 100 * right / done,
                    "ms": speed[f"latency:{key}:cpu"]["mean_ms"]}
    return out, google["_data"]["sentences"]


def text(x: float, y: float, s: str, fill: str, size: float = 12.5, weight: int = 400, anchor: str = "start") -> str:
    return (f'<text x="{x:.1f}" y="{y:.1f}" fill="{fill}" font-size="{size}" font-weight="{weight}" '
            f'text-anchor="{anchor}">{escape(s)}</text>')


def bar(x: float, y: float, length: float, fill: str) -> str:
    """Square at the baseline, rounded by 4px at the data end."""
    r = min(4.0, length)
    return (f'<path fill="{fill}" d="M{x:.1f} {y:.1f}h{length - r:.1f}q{r:.1f} 0 {r:.1f} {r:.1f}v{BAR - 2 * r:.1f}'
            f'q0 {r:.1f} {-r:.1f} {r:.1f}h{r - length:.1f}z"/>')


def column(x: float, key: str, title: str, data: dict, c: dict) -> list[str]:
    bottom = TOP + ROW * len(SYSTEMS)
    timing = key == "ms"
    best = (min if timing else max)(d[key] for d in data.values())
    out = [text(x, 20, title, c["ink"], 12.5, 600)]

    def at(ms: float) -> float:
        return x + (math.log10(ms) - LOG_FROM) / (LOG_TO - LOG_FROM) * PLOT

    if timing:
        for power, label in ((-3, "1 мкс"), (0, "1 мс"), (3, "1 с")):
            gx = at(10.0 ** power)
            out.append(f'<path stroke="{c["grid"]}" stroke-width="1" d="M{gx:.1f} {TOP}V{bottom}"/>')
            out.append(text(gx, bottom + 13, label, c["muted"], 10.5, anchor="middle"))
    else:
        out.append(f'<path stroke="{c["axis"]}" stroke-width="1" d="M{x - 0.5} {TOP}V{bottom}"/>')

    for i, (system, _) in enumerate(SYSTEMS):
        mid = TOP + ROW * i + ROW / 2
        fill = c["ours"] if system == OURS else c["rest"]
        v = data[system][key]
        weight = 700 if v == best else 400  # bold: the best of the column, whoever it is
        if timing:
            out.append(f'<circle cx="{at(v):.1f}" cy="{mid:.1f}" r="5" fill="{fill}" stroke="{c["surface"]}" '
                       'stroke-width="2"/>')
            out.append(text(at(v) + 9, mid + 4.5, duration(v), c["ink"], 12.5, weight))
        else:
            length = PLOT * v / 100
            out.append(bar(x, mid - BAR / 2, length, fill))
            out.append(text(x + length + 6, mid + 4.5, comma(v, 1), c["ink"], 12.5, weight))
    return out


def chart(data: dict, sentences: int, date: str, theme: str) -> str:
    c = THEMES[theme]
    count = f"{sentences:,}".replace(",", " ")
    summary = "; ".join(f"{name}: " + ", ".join(
        f"{title.removesuffix(', %').lower()} {duration(data[k][key]) if key == 'ms' else comma(data[k][key], 1) + ' %'}"
        for key, title in COLUMNS) for k, name in SYSTEMS)
    out = [f'<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{HEIGHT}" viewBox="0 0 {WIDTH} {HEIGHT}" '
           'role="img" font-family="system-ui, -apple-system, \'Segoe UI\', Roboto, sans-serif">',
           "<title>Сравнение нормализаторов на тесте Google</title>",
           f"<desc>{escape(summary)}</desc>",
           f'<rect width="{WIDTH}" height="{HEIGHT}" fill="{c["surface"]}"/>']
    for i, (system, name) in enumerate(SYSTEMS):
        out.append(text(NAMES_END, TOP + ROW * i + ROW / 2 + 4.5, name, c["ink"], 12.5,
                        700 if system == OURS else 400, "end"))
    for i, (key, title) in enumerate(COLUMNS):
        out += column(FIRST + COLUMN * i, key, title, data, c)
    notes = [f"Google TN, русский тест: {count} предложений, {date}. CPU, среднее время, шкала времени логарифмическая.",
             "NormNorm вызван из Rust, остальные из Python. rutextnorm настроен на этом эталоне.",
             "saarus72 дообучалась в том числе на данных конкурса Kaggle из того же корпуса."]
    out += [text(12, HEIGHT - 8 - 16 * (len(notes) - 1 - i), line, c["muted"], 11.5) for i, line in enumerate(notes)]
    out.append("</svg>")
    return "\n".join(out) + "\n"


def main() -> None:
    a = argparse.ArgumentParser()
    a.add_argument("--work", required=True, help="folder with google_test.json and speed.json")
    a.add_argument("--out", required=True)
    a.add_argument("--date", default="", help="date of the run; by default the name of the --work folder")
    args = a.parse_args()
    work, out = Path(args.work), Path(args.out)
    data, sentences = measures(work)
    out.mkdir(parents=True, exist_ok=True)
    for theme in THEMES:
        path = out / f"benchmark-{theme}.svg"
        path.write_text(chart(data, sentences, args.date or work.resolve().name, theme), encoding="utf-8", newline="\n")
        print(path)


if __name__ == "__main__":
    main()
