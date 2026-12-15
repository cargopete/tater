"""The exact command line for every language: one place, so no suite can quietly use kinder flags."""

import shutil
import sys
from dataclasses import dataclass
from pathlib import Path

from .host import ROOT, ask

LANGS = ("tato", "python", "typescript", "rust")
EXT = {"tato": "tato", "python": "py", "typescript": "ts", "rust": "rs"}
TITLE = {"tato": "tato", "python": "Python", "typescript": "TypeScript", "rust": "Rust"}

TSC_FLAGS = ["--strict", "--target", "es2024", "--lib", "es2024", "--module", "preserve"]
RUST_EDITION = ["--edition", "2024"]


class MissingTool(Exception):
    pass


@dataclass(frozen=True)
class Tools:
    tato: str
    python: str
    mypy: str
    ty: str
    node: str
    tsc: str
    rustc: str
    cargo: str

    @staticmethod
    def find(tato: str | None = None) -> Tools:
        bin_dir = Path(sys.executable).parent
        # TypeScript 7 ships a native compiler behind a small node launcher. Call the native one:
        # timing the launcher would charge TypeScript for a node start it does not need.
        tsc = sorted((ROOT / "node_modules" / "@typescript").glob("typescript-*/lib/tsc"))
        found = {
            "tato": tato or str(ROOT.parent / "target" / "release" / "tato"),
            "python": sys.executable,
            "mypy": str(bin_dir / "mypy"),
            "ty": str(bin_dir / "ty"),
            "node": shutil.which("node") or "node",
            "tsc": str(tsc[0]) if tsc else "tsc",
            "rustc": shutil.which("rustc") or "rustc",
            "cargo": shutil.which("cargo") or "cargo",
        }
        missing = [name for name, path in found.items() if not Path(path).exists()]
        if missing:
            raise MissingTool(f"not found: {', '.join(missing)}. Run bench/run.sh, which installs the pinned tools and builds tato.")
        return Tools(**found)

    def versions(self) -> dict[str, str | None]:
        lock = (ROOT / "programs" / "spawn" / "rust" / "Cargo.lock").read_text()
        tokio = lock.split('name = "tokio"\nversion = "', 1)[1].split('"', 1)[0]
        return {
            "python": ask(self.python, "--version"),
            "mypy": ask(self.mypy, "--version"),
            "ty": ask(self.ty, "--version"),
            "node": ask(self.node, "--version"),
            "tsc": ask(self.tsc, "--version"),
            "rustc": ask(self.rustc, "--version"),
            "tokio": tokio,
        }

    def check(self, lang: str, src: Path, out: Path, node_types: bool = False) -> list[str]:
        """Parse and type-check, nothing more. `out` is a scratch directory."""
        match lang:
            case "tato":
                return [self.tato, "check", str(src)]
            case "python":
                return [self.mypy, "--strict", "--cache-dir=/dev/null", str(src)]
            case "typescript":
                return [self.tsc, "--noEmit", *TSC_FLAGS, "--types", "node" if node_types else "", str(src)]
            case "rust":
                return [self.rustc, *RUST_EDITION, "--emit=metadata", "-o", str(out / f"{src.stem}.rmeta"), str(src)]
        raise ValueError(lang)

    def ty_check(self, src: Path) -> list[str]:
        return [self.ty, "check", "--python", str(Path(self.python).parent.parent), str(src)]

    def rust_build(self, src: Path, out: Path) -> list[str]:
        return [self.rustc, *RUST_EDITION, "-o", str(out / src.stem), str(src)]

    def run(self, lang: str, src: Path, out: Path) -> list[str]:
        """Source (or, for Rust, the binary `rust_build` left in `out`) to output."""
        match lang:
            case "tato":
                return [self.tato, "run", str(src)]
            case "python":
                return [self.python, str(src)]
            case "typescript":
                return [self.node, str(src)]
            case "rust":
                return [str(out / src.stem)]
        raise ValueError(lang)
