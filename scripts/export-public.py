"""Write what goes into the public repository (VoiceWeave-public) into its working folder.

    python scripts/export-public.py <public repository folder> [--accept-new] [--public-merged]

Only allowed paths are published (an allow list, not a block list), and only as committed
here (HEAD), never uncommitted edits. The files in public/ replace their counterparts
(README, AGENTS.md, CLAUDE.md, LICENSE); the user manual (manual/) goes to docs/, which
GitHub Pages serves.

Safety (review 2026-12, N-02/N-05/G-13):
- The destination must be the public repository's own folder: a Git repository whose
  remote is VoiceWeave-public, outside this repository and not containing it.
- It must have no uncommitted changes. Public commits since the last release export
  (direct edits there) stop the export until they are brought in here; then pass
  --public-merged.
- Files never published before are listed and stop the export; check them, then pass
  --accept-new.
- Everything is first written to a temporary folder and searched for personal details
  and keys; only a clean result replaces the destination's files. Only files tracked by
  the destination's Git are removed there; its .git folder is kept.
"""
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PUBLIC_REMOTE = "VoiceWeave-public"
ALLOWED_FILES = {
    ".gitignore",
    # Where `cargo test` writes the diagnostics' TypeScript types (src/shared/bindings).
    ".cargo/config.toml",
    "index.html",
    "package.json",
    "package-lock.json",
    "tsconfig.json",
    "tsconfig.node.json",
    "vite.config.ts",
    "docs/THIRD_PARTY_LICENSES.md",
    "docs/MAC_PORTING.md",
}
ALLOWED_DIRS = ("src/", "src-tauri/", "worker/", "manual/", "scripts/")
# Inside the allowed folders, but private.
EXCLUDED_FILES = {
    # Field-specific evaluation data and the scripts that read it.
    "scripts/eval/astro_eval_ja.tsv",
    "scripts/eval/eval-echo.py",
    "scripts/eval/eval-terms.py",
    "scripts/eval/eval-worker-stream.py",
    "scripts/eval/eval-worker-topics.py",
}
# Release exports are committed with a message starting like this in the public repository.
EXPORT_COMMIT = "VoiceWeave "


def published(path: str) -> bool:
    if path in EXCLUDED_FILES:
        return False
    return path in ALLOWED_FILES or path.startswith(ALLOWED_DIRS)


def target_name(path: str) -> str:
    if path.startswith("manual/"):
        return "docs/" + path[len("manual/"):]
    if path.startswith("public/"):
        return path[len("public/"):]
    return path


def git(folder: Path, *args: str) -> bytes:
    return subprocess.run(
        ["git", *args], cwd=folder, capture_output=True, check=True
    ).stdout


def git_lines(folder: Path, *args: str) -> list[str]:
    return [line for line in git(folder, *args).decode("utf-8").split("\0") if line]


def check_destination(destination: Path) -> None:
    if destination == ROOT or ROOT in destination.parents or destination in ROOT.parents:
        sys.exit("The destination must be outside this repository and must not contain it.")
    if destination.parent == destination:
        sys.exit("The destination must not be a drive root.")
    if not (destination / ".git").is_dir():
        sys.exit("The destination must be the public repository's folder (no .git found).")
    # The repository name exactly, not a part of a longer one (review 2026-12-09, C2-08).
    urls = [
        line.split()[1]
        for line in git(destination, "remote", "-v").decode("utf-8").splitlines()
        if len(line.split()) >= 2
    ]
    exact = re.compile(r"[:/][^/\s]+/" + re.escape(PUBLIC_REMOTE) + r"(?:\.git)?/?$", re.IGNORECASE)
    if not urls or not all(exact.search(url) for url in urls):
        sys.exit(f"The destination's remotes are not all {PUBLIC_REMOTE}.")
    if git(destination, "status", "--porcelain").strip():
        sys.exit("The public repository has uncommitted changes. Bring them in here first.")


def public_only_commits(destination: Path) -> list[str]:
    """Public commits after the last release export: direct edits made there."""
    log = git(destination, "log", "--format=%h %s").decode("utf-8").splitlines()
    since = []
    for line in log:
        if line.split(" ", 1)[1].startswith(EXPORT_COMMIT):
            break
        since.append(line)
    return since


