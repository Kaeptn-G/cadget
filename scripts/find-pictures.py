#!/usr/bin/env python3
"""Makes the moving pictures of the search for a command, docs/site/assets/find-*.webp.

usage: scripts/find-pictures.py part.cadget

The app takes every frame itself (see crates/cadget-app/src/devshot.rs), so its window opens and
closes many times. Needs a release build of the app and Pillow.
"""
import os
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
APP = ROOT / "target/release/cadget"
QUERIES = {"en": "round off", "de": "verrunden"}
# The toolbar with the search below it, in a window of 1280 x 800.
WINDOW = (1280, 800)
CROP = (310, 0, 1090, 480)


def shoot(part, folder, language, theme, number, query):
    """The window with `query` typed into the search; None: before it is opened."""
    path = folder / f"{language}-{theme}-{number}.png"
    env = {**os.environ, "XDG_CONFIG_HOME": str(folder / "config")}
    env.update(CADGET_LANGUAGE=language, CADGET_THEME=theme, CADGET_SCREENSHOT=str(path))
    env.pop("CADGET_FIND", None)
    if query is not None:
        env["CADGET_FIND"] = query
    command = [APP, "--no-mcp", part]
    subprocess.run(command, env=env, check=True, timeout=60, stderr=subprocess.DEVNULL)
    image = Image.open(path).convert("RGB")
    if image.size != WINDOW:
        sys.exit(f"the window is {image.size}, not {WINDOW}")
    return image.crop(CROP)


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    part = Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory() as temporary, ThreadPoolExecutor(4) as pool:
        folder = Path(temporary)
        jobs = {}
        for language, query in QUERIES.items():
            typed = [query[:n] for n in range(len(query) + 1)]
            steps = [None, *typed, query + "\n"]
            times = [1200, 900, *[170] * (len(query) - 1), 1800, 2800]
            for theme in ("light", "dark"):
                frames = [
                    pool.submit(shoot, part, folder, language, theme, i, step)
                    for i, step in enumerate(steps)
                ]
                jobs[f"find-{language}-{theme}"] = (frames, times)
        for name, (frames, times) in jobs.items():
            frames = [f.result() for f in frames]
            out = ROOT / "docs/site/assets"
            frames[0].save(out / f"{name}.webp", save_all=True, append_images=frames[1:],
                           duration=times, loop=0, quality=85, method=6)
            # For who wants nothing to move: all typed, with what it finds.
            frames[-2].save(out / f"{name}-still.webp", quality=85, method=6)


main()
