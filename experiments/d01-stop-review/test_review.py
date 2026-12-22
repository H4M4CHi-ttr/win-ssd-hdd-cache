"""Negative controls for the CI parser. Uses no captures or cargo subprocesses."""
import json
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
from check_review import PIPES, ROOT, lint, pipes, suite


def reject(fn, *args):
    try:
        fn(*args)
    except ValueError:
        return
    raise AssertionError("CI accepted incomplete result")


def main():
    for name in ["flush_boundary", "stop"]:
        tests = (ROOT/(name+".required")).read_text().splitlines()
        good = "".join(f"test {t} ... ok\n" for t in tests)
        good += f"test result: ok. {len(tests)} passed; 0 failed; 0 ignored; 0 measured; 0 filtered out;\n"
        suite(name, good)
        reject(suite, name, good.replace(tests[0], "substitute"))
        reject(suite, name, good.replace("0 ignored", "1 ignored"))
        reject(suite, name, "")
    outputs = [f"{p} OK" for p in PIPES]
    pipes("\n".join(outputs))
    reject(pipes, "\n".join(outputs[:-1]))
    reject(pipes, "\n".join(outputs[:-1]+[outputs[0]]))
    def warning(code):
        msg = dict(level="warning", code=dict(code=code), rendered="")
        return json.dumps(dict(reason="compiler-message", message=msg))+"\n"
    complete = "".join(json.dumps(dict(reason="compiler-artifact", target=dict(
        kind=["test"], name=n)))+"\n" for n in ("stop","flush_boundary"))
    complete += json.dumps(dict(reason="build-finished", success=True))
    lint(complete)
    reject(lint, warning("dead_code")*5+complete)
    reject(lint, warning("clippy::too_many_arguments")*19+complete)
    reject(lint, warning("new_class")+complete)
    reject(lint, "")
    print("12 CI fault controls held")


if __name__=="__main__":
    main()