def personal_emails() -> list[str]:
    """The author's own addresses, read from Git here (never written in this script)."""
    emails = set()
    for scope in ([], ["--global"]):
        try:
            value = git(ROOT, "config", *scope, "user.email").decode("utf-8").strip()
        except subprocess.CalledProcessError:
            continue
        if value and "noreply" not in value:
            emails.add(value)
    return sorted(emails)


def forbidden_patterns() -> list[tuple[str, re.Pattern]]:
    patterns = [
        ("an API key", re.compile(rb"\b(?:gsk_[A-Za-z0-9]{20,}|sk-(?:ant-|proj-)?[A-Za-z0-9_-]{20,})")),
    ]
    for email in personal_emails():
        patterns.append(("the author's email address", re.compile(re.escape(email.encode("utf-8")), re.IGNORECASE)))
    for folder in (str(ROOT), ROOT.as_posix(), ROOT.parent.name):
        patterns.append(("a development folder", re.compile(re.escape(folder.encode("utf-8")), re.IGNORECASE)))
    profile = os.environ.get("USERPROFILE", "")
    names = {os.environ.get("USERNAME", ""), Path(profile).name if profile else ""}
    for name in sorted(name for name in names if len(name) >= 3):
        for separator in (rb"\\", rb"/"):
            patterns.append((
                "the Windows user name",
                re.compile(rb"Users" + separator + re.escape(name.encode("utf-8")) + rb"\b", re.IGNORECASE),
            ))
    return patterns


def scan(folder: Path) -> list[str]:
    found = []
    patterns = forbidden_patterns()
    for file in folder.rglob("*"):
        if not file.is_file() or file.suffix.lower() in {".png", ".jpg", ".ico", ".icns", ".webp"}:
            continue
        data = file.read_bytes()
        for label, pattern in patterns:
            if pattern.search(data):
                found.append(f"{file.relative_to(folder).as_posix()}: {label}")
    return found


def main() -> None:
    args = [arg for arg in sys.argv[1:] if not arg.startswith("--")]
    flags = {arg for arg in sys.argv[1:] if arg.startswith("--")}
    if len(args) != 1 or not flags <= {"--accept-new", "--public-merged"}:
        sys.exit(__doc__)
    destination = Path(args[0]).resolve()
    check_destination(destination)

    direct = public_only_commits(destination)
    if direct and "--public-merged" not in flags:
        print("Public commits after the last release export (edits made there directly):")
        print("\n".join("  " + line for line in direct))
        sys.exit("Bring them in here first, then run again with --public-merged.")

    # One commit for the whole export, even if HEAD moves while it runs (C2-08).
    head = git(ROOT, "rev-parse", "HEAD").decode("utf-8").strip()
    tracked = git_lines(ROOT, "ls-tree", "-r", "--name-only", "-z", head)
    chosen = {target_name(path): path for path in tracked if published(path)}
    chosen.update({target_name(path): path for path in tracked if path.startswith("public/")})
    before = set(git_lines(destination, "ls-files", "-z"))
    new = sorted(set(chosen) - before)
    if new and "--accept-new" not in flags:
        print("Files never published before:")
        print("\n".join("  " + name for name in new))
        sys.exit("Check them, then run again with --accept-new.")

    with tempfile.TemporaryDirectory(prefix="voiceweave-public-") as staging:
        staging = Path(staging)
        for name, path in chosen.items():
            target = staging / name
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(git(ROOT, "show", f"{head}:{path}"))
        problems = scan(staging)
        if problems:
            print("\n".join("  " + problem for problem in problems))
            sys.exit("Personal details or keys found. Nothing was changed in the destination.")
        for name in before - set(chosen):
            stale = destination / name
            if stale.is_file():
                stale.unlink()
        for name in chosen:
            target = destination / name
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(staging / name, target)
    print(f"{len(chosen)} files of {head[:7]} written to {destination} ({len(new)} new).")


if __name__ == "__main__":
    main()
