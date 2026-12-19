#!/usr/bin/env python3
"""Runs the benchmarks several times and compares them with a saved baseline.

    scripts/bench.py                         run, and compare with target/bench/baseline.json
    scripts/bench.py --save                  run, and make this the baseline
    scripts/bench.py --filter webp --runs 5  only some of them, more often

It first makes the images in target/bench/corpus that are missing, from a real 12 MP phone
photo (a test fixture); that needs ffmpeg with libaom and libwebp. Their hashes are kept with
the baseline, so results for other files are never compared.

Every run is a process of its own, so the spread includes what differs between runs. A change
counts only when the median moved by more than three standard deviations of the run medians
and by at least 3 %. Peak memory (Linux only) is that of the `decode_once` example, less that
of only reading the file.
"""

import argparse
import hashlib
import json
import os
import pathlib
import platform
import shutil
import statistics
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[1]
TARGET = pathlib.Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
BENCH = ROOT / "target/bench"
CORPUS = BENCH / "corpus"
PHOTO = ROOT / "crates/formats/tests/fixtures/downloaded/classic-car.heic"

PAN = "loop=59:1,crop=1500:1500:'n*8':'n*12'"
AV1 = "-c:v libaom-av1 -still-picture 1 -crf 24 -cpu-used 6"
# File name: ffmpeg arguments.
MADE = {
    "photo-lossy.webp": "-pix_fmt yuv420p -c:v libwebp -quality 85",
    "photo-lossless.webp": "-pix_fmt bgra -c:v libwebp -lossless 1 -compression_level 4",
    "photo-8bit.avif": f"-pix_fmt yuv420p {AV1}",
    "photo-10bit-tiled.avif": f"-pix_fmt yuv420p10le {AV1} -tiles 4x4",
    "anim-1080.webp": f"-vf {PAN},scale=1080:1080 -c:v libwebp_anim -quality 75 -loop 0 -r 25",
    "anim-800.gif": f"-vf {PAN},scale=800:800,split[a][b];[a]palettegen[p];[b][p]paletteuse -r 25",
}
STILLS = ["photo.heic", *(name for name in MADE if name.startswith("photo"))]


def run(*command, **options):
    return subprocess.run(command, cwd=ROOT, check=True, text=True, **options)


def decode_once():
    run("cargo", "build", "--quiet", "--release", "-p", "lightimage-formats", "--examples")
    return TARGET / "release/examples/decode_once"


def make_corpus():
    """Makes the missing images, and returns the hash of each."""
    CORPUS.mkdir(parents=True, exist_ok=True)
    missing = [name for name in MADE if not (CORPUS / name).exists()]
    if not (CORPUS / "photo.heic").exists():
        run("bash", "scripts/fetch-fixtures.sh")
        shutil.copy(PHOTO, CORPUS / "photo.heic")
    if missing:
        raw = BENCH / "photo.bgra"
        size = run(decode_once(), PHOTO, "full", raw, stdout=subprocess.PIPE).stdout.split()[0]
        source = ["-f", "rawvideo", "-pix_fmt", "bgra", "-s", size, "-i", raw]
        for name in missing:
            part = BENCH / name
            run("ffmpeg", "-v", "error", "-y", *source, "-bitexact", *MADE[name].split(), part)
            part.rename(CORPUS / name)
        raw.unlink()
    files = ["photo.heic", *MADE]
    return {f: hashlib.sha256((CORPUS / f).read_bytes()).hexdigest()[:16] for f in files}


def summary(runs):
    """Statistics of several runs, each a list of samples."""
    samples = sorted(sample for samples in runs for sample in samples)
    return {
        "median": statistics.median(samples),
        "p95": samples[min(len(samples) * 95 // 100, len(samples) - 1)],
        "stdev": statistics.pstdev(samples),
        "run_stdev": statistics.pstdev(statistics.median(samples) for samples in runs),
    }


def times(count, pattern):
    """Milliseconds per iteration of every criterion benchmark."""
    results = {}
    for number in range(count):
        print(f"run {number + 1} of {count}", file=sys.stderr)
        shutil.rmtree(TARGET / "criterion", ignore_errors=True)
        benches = ["-p", "lightimage-core", "--bench", "folder"]
        benches += ["-p", "lightimage-formats", "--bench", "decode"]
        flags = ["--noplot", "--quiet", pattern]
        run("cargo", "bench", "--quiet", *benches, "--", *flags, stdout=subprocess.DEVNULL)
        for file in TARGET.glob("criterion/**/new/sample.json"):
            name = json.loads((file.parent / "benchmark.json").read_text())["full_id"]
            sample = json.loads(file.read_text())
            each = [t / n / 1e6 for t, n in zip(sample["times"], sample["iters"])]
            results.setdefault(f"{name} ms", []).append(each)
    return results


def peak_memory(count, pattern):
    """The most memory one decode takes, in MB."""
    tool = decode_once()

    def peak(name, size):
        done = run(tool, CORPUS / name, size, stdout=subprocess.PIPE)
        return int(done.stdout.split()[1])

    return {
        f"{name}/peak-{size} MB": [[peak(name, size) - peak(name, "none")] for _ in range(count)]
        for name in STILLS
        if pattern in name
        for size in ["2560x1360", "full"]
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--runs", type=int, default=3, help="processes per benchmark")
    parser.add_argument("--filter", default="", help="only benchmarks whose name contains this")
    parser.add_argument("--save", action="store_true", help="make this the baseline")
    args = parser.parse_args()

    corpus = make_corpus()
    results = times(args.runs, args.filter)
    if sys.platform == "linux":
        results |= peak_memory(args.runs, args.filter)
    results = {name: summary(runs) for name, runs in sorted(results.items())}

    file = BENCH / "baseline.json"
    saved = json.loads(file.read_text()) if file.exists() else {"results": {}, "corpus": corpus}
    before = saved["results"] if saved["corpus"] == corpus else {}
    print(f"{'':46} {'median':>9} {'p95':>9} {'stdev':>8} {'before':>9}")
    for name, now in results.items():
        line = f"{name:46} {now['median']:9.3f} {now['p95']:9.3f} {now['stdev']:8.3f}"
        if old := before.get(name):
            change = now["median"] - old["median"]
            noise = max(3 * now["run_stdev"], 3 * old["run_stdev"], 0.03 * old["median"])
            verdict = "same" if abs(change) <= noise else "better" if change < 0 else "WORSE"
            percent = 100 * change / old["median"] if old["median"] else 0
            line += f" {old['median']:9.3f} {percent:+6.1f} % {verdict}"
        print(line)
    if args.save:
        machine = {"system": platform.platform(), "threads": os.cpu_count()}
        saved = {"machine": machine, "corpus": corpus, "results": results}
        file.write_text(json.dumps(saved, indent=1) + "\n")


if __name__ == "__main__":
    main()
