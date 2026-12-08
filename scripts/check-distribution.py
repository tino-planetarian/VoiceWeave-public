"""Search what is distributed for this PC's user name and development folders.

    python scripts/check-distribution.py <file or folder> ... [--installer <setup.exe>]

Each file is searched as bytes for the user's profile folder (Users\\<name> and
Users/<name>), the full development folder path and its folder names, each in UTF-8 and
UTF-16LE; ASCII text matches in any case. An installer is first unpacked with 7-Zip, so the
files it installs are searched, not its compressed bytes. Prints the files found and exits
with 1, or prints how many files were clean. Review 2026-12, N-08/G-12: the earlier check
searched only voiceweave.exe, in one encoding, and missed slash-separated paths.
"""
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SEVEN_ZIP = Path(os.environ.get("ProgramFiles", r"C:\Program Files")) / "7-Zip" / "7z.exe"


def needles() -> list[tuple[str, str]]:
    """(label, text) pairs; the text itself is never printed."""
    found = []
    # The profile folder's name can differ from the user name (renamed accounts, names
    # shortened by Windows); build-installer.ps1 replaces the profile path (review
    # 2026-12-09, A2-07/C2-08).
    profile = os.environ.get("USERPROFILE", "")
    names = {os.environ.get("USERNAME", ""), Path(profile).name if profile else ""} - {""}
    for name in sorted(names):
        for separator in ("\\", "/"):
            found.append(("the Windows user name", f"Users{separator}{name}"))
    if profile:
        for path in {profile, Path(profile).as_posix()}:
            found.append(("the user profile folder", path))
    for path in {str(ROOT), ROOT.as_posix()}:
        found.append(("the development folder", path))
    # Folder names that are not ordinary words (non-ASCII names, like a Japanese one).
    for part in (ROOT.name, ROOT.parent.name):
        if not part.isascii():
            found.append(("a development folder name", part))
    return found


def patterns() -> list[tuple[str, re.Pattern]]:
    compiled = []
    for label, text in needles():
        for encoding in ("utf-8", "utf-16-le"):
            raw = re.escape(text.encode(encoding))
            compiled.append((label, re.compile(raw, re.IGNORECASE if text.isascii() else 0)))
    return compiled


def files_in(paths: list[Path]) -> list[Path]:
    found = []
    for path in paths:
        if path.is_dir():
            found.extend(file for file in path.rglob("*") if file.is_file())
        elif path.is_file():
            found.append(path)
        else:
            sys.exit(f"Not found: {path}")
    return found


def search(files: list[Path], base: Path | None = None) -> list[str]:
    compiled = patterns()
    problems = []
    for file in files:
        data = file.read_bytes()
        labels = sorted({label for label, pattern in compiled if pattern.search(data)})
        if labels:
            shown = file.relative_to(base) if base else file
            problems.append(f"{shown}: {', '.join(labels)}")
    return problems


def main() -> None:
    args = sys.argv[1:]
    installer = None
    if "--installer" in args:
        at = args.index("--installer")
        if at + 1 >= len(args):
            sys.exit(__doc__)
        installer = Path(args[at + 1])
        del args[at : at + 2]
    if not args and not installer:
        sys.exit(__doc__)
    files = files_in([Path(arg) for arg in args])
    problems = search(files)
    count = len(files)
    if installer:
        if not SEVEN_ZIP.is_file():
            sys.exit("7-Zip is needed to unpack the installer (C:\\Program Files\\7-Zip\\7z.exe).")
        with tempfile.TemporaryDirectory(prefix="voiceweave-dist-") as unpacked:
            subprocess.run(
                [str(SEVEN_ZIP), "x", "-y", f"-o{unpacked}", str(installer)],
                check=True,
                stdout=subprocess.DEVNULL,
            )
            inside = files_in([Path(unpacked)])
            if not inside:
                sys.exit("The installer unpacked to nothing; it cannot be checked.")
            problems += [f"(installer) {line}" for line in search(inside, Path(unpacked))]
            count += len(inside)
    if problems:
        print("\n".join(problems))
        sys.exit("Found in what would be distributed. Do not publish it.")
    print(
        f"{count} files checked (UTF-8 and UTF-16LE text, installer unpacked one level): "
        "no user name, profile folder or development folder found."
    )


if __name__ == "__main__":
    main()
