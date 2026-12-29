"""Deterministic release packaging and checksum tooling for Organon binaries.

Subcommands
-----------
``package``
    Build ``organon-<target>.tar.gz`` (or ``.zip`` for Windows targets) plus a
    ``.sha256`` sidecar from a built binary, ``LICENSE`` and a generated
    ``README-BINARY.txt``.

``checksums``
    Verify every ``organon-*`` archive in a release directory against its
    ``.sha256`` sidecar and write a sorted ``SHA256SUMS.txt``.

Reproducibility and overwrite safety
------------------------------------
* Archive members are sorted by name with fixed timestamps, ownership and
  permission bits; ``ORGANON_PACKAGE.json`` records the SHA-256 of every
  packaged file.
* ``.tar.gz`` archives use ``gzip`` with ``filename=""`` and ``mtime=0``.
  ``.zip`` archives carry a fixed comment marker and fixed ``ZipInfo``
  metadata (deflate output is deterministic for a given zlib build).
* An existing archive at the destination is only replaced when it is a
  managed Organon package (zip comment marker plus ``ORGANON_PACKAGE.json``
  member, or ``ORGANON_PACKAGE.json`` member for tar.gz). Anything else raises
  :class:`UnmanagedArchiveError` and is left untouched.

Only the Python standard library is used.
"""

from __future__ import annotations

import argparse
import gzip
import hashlib
import io
import json
import os
import re
import sys
import tarfile
import zipfile
from pathlib import Path

ZIP_COMMENT = b"Organon release package v1"
MANIFEST_NAME = "ORGANON_PACKAGE.json"
README_NAME = "README-BINARY.txt"
FIXED_ZIP_TIME = (2020, 1, 1, 0, 0, 0)
FIXED_TAR_MTIME = 1577836800  # 2020-01-01T00:00:00Z
SUMS_NAME = "SHA256SUMS.txt"
CHUNK_SIZE = 1 << 20


class PackagingError(RuntimeError):
    """Base class for packaging and verification failures."""


class UnmanagedArchiveError(PackagingError):
    """Raised instead of overwriting an archive that Organon did not build."""


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with Path(path).open("rb") as handle:
        while True:
            chunk = handle.read(CHUNK_SIZE)
            if not chunk:
                break
            digest.update(chunk)
    return digest.hexdigest()


def archive_format_for_target(target: str) -> str:
    return "zip" if "windows" in target else "tar.gz"


def archive_name_for_target(target: str) -> str:
    return f"organon-{target}.{archive_format_for_target(target)}"


def binary_name_for_target(target: str) -> str:
    return "organon.exe" if "windows" in target else "organon"


def default_version() -> str:
    cargo_toml = Path(__file__).resolve().parents[1] / "Cargo.toml"
    text = cargo_toml.read_text(encoding="utf-8")
    match = re.search(r'^version\s*=\s*"([^"]+)"', text, re.MULTILINE)
    if not match:
        raise PackagingError(f"unable to read version from {cargo_toml.name}")
    return match.group(1)


def readme_text(version: str, target: str) -> str:
    return (
        "Organon native binary\n"
        f"version: {version}\n"
        f"target: {target}\n"
        "\n"
        "CLI examples:\n"
        "  organon --version\n"
        "  organon eval-stats reliability --n 10 --k 6 --c 1\n"
        "  organon two-by-two event-counts --total 100 --a 40 --b 30 --either 55\n"
        "  organon table-probe --left data.csv --left-key id --root .\n"
        "  organon skill-audit --dir <skill-dir> --root .\n"
        "  organon hub matrix --library ./skills --target-dirs ./target-skills\n"
        "  organon export --format plugin_zip --skills sample-alpha --out-dir ./exports\n"
        "  organon ui --library ./skills --workspace .\n"
        "  organon context-pack --files notes.md,code.py --budget-bytes 65536 --root .\n"
        "  organon handoff-create --goal \"...\" --artifact notes.md --root .\n"
        "  organon resume --handoff handoff.json --root .\n"
        "  organon --help\n"
        "\n"
        "MCP stdio server (newline-delimited JSON-RPC 2.0 on stdin/stdout):\n"
        "  organon mcp --root <project-dir>\n"
        "\n"
        "Every result is JSON sealed with a SHA-256 receipt. Verify this download\n"
        "against SHA256SUMS.txt from the same GitHub release before running it.\n"
        "Documentation: https://github.com/CaminoLSY/Organon-Agents/blob/main/docs/CLI.md\n"
        "License: MIT (see LICENSE in this package).\n"
    )


