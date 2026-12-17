"""Tests for deterministic release packaging (pure Python, no Rust binary needed)."""
import contextlib
import importlib.util
import io
import json
import sys
import tarfile
import tempfile
import unittest
import zipfile
from pathlib import Path

REPOSITORY = Path(__file__).resolve().parents[1]


def load_packager():
    path = REPOSITORY / "rust" / "scripts" / "package_release.py"
    spec = importlib.util.spec_from_file_location("organon_package_release", path)
    module = importlib.util.module_from_spec(spec)
    previous = sys.dont_write_bytecode
    sys.dont_write_bytecode = True
    try:
        spec.loader.exec_module(module)
    finally:
        sys.dont_write_bytecode = previous
    return module


PACKAGER = load_packager()
TARGETS = [
    "x86_64-unknown-linux-gnu",
    "x86_64-pc-windows-msvc",
    "aarch64-apple-darwin",
    "x86_64-apple-darwin",
]


def make_fixture(base):
    binary_name = "organon.exe" if sys.platform == "win32" else "organon"
    fixture = base / "build" / binary_name
    fixture.parent.mkdir(parents=True, exist_ok=True)
    fixture.write_bytes(b"fake organon binary payload " * 64)
    return fixture, REPOSITORY / "LICENSE"


class PackagingTests(unittest.TestCase):
    def test_target_naming(self):
        self.assertEqual(PACKAGER.archive_name_for_target(TARGETS[0]), "organon-x86_64-unknown-linux-gnu.tar.gz")
        self.assertEqual(PACKAGER.archive_name_for_target(TARGETS[1]), "organon-x86_64-pc-windows-msvc.zip")
        self.assertEqual(PACKAGER.binary_name_for_target(TARGETS[1]), "organon.exe")
        self.assertEqual(PACKAGER.binary_name_for_target(TARGETS[2]), "organon")
        self.assertEqual(PACKAGER.archive_format_for_target(TARGETS[3]), "tar.gz")

    def test_zip_is_deterministic_and_well_formed(self):
        with tempfile.TemporaryDirectory() as directory:
            base = Path(directory)
            binary, license_path = make_fixture(base)
            one = PACKAGER.build_package(binary, license_path, TARGETS[1], base / "out1", "0.1.0")
            two = PACKAGER.build_package(binary, license_path, TARGETS[1], base / "out2", "0.1.0")
            self.assertEqual(one["archive"], "organon-x86_64-pc-windows-msvc.zip")
            self.assertEqual(one["sha256"], two["sha256"])
            first_bytes = (base / "out1" / one["archive"]).read_bytes()
            second_bytes = (base / "out2" / two["archive"]).read_bytes()
            self.assertEqual(first_bytes, second_bytes, "identical inputs must give byte-identical zips")
            sidecar = (base / "out1" / (one["archive"] + ".sha256")).read_text(encoding="utf-8")
            self.assertEqual(sidecar, f"{one['sha256']}  {one['archive']}\n")

            with zipfile.ZipFile(io.BytesIO(first_bytes)) as archive:
                self.assertEqual(archive.comment, PACKAGER.ZIP_COMMENT)
                names = archive.namelist()
                self.assertEqual(names, sorted(names))
                self.assertEqual(
                    names, ["LICENSE", "ORGANON_PACKAGE.json", "README-BINARY.txt", "organon.exe"]
                )
                for info in archive.infolist():
                    self.assertEqual(info.date_time, (2020, 1, 1, 0, 0, 0))
                    self.assertEqual(info.create_system, 3)
                    expected_mode = 0o100755 if info.filename == "organon.exe" else 0o100644
                    self.assertEqual(info.external_attr >> 16, expected_mode)
                manifest = json.loads(archive.read("ORGANON_PACKAGE.json"))
                self.assertEqual(manifest["name"], "organon")
                self.assertEqual(manifest["version"], "0.1.0")
                self.assertEqual(manifest["target"], TARGETS[1])
                self.assertEqual(manifest["archive"], "zip")
                self.assertEqual(manifest["format"], 1)
                self.assertEqual(
                    sorted(manifest["files"]),
                    ["LICENSE", "README-BINARY.txt", "organon.exe"],
                )
                for name, digest in manifest["files"].items():
                    self.assertEqual(digest, PACKAGER.sha256_bytes(archive.read(name)))
                self.assertEqual(archive.read("LICENSE"), license_path.read_bytes())
                readme = archive.read("README-BINARY.txt").decode("utf-8")
                self.assertIn(f"target: {TARGETS[1]}", readme)
                self.assertIn("version: 0.1.0", readme)
                self.assertIn("organon mcp --root", readme)

    def test_tar_gz_is_deterministic_and_well_formed(self):
        with tempfile.TemporaryDirectory() as directory:
            base = Path(directory)
            binary, license_path = make_fixture(base)
            one = PACKAGER.build_package(binary, license_path, TARGETS[0], base / "out1", "0.1.0")
            two = PACKAGER.build_package(binary, license_path, TARGETS[0], base / "out2", "0.1.0")
            self.assertEqual(one["archive"], "organon-x86_64-unknown-linux-gnu.tar.gz")
            self.assertEqual(one["sha256"], two["sha256"])
            first_bytes = (base / "out1" / one["archive"]).read_bytes()
            second_bytes = (base / "out2" / two["archive"]).read_bytes()
            self.assertEqual(first_bytes, second_bytes, "identical inputs must give byte-identical tar.gz")
            # gzip header: magic + deflate method + flags + 4-byte mtime (zero).
            self.assertEqual(first_bytes[:2], b"\x1f\x8b")
            self.assertEqual(first_bytes[4:8], b"\x00\x00\x00\x00")

            with tarfile.open(fileobj=io.BytesIO(first_bytes), mode="r:gz") as archive:
                members = archive.getmembers()
                names = [member.name for member in members]
                self.assertEqual(names, sorted(names))
                self.assertEqual(
                    names, ["LICENSE", "ORGANON_PACKAGE.json", "README-BINARY.txt", "organon"]
                )
                for member in members:
                    self.assertTrue(member.isfile())
                    self.assertEqual(member.mtime, 1577836800)
                    self.assertEqual(member.uid, 0)
                    self.assertEqual(member.gid, 0)
                    self.assertEqual(member.uname, "")
                    self.assertEqual(member.gname, "")
                    expected_mode = 0o755 if member.name == "organon" else 0o644
                    self.assertEqual(member.mode, expected_mode)
                manifest = json.loads(archive.extractfile("ORGANON_PACKAGE.json").read())
                self.assertEqual(manifest["target"], TARGETS[0])
                self.assertEqual(manifest["archive"], "tar.gz")
                self.assertEqual(sorted(manifest["files"]), ["LICENSE", "README-BINARY.txt", "organon"])
                for name, digest in manifest["files"].items():
                    self.assertEqual(digest, PACKAGER.sha256_bytes(archive.extractfile(name).read()))
                self.assertEqual(archive.extractfile("LICENSE").read(), license_path.read_bytes())

    def test_unmanaged_destinations_are_never_overwritten(self):
        with tempfile.TemporaryDirectory() as directory:
            base = Path(directory)
            binary, license_path = make_fixture(base)
            out = base / "dist"
            out.mkdir()

            # Random junk at the tar.gz destination.
            linux_path = out / "organon-x86_64-unknown-linux-gnu.tar.gz"
            linux_path.write_bytes(b"precious user data, not an archive")
            with self.assertRaises(PACKAGER.UnmanagedArchiveError):
                PACKAGER.build_package(binary, license_path, TARGETS[0], out, "0.1.0")
            self.assertEqual(linux_path.read_bytes(), b"precious user data, not an archive")
            self.assertFalse((out / (linux_path.name + ".sha256")).exists())

            # A valid zip that Organon did not build (no comment, no manifest).
            windows_path = out / "organon-x86_64-pc-windows-msvc.zip"
            with zipfile.ZipFile(windows_path, "w") as archive:
                archive.writestr("notes.txt", "foreign zip")
            original_zip = windows_path.read_bytes()
            with self.assertRaises(PACKAGER.UnmanagedArchiveError):
                PACKAGER.build_package(binary, license_path, TARGETS[1], out, "0.1.0")
            self.assertEqual(windows_path.read_bytes(), original_zip)

            # A zip with the comment marker but without the manifest is still foreign.
            with zipfile.ZipFile(windows_path, "w") as archive:
                archive.comment = PACKAGER.ZIP_COMMENT
                archive.writestr("notes.txt", "comment only")
            self.assertFalse(PACKAGER.is_managed_archive(windows_path, "zip"))
            with self.assertRaises(PACKAGER.UnmanagedArchiveError):
                PACKAGER.build_package(binary, license_path, TARGETS[1], out, "0.1.0")
            windows_path.unlink()

            # Destinations written by build_package are managed and may be rebuilt.
            first = PACKAGER.build_package(binary, license_path, TARGETS[1], out, "0.1.0")
            self.assertTrue(PACKAGER.is_managed_archive(windows_path, "zip"))
            binary.write_bytes(b"rebuilt payload " * 80)
            second = PACKAGER.build_package(binary, license_path, TARGETS[1], out, "0.1.0")
            self.assertNotEqual(first["sha256"], second["sha256"])
            sidecar = (out / (windows_path.name + ".sha256")).read_text(encoding="utf-8")
            self.assertEqual(sidecar, f"{second['sha256']}  {windows_path.name}\n")

            # The tar.gz destination is still unmanaged: rebuilds must refuse.
            with self.assertRaises(PACKAGER.UnmanagedArchiveError):
                PACKAGER.build_package(binary, license_path, TARGETS[0], out, "0.1.0")
            leftovers = [path.name for path in out.iterdir() if path.name.endswith(".tmp")]
            self.assertEqual(leftovers, [])

    def test_checksums_verify_sidecars_and_are_sorted(self):
        with tempfile.TemporaryDirectory() as directory:
            base = Path(directory)
            binary, license_path = make_fixture(base)
            dist = base / "dist"
            results = [
                PACKAGER.build_package(binary, license_path, target, dist, "0.1.0") for target in TARGETS
            ]
            (dist / "notes.txt").write_text("release notes\n", encoding="utf-8")
            verified = PACKAGER.verify_release_dir(dist)
            self.assertEqual([name for name, _ in verified], sorted(item["archive"] for item in results))
            self.assertEqual(len(verified), 4)

            sums_path = PACKAGER.write_checksums(dist)
            self.assertEqual(sums_path.name, "SHA256SUMS.txt")
            lines = sums_path.read_text(encoding="utf-8").splitlines()
            self.assertEqual(len(lines), 4)
            self.assertEqual(
                lines,
                [f"{item['sha256']}  {item['archive']}" for item in sorted(results, key=lambda x: x["archive"])],
            )
            for line in lines:
                self.assertNotIn(".sha256", line)
                self.assertNotIn("notes.txt", line)

            # Tampering with an archive is detected.
            target_archive = dist / results[0]["archive"]
            original = target_archive.read_bytes()
            target_archive.write_bytes(original + b"tampered")
            with self.assertRaises(PACKAGER.PackagingError):
                PACKAGER.verify_release_dir(dist)
            target_archive.write_bytes(original)
            self.assertEqual(len(PACKAGER.verify_release_dir(dist)), 4)

            # Missing sidecar, orphan sidecar, and forged sidecar for a foreign file.
            sidecar = dist / (results[0]["archive"] + ".sha256")
            sidecar_text = sidecar.read_text(encoding="utf-8")
            sidecar.unlink()
            with self.assertRaises(PACKAGER.PackagingError):
                PACKAGER.verify_release_dir(dist)
            sidecar.write_text(sidecar_text, encoding="utf-8")

            orphan = dist / "organon-riscv64-unknown-linux-gnu.tar.gz.sha256"
            orphan.write_text("0" * 64 + "  organon-riscv64-unknown-linux-gnu.tar.gz\n", encoding="utf-8")
            with self.assertRaises(PACKAGER.PackagingError):
                PACKAGER.verify_release_dir(dist)
            orphan.unlink()

            foreign = dist / "organon-foreign-target.tar.gz"
            foreign.write_bytes(b"not an archive")
            foreign_sidecar = dist / (foreign.name + ".sha256")
            foreign_sidecar.write_text(
                f"{PACKAGER.sha256_bytes(b'not an archive')}  {foreign.name}\n", encoding="utf-8"
            )
            with self.assertRaises(PACKAGER.PackagingError):
                PACKAGER.verify_release_dir(dist)
            foreign.unlink()
            foreign_sidecar.unlink()
            self.assertEqual(len(PACKAGER.verify_release_dir(dist)), 4)

    def test_cli_entry_points(self):
        with tempfile.TemporaryDirectory() as directory:
            base = Path(directory)
            binary, license_path = make_fixture(base)
            dist = base / "dist"
            stdout, stderr = io.StringIO(), io.StringIO()
            with contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(stderr):
                code = PACKAGER.main(
                    [
                        "package",
                        "--target",
                        TARGETS[2],
                        "--binary",
                        str(binary),
                        "--license",
                        str(license_path),
                        "--output-dir",
                        str(dist),
                    ]
                )
            self.assertEqual(code, 0, stderr.getvalue())
            summary = json.loads(stdout.getvalue())
            self.assertEqual(summary["archive"], "organon-aarch64-apple-darwin.tar.gz")
            self.assertEqual(summary["version"], PACKAGER.default_version())
            self.assertTrue((dist / summary["archive"]).is_file())
            self.assertTrue((dist / (summary["archive"] + ".sha256")).is_file())

            stdout, stderr = io.StringIO(), io.StringIO()
            with contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(stderr):
                code = PACKAGER.main(["checksums", "--release-dir", str(dist)])
            self.assertEqual(code, 0, stderr.getvalue())
            self.assertIn("SHA256SUMS.txt", stdout.getvalue())
            self.assertTrue((dist / "SHA256SUMS.txt").is_file())

            # Missing binary: exit code 1 with a clear message, nothing on stdout.
            stdout, stderr = io.StringIO(), io.StringIO()
            with contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(stderr):
                code = PACKAGER.main(
                    [
                        "package",
                        "--target",
                        TARGETS[0],
                        "--binary",
                        str(base / "missing-binary"),
                        "--license",
                        str(license_path),
                        "--output-dir",
                        str(dist),
                    ]
                )
            self.assertEqual(code, 1)
            self.assertEqual(stdout.getvalue(), "")
            self.assertIn("binary not found", stderr.getvalue())
            self.assertEqual(PACKAGER.default_version(), "0.1.0")


if __name__ == "__main__":
    unittest.main()
