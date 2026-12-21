"""Generate public synthetic test inputs from the base PR's schedule function."""
from pathlib import Path
import runpy


def main():
    root = Path(__file__).resolve().parent
    definitions = runpy.run_path(str(root.parent / "d01-ntfs-veto" / "check_source_owner.py"))
    # Only call the expected-value function. Never call the Win32 build/runner.
    expected = definitions["expected"]
    output = root / "target" / "public-inputs"
    output.mkdir(parents=True, exist_ok=True)
    for name, cases in (("source_owner", definitions["CASES"]), ("late_source", ["late-cancel"])):
        text = "".join(expected(case) for case in cases)
        (output / (name + ".txt")).write_bytes(text.encode("ascii"))


if __name__ == "__main__":
    main()