def manifest_bytes(version: str, target: str, archive_format: str, members: dict[str, bytes]) -> bytes:
    manifest = {
        "archive": archive_format,
        "files": {name: sha256_bytes(data) for name, data in sorted(members.items())},
        "format": 1,
        "name": "organon",
        "target": target,
        "version": version,
    }
    return (json.dumps(manifest, sort_keys=True, separators=(",", ":"), ensure_ascii=True) + "\n").encode(
        "utf-8"
    )


def is_managed_archive(path: Path, archive_format: str) -> bool:
    """True when *path* is an Organon-built archive that is safe to replace."""
    try:
        if archive_format == "zip":
            with zipfile.ZipFile(path) as archive:
                return archive.comment == ZIP_COMMENT and MANIFEST_NAME in archive.namelist()
        with tarfile.open(path, mode="r:gz") as archive:
            return MANIFEST_NAME in archive.getnames()
    except (OSError, tarfile.TarError, zipfile.BadZipFile):
        return False


def ensure_overwrite_allowed(path: Path, archive_format: str) -> None:
    if path.exists() and not is_managed_archive(path, archive_format):
        raise UnmanagedArchiveError(f"refusing to overwrite unmanaged archive: {path.name}")


def _write_zip(handle: io.BufferedWriter, members: list[tuple[str, bytes, bool]]) -> None:
    with zipfile.ZipFile(handle, mode="w", compression=zipfile.ZIP_DEFLATED) as archive:
        archive.comment = ZIP_COMMENT
        for name, data, executable in members:
            info = zipfile.ZipInfo(filename=name, date_time=FIXED_ZIP_TIME)
            info.compress_type = zipfile.ZIP_DEFLATED
            info.create_system = 3
            info.external_attr = (0o100755 if executable else 0o100644) << 16
            archive.writestr(info, data)


def _write_tar_gz(handle: io.BufferedWriter, members: list[tuple[str, bytes, bool]]) -> None:
    with (
        gzip.GzipFile(filename="", fileobj=handle, mode="wb", mtime=0, compresslevel=9) as compressed,
        tarfile.open(fileobj=compressed, mode="w", format=tarfile.USTAR_FORMAT) as archive,
    ):
        for name, data, executable in members:
            info = tarfile.TarInfo(name=name)
            info.size = len(data)
            info.mtime = FIXED_TAR_MTIME
            info.mode = 0o755 if executable else 0o644
            info.uid = 0
            info.gid = 0
            info.uname = ""
            info.gname = ""
            info.type = tarfile.REGTYPE
            archive.addfile(info, io.BytesIO(data))


def build_archive(members: dict[str, tuple[bytes, bool]], archive_path: Path, archive_format: str) -> str:
    """Write a deterministic archive atomically; return its SHA-256 hex digest.

    ``members`` maps member names to ``(bytes, executable)``. Existing files at
    ``archive_path`` are replaced only if they are managed Organon packages.
    """
    archive_path = Path(archive_path)
    if archive_format not in {"zip", "tar.gz"}:
        raise PackagingError(f"unsupported archive format: {archive_format}")
    ensure_overwrite_allowed(archive_path, archive_format)
    ordered = [(name, members[name][0], members[name][1]) for name in sorted(members)]
    archive_path.parent.mkdir(parents=True, exist_ok=True)
    temp_path = archive_path.with_name(f".{archive_path.name}.{os.getpid()}.tmp")
    try:
        with temp_path.open("wb") as handle:
            if archive_format == "zip":
                _write_zip(handle, ordered)
            else:
                _write_tar_gz(handle, ordered)
        digest = sha256_file(temp_path)
        os.replace(temp_path, archive_path)
    except BaseException:
        temp_path.unlink(missing_ok=True)
        raise
    return digest


def write_sidecar(archive_path: Path, digest: str) -> Path:
    sidecar = archive_path.with_name(archive_path.name + ".sha256")
    temp_path = sidecar.with_name(f".{sidecar.name}.{os.getpid()}.tmp")
    temp_path.write_text(f"{digest}  {archive_path.name}\n", encoding="utf-8", newline="\n")
    os.replace(temp_path, sidecar)
    return sidecar


