"""Run Rust tests with LLVM instrumentation and enforce production line coverage."""
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "target" / "coverage"
MINIMUM = {"time/arithmetic.rs": 99, "time/wide.rs": 99, "time/conversion.rs": 100}


def output(*args, **kwargs):
    return subprocess.check_output(args, cwd=ROOT, text=True, encoding="utf-8", **kwargs)


def collect():
    host = re.search(r"^host: (.+)$", output("rustc", "-vV"), re.M)[1]
    sysroot = Path(output("rustc", "--print", "sysroot").strip())
    tools = Path(os.environ.get("LLVM_BIN", sysroot / "lib/rustlib" / host / "bin"))
    cov = tools / "llvm-cov"
    prof = tools / "llvm-profdata"
    OUT.mkdir(parents=True, exist_ok=True)
    # Separate profiles per run so a deleted test cannot contribute old hits.
    with tempfile.TemporaryDirectory(dir=OUT) as tmp:
        env = dict(os.environ, CARGO_TARGET_DIR=str(OUT / "build"),
                   RUSTFLAGS="-C instrument-coverage",
                   LLVM_PROFILE_FILE=str(Path(tmp) / "%p-%m.profraw"))
        env.pop("CARGO_ENCODED_RUSTFLAGS", None)
        try:
            result = output("cargo", "test", "--locked", "--offline", "--tests",
                            "--message-format=json-render-diagnostics", env=env)
        except subprocess.CalledProcessError as error:
            print("\n".join(line for line in error.output.splitlines()
                            if not line.startswith("{")))
            raise
        objects = []
        for line in result.splitlines():
            if line.startswith("{"):
                item = json.loads(line)
                if item.get("executable") and item["profile"]["test"]:
                    objects.extend(["-object", item["executable"]])
        profiles = list(Path(tmp).glob("*.profraw"))
        if not objects or not profiles:
            raise RuntimeError("No instrumented tests or profiles")
        merged = OUT / "tests.profdata"
        output(prof, "merge", "-sparse", *profiles, "-o", merged)
        args = [*objects[1:], "-instr-profile", merged, ROOT / "src"]
        output(cov, "show", "-format=html", "-output-dir", OUT / "html", *args)
        return output(cov, "export", "-format=lcov", *args)


def test_lines(path):
    # rustfmt places the closing brace of a top-level test module at column zero.
    lines = path.read_text(encoding="utf-8").splitlines()
    excluded = set()
    for i, line in enumerate(lines):
        if line == "#[cfg(test)]" and re.fullmatch(r"mod \w+ \{", lines[i + 1]):
            end = lines.index("}", i + 2)
            excluded.update(range(i + 1, end + 2))
    return excluded


def check(lcov):
    rows = {}
    filtered = []
    for record in lcov.split("end_of_record"):
        lines = record.strip().splitlines()
        if not lines or not lines[0].startswith("SF:"):
            continue
        path = (ROOT / lines[0][3:]).resolve()
        if not path.is_relative_to(ROOT / "src"):
            continue
        excluded = test_lines(path)
        counts = {}
        for line in lines:
            if line.startswith("DA:"):
                number, hits, *_ = line[3:].split(",")
                if int(number) not in excluded:
                    counts[int(number)] = int(hits)
        if not counts:
            continue
        name = path.relative_to(ROOT / "src").as_posix()
        missed = [str(n) for n, hits in counts.items() if not hits]
        hit = len(counts) - len(missed)
        rows[name] = (hit, len(counts), ", ".join(missed))
        filtered.append("SF:src/" + name)
        filtered.extend(f"DA:{n},{hits}" for n, hits in counts.items())
        filtered.extend([f"LF:{len(counts)}", f"LH:{hit}", "end_of_record"])
    if not MINIMUM.keys() <= rows.keys():
        raise RuntimeError("Incomplete coverage data for core modules")
    rows["TOTAL"] = (sum(r[0] for r in rows.values()), sum(r[1] for r in rows.values()), "")
    report = []
    failed = []
    for name, (hit, total, misses) in rows.items():
        threshold = MINIMUM.get(name, 98 if name == "TOTAL" else 0)
        if hit * 100 < threshold * total:
            failed.append(f"{name} below {threshold}%")
        report.append(f"{name:24} {hit:4}/{total:<4} {100*hit/total:6.2f}%"
                      + (f"  missed lines {misses}" if misses else ""))
    print(*report, sep="\n")
    (OUT / "summary.txt").write_text("\n".join(report) + "\n", encoding="utf-8")
    (OUT / "production.lcov").write_text("\n".join(filtered) + "\n", encoding="utf-8")
    if failed:
        raise SystemExit(", ".join(failed))


if __name__ == "__main__":
    check(collect())
