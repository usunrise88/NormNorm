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

# One order for all panels (by the first one), so a system keeps its row.
SYSTEMS = [("normnorm-main", "NormNorm"), ("rutextnorm", "rutextnorm"), ("ru-normalizr", "ru-normalizr"),
           ("runorm-small", "RUNorm small"), ("runorm-medium", "RUNorm medium"), ("runorm-big", "RUNorm big")]
OURS = "normnorm-main"

# Emphasis: NormNorm in the accent hue, the rest in grey. Surfaces are those of GitHub's light and dark themes.
THEMES = {
    "light": {"surface": "#ffffff", "ink": "#1f2328", "muted": "#59636e", "grid": "#e7e9ec", "axis": "#c4c8cd",
              "ours": "#257de0", "rest": "#a7adb5"},
    "dark": {"surface": "#0d1117", "ink": "#e6edf3", "muted": "#9198a1", "grid": "#262c34", "axis": "#484f58",
             "ours": "#338ced", "rest": "#656d77"},
}

WIDTH, HEIGHT = 880, 578
PANEL, LABELS, PLOT = 416, 112, 244  # panel width, room for the system names, length of the plot
ROW, BAR = 26, 14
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


def measures(work: Path) -> dict[str, dict[str, float]]:
    google, speed = read_json(work / "google_test.json"), read_json(work / "speed.json")
    out = {}
    for key, _ in SYSTEMS:
        r = google[key]
        total, form, value = (sum(r["classes"].get(c, [0, 0, 0])[i] for c in NUMERIC) for i in range(3))
        done, right = r["sentences"]["all"]
        gpu = speed.get(f"latency:{key}:cuda")
        out[key] = {"value": 100 * value / total, "form": 100 * form / total, "sentences": 100 * right / done,
                    "ms": speed[f"latency:{key}:cpu"]["p50_ms"], "gpu_ms": gpu["p50_ms"] if gpu else None,
                    "count": google["_data"]["sentences"]}
    return out


def text(x: float, y: float, s: str, fill: str, size: float = 12.5, weight: int = 400, anchor: str = "start") -> str:
    return (f'<text x="{x:.1f}" y="{y:.1f}" fill="{fill}" font-size="{size}" font-weight="{weight}" '
            f'text-anchor="{anchor}">{escape(s)}</text>')


def bar(x: float, y: float, length: float, fill: str) -> str:
    """Square at the baseline, rounded by 4px at the data end."""
    r = min(4.0, length)
    return (f'<path fill="{fill}" d="M{x:.1f} {y:.1f}h{length - r:.1f}q{r:.1f} 0 {r:.1f} {r:.1f}v{BAR - 2 * r:.1f}'
            f'q0 {r:.1f} {-r:.1f} {r:.1f}h{r - length:.1f}z"/>')


def panel(x: float, y: float, title: str, note: str, key: str, data: dict, c: dict) -> list[str]:
    start, top = x + LABELS, y + 34
    bottom = top + ROW * len(SYSTEMS)
    out = [text(x, y, title, c["ink"], 14, 600), text(x, y + 18, note, c["muted"], 12)]
    timing = key == "ms"

    def at(ms: float) -> float:
        return start + (math.log10(ms) - LOG_FROM) / (LOG_TO - LOG_FROM) * PLOT

    if timing:
        for power in range(LOG_FROM, LOG_TO + 1):
            gx = at(10.0 ** power)
            out.append(f'<path stroke="{c["grid"]}" stroke-width="1" d="M{gx:.1f} {top}V{bottom}"/>')
        for power, label in ((-3, "1 мкс"), (0, "1 мс"), (3, "1 с")):
            out.append(text(at(10.0 ** power), bottom + 15, label, c["muted"], 11, anchor="middle"))
    else:
        out.append(f'<path stroke="{c["axis"]}" stroke-width="1" d="M{start - 0.5} {top}V{bottom}"/>')

    for i, (system, name) in enumerate(SYSTEMS):
        mid = top + ROW * i + ROW / 2
        ours = system == OURS
        fill = c["ours"] if ours else c["rest"]
        weight = 600 if ours else 400
        out.append(text(start - 8, mid + 4.5, name, c["ink"], 12.5, weight, "end"))
        v = data[system][key]
        if timing:
            px = at(v)
            out.append(f'<circle cx="{px:.1f}" cy="{mid:.1f}" r="6" fill="{fill}" stroke="{c["surface"]}" '
                       'stroke-width="2"/>')
            out.append(text(px + 10, mid + 4.5, duration(v), c["ink"], 12.5, weight))
        else:
            length = PLOT * v / 100
            out.append(bar(start, mid - BAR / 2, length, fill))
            out.append(text(start + length + 7, mid + 4.5, f"{comma(v, 1)} %", c["ink"], 12.5, weight))
    return out


