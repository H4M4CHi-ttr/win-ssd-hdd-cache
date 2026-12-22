"""Closed baseline for the two isolated suites. Run from this directory."""
from collections import Counter
import json
from pathlib import Path
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parent
PIPES = """order197 attribution198 issue199 binding200 elimination201 fixture202
siblings203 read205 reference206 order207 population208 population209 window210
boundary211 epoch212 layout213 pattern214 lifetime215 owner216""".split()


def check(ok, detail):
    if not ok:
        raise ValueError(detail)


def run(*args):
    p = subprocess.run(args, cwd=ROOT, stdout=subprocess.PIPE, encoding="utf-8")
    if p.returncode:
        print(p.stdout)
        raise SystemExit(p.returncode)
    return p.stdout


def suite(name, output):
    required = (ROOT / (name+".required")).read_text().splitlines()
    check(len(required) == {"stop":98, "flush_boundary":251}[name]
          and len(set(required)) == len(required), "baseline changed")
    passed = re.findall(r"^test (\S+) \.\.\. ok$", output, re.M)
    summary = re.findall(r"^test result: ok\. (\d+) passed; 0 failed; 0 ignored; 0 measured; 0 filtered out;", output, re.M)
    check(summary == [str(len(passed))] and len(set(passed)) == len(passed),
          name+" empty, filtered, ignored or duplicated")
    missing = set(required)-set(passed)
    check(not missing, sorted(missing))
    print(name, len(passed), "passed")


def pipes(output):
    got = re.findall(r"^(\w+) OK(?: \([1-9]\d*\))?$", output, re.M)
    check(Counter(got)==Counter(PIPES), "missing or duplicate PowerShell suite")
    print(len(got), "PowerShell suites")


def lint(output):
    warnings = Counter()
    targets = set()
    finished = False
    for line in output.splitlines():
        check(not finished, "trailing lint records")
        row = json.loads(line)
        if row["reason"]=="compiler-artifact" and "test" in row["target"]["kind"]:
            targets.add(row["target"]["name"])
        if row["reason"]=="build-finished":
            finished = row["success"] is True
        if row["reason"]=="compiler-message" and row["message"]["level"]=="warning":
            print(row["message"]["rendered"])
            warnings[(row["message"]["code"] or {}).get("code")] += 1
    check(finished and {"stop","flush_boundary"} <= targets, "incomplete clippy")
    check(warnings <= Counter({"clippy::too_many_arguments":18, "dead_code":4}), warnings)
    print("diagnostics", warnings)


def main():
    check(run("rustc","-V").startswith("rustc 1.99.1 "), "unexpected compiler")
    run(sys.executable,"-I","-B","prepare.py")
    run("cargo","fmt","--all","--","--check")
    lint(run("cargo","clippy","--locked","--offline","--all-targets","--message-format=json"))
    for name in ("flush_boundary","stop"):
        suite(name,run("cargo","test","--locked","--offline","--test",name,
                       "--","--format","pretty","--color","never"))
    pipes(run("pwsh","-NoProfile","-NonInteractive","-File","./check-pipe.ps1"))


if __name__=="__main__":
    main()