def build_package(
    binary: Path,
    license_path: Path,
    target: str,
    output_dir: Path,
    version: str | None = None,
) -> dict[str, object]:
    """Package one built binary into a deterministic archive plus sidecar."""
    binary = Path(binary)
    license_path = Path(license_path)
    output_dir = Path(output_dir)
    version = version or default_version()
    if not binary.is_file():
        raise PackagingError(f"binary not found: {binary.name}")
    if not license_path.is_file():
        raise PackagingError(f"license not found: {license_path.name}")
    archive_format = archive_format_for_target(target)
    archive_path = output_dir / archive_name_for_target(target)

    files: dict[str, bytes] = {
        binary_name_for_target(target): binary.read_bytes(),
        "LICENSE": license_path.read_bytes(),
        README_NAME: readme_text(version, target).encode("utf-8"),
    }
    files[MANIFEST_NAME] = manifest_bytes(version, target, archive_format, files)
    members = {name: (data, name == binary_name_for_target(target)) for name, data in files.items()}
    digest = build_archive(members, archive_path, archive_format)
    sidecar = write_sidecar(archive_path, digest)
    return {
        "archive": archive_path.name,
        "sidecar": sidecar.name,
        "sha256": digest,
        "size_bytes": archive_path.stat().st_size,
        "target": target,
        "version": version,
    }


def _archive_format_from_name(name: str) -> str | None:
    if name.endswith(".tar.gz"):
        return "tar.gz"
    if name.endswith(".zip"):
        return "zip"
    return None


def verify_release_dir(release_dir: Path) -> list[tuple[str, str]]:
    """Verify every ``organon-*`` archive against its sidecar.

    Returns ``(filename, sha256)`` pairs sorted by filename.
    """
    release_dir = Path(release_dir)
    if not release_dir.is_dir():
        raise PackagingError(f"release directory not found: {release_dir.name}")
    names = sorted(entry.name for entry in release_dir.iterdir() if entry.is_file())
    archives = [name for name in names if name.startswith("organon-") and _archive_format_from_name(name)]
    sidecars = [name for name in names if name.startswith("organon-") and name.endswith(".sha256")]
    if not archives:
        raise PackagingError("no organon-* archives found in release directory")
    for sidecar in sidecars:
        archive_name = sidecar[: -len(".sha256")]
        if archive_name not in archives:
            raise PackagingError(f"orphan checksum sidecar without archive: {sidecar}")

    verified: list[tuple[str, str]] = []
    for name in archives:
        archive_path = release_dir / name
        archive_format = _archive_format_from_name(name)
        if archive_format is None:  # pragma: no cover - filtered above
            continue
        sidecar_path = release_dir / f"{name}.sha256"
        if not sidecar_path.is_file():
            raise PackagingError(f"missing checksum sidecar for {name}")
        tokens = sidecar_path.read_text(encoding="utf-8").split()
        if len(tokens) != 2 or tokens[1] != name or not re.fullmatch(r"[0-9a-f]{64}", tokens[0]):
            raise PackagingError(f"malformed checksum sidecar for {name}")
        actual = sha256_file(archive_path)
        if actual != tokens[0]:
            raise PackagingError(f"checksum mismatch for {name}")
        if not is_managed_archive(archive_path, archive_format):
            raise PackagingError(f"archive is not a managed Organon package: {name}")
        verified.append((name, actual))
    return sorted(verified)


def write_checksums(release_dir: Path) -> Path:
    """Verify all archives and write ``SHA256SUMS.txt`` (archives only, sorted)."""
    release_dir = Path(release_dir)
    entries = verify_release_dir(release_dir)
    target = release_dir / SUMS_NAME
    temp_path = target.with_name(f".{SUMS_NAME}.{os.getpid()}.tmp")
    temp_path.write_text(
        "".join(f"{digest}  {name}\n" for name, digest in entries), encoding="utf-8", newline="\n"
    )
    os.replace(temp_path, target)
    return target


def _build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest="command", required=True)

    package = sub.add_parser("package", help="Build a deterministic archive and .sha256 sidecar.")
    package.add_argument("--target", required=True, help="Rust target triple, e.g. x86_64-unknown-linux-gnu.")
    package.add_argument("--binary", required=True, type=Path, help="Path to the built organon binary.")
    package.add_argument("--license", required=True, type=Path, help="Path to the LICENSE file.")
    package.add_argument("--output-dir", required=True, type=Path, help="Directory for the archive and sidecar.")
    package.add_argument("--version", default=None, help="Version string (default: read rust/Cargo.toml).")

    checksums = sub.add_parser("checksums", help="Verify sidecars and write SHA256SUMS.txt.")
    checksums.add_argument("--release-dir", required=True, type=Path, help="Directory holding downloaded assets.")
    return parser


def main(argv: list[str] | None = None) -> int:
    args = _build_parser().parse_args(argv)
    try:
        if args.command == "package":
            result = build_package(args.binary, args.license, args.target, args.output_dir, args.version)
            print(json.dumps(result, sort_keys=True))
        else:
            target = write_checksums(args.release_dir)
            print(f"wrote {target.name}")
    except PackagingError as error:
        print(f"package_release: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