def chart(data: dict, date: str, theme: str) -> str:
    c = THEMES[theme]
    count = f"{data[OURS]['count']:,}".replace(",", " ")
    gpu = sorted(d["gpu_ms"] for k, d in data.items() if k.startswith("runorm") and d["gpu_ms"])
    summary = "; ".join(f"{name}: значение {comma(data[k]['value'], 1)} %, форма {comma(data[k]['form'], 1)} %, "
                        f"предложения {comma(data[k]['sentences'], 1)} %, {duration(data[k]['ms'])}"
                        for k, name in SYSTEMS)
    out = [f'<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{HEIGHT}" viewBox="0 0 {WIDTH} {HEIGHT}" '
           'role="img" font-family="system-ui, -apple-system, \'Segoe UI\', Roboto, sans-serif">',
           "<title>NormNorm и другие нормализаторы на тесте Google</title>",
           f"<desc>{escape(summary)}</desc>",
           f'<rect width="{WIDTH}" height="{HEIGHT}" fill="{c["surface"]}"/>',
           text(16, 28, "NormNorm и другие нормализаторы на тесте Google", c["ink"], 18, 600),
           text(16, 49, f"Русская часть данных Sproat & Jaitly, {count} предложений. Замеры {date}, "
                        "сделаны автором NormNorm.", c["muted"], 12.5)]
    left, right = 16, WIDTH - 16 - PANEL
    out += panel(left, 86, "Числа: названо верное значение", "% числовых токенов, больше — лучше", "value", data, c)
    out += panel(right, 86, "Числа: теми же словами, что в эталоне", "% числовых токенов, больше — лучше", "form", data, c)
    out += panel(left, 308, "Предложения целиком, как в эталоне", "% предложений, больше — лучше", "sentences", data, c)
    out += panel(right, 308, "Время на предложение", "медиана, CPU, шкала логарифмическая, меньше — лучше", "ms", data, c)
    notes = ["NormNorm — ветка main, вызов из Rust; остальные вызывались из Python. "
             f"RUNorm на GPU: {gpu[0]:.0f}–{gpu[-1]:.0f} мс на предложение.",
             "rutextnorm настраивался на этом эталоне, NormNorm — нет. Эталон машинный и местами неверен."]
    out += [text(16, HEIGHT - 31 + 18 * i, line, c["muted"], 12) for i, line in enumerate(notes)]
    out.append("</svg>")
    return "\n".join(out) + "\n"


def main() -> None:
    a = argparse.ArgumentParser()
    a.add_argument("--work", required=True, help="folder with google_test.json and speed.json")
    a.add_argument("--out", required=True)
    a.add_argument("--date", default="", help="date of the run; by default the name of the --work folder")
    args = a.parse_args()
    work, out = Path(args.work), Path(args.out)
    data = measures(work)
    out.mkdir(parents=True, exist_ok=True)
    for theme in THEMES:
        path = out / f"benchmark-{theme}.svg"
        path.write_text(chart(data, args.date or work.resolve().name, theme), encoding="utf-8", newline="\n")
        print(path)


if __name__ == "__main__":
    main()
