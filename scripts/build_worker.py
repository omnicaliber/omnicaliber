"""Build the worker from its public Python sources and workspace metadata."""

import argparse
import re
import shutil
import subprocess
import tarfile
import tempfile
import tomllib
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
DIST = ROOT / "dist/worker"


def python_version(version: str, tag: str | None = None) -> str:
    if tag is not None and tag != f"v{version}":
        raise ValueError(f"release tag {tag} differs from workspace {version}")
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+(-rc\.[0-9]+)?", version):
        raise ValueError(f"unsupported release version {version}")
    return version.replace("-rc.", "rc")


def build(tag: str | None) -> None:
    workspace = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]
    version = python_version(workspace["package"]["version"], tag)
    native = tomllib.loads((ROOT / "pyproject.toml").read_text())["project"]
    # Stage only the files that can ship. The sdist must rebuild without Cargo.
    with tempfile.TemporaryDirectory() as directory:
        stage = Path(directory)
        shutil.copytree(
            ROOT / "python/omnicaliber_worker",
            stage / "src/omnicaliber_worker",
            ignore=shutil.ignore_patterns("__pycache__", "*.pyc"),
        )
        (stage / "src/omnicaliber_worker/VERSION").write_text(version, encoding="ascii")
        shutil.copyfile(ROOT / "python/README.worker.md", stage / "README.md")
        for name in ("LICENSE", "NOTICE"):
            shutil.copyfile(ROOT / name, stage / name)
        (stage / "pyproject.toml").write_text(f"""\
[build-system]
requires = ["uv_build==0.13.0"]
build-backend = "uv_build"

[project]
name = "omnicaliber-worker"
version = "{version}"
description = "Write Python rules for the OmniCaliber CLI"
readme = "README.md"
requires-python = "{native["requires-python"]}"
license = "Apache-2.0"
license-files = ["LICENSE", "NOTICE"]

[project.optional-dependencies]
msgpack = ["msgpack>=1.2"]

[project.urls]
Homepage = "https://www.omnicaliber.com/"
Documentation = "https://www.omnicaliber.com/how-to/python-rule/"
Repository = "https://github.com/omnicaliber/omnicaliber"
""")
        subprocess.run(  # noqa: S603
            ["uv", "build", "--clear", "--out-dir", str(DIST)],  # noqa: S607
            cwd=stage,
            check=True,
            timeout=180,
        )
    stem = f"omnicaliber_worker-{version}"
    with (
        zipfile.ZipFile(DIST / f"{stem}-py3-none-any.whl") as wheel,
        tarfile.open(DIST / f"{stem}.tar.gz") as source,
    ):
        if wheel.read("omnicaliber_worker/VERSION") != version.encode("ascii"):
            raise ValueError("wheel has a different worker version")
        for name in ("LICENSE", "NOTICE"):
            expected = (ROOT / name).read_bytes()
            member = source.extractfile(f"{stem}/{name}")
            if member is None or member.read() != expected:
                raise ValueError(f"sdist has a different {name}")
            if wheel.read(f"{stem}.dist-info/licenses/{name}") != expected:
                raise ValueError(f"wheel has a different {name}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tag", help="require this CLI release tag")
    build(parser.parse_args().tag)
