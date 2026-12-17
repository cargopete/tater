"""Measure reference source bytes and non-blank lines, without normalising files."""

from pathlib import Path

ROOT = Path(__file__).resolve().parents[1] / "authoring" / "tasks"


def sizes(root: Path = ROOT) -> dict[str, tuple[int, int]]:
    result = {}
    for language, extension in (("tato", "tato"), ("Python", "py"), ("TypeScript", "ts"), ("Rust", "rs")):
        sources = list(root.glob(f"*/solution.{extension}"))
        if not sources:
            raise ValueError(f"no {language} reference solutions")
        result[language] = (
            sum(len(path.read_bytes()) for path in sources),
            sum(sum(bool(line.strip()) for line in path.read_text().splitlines()) for path in sources),
        )
    return result


if __name__ == "__main__":
    totals = sizes()
    print("language\tbytes\tnon-blank lines")
    for language, (byte_count, lines) in totals.items():
        print(f"{language}\t{byte_count}\t{lines}")
    ratio = totals["tato"][0] / totals["Python"][0]
    print(f"tato/Python bytes: {ratio:.3f}")
