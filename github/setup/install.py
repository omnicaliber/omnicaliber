"""Install a verified release binary for subsequent GitHub Actions steps."""

import hashlib
import io
import os
import re
import tarfile
import tempfile
import urllib.request
import zipfile
from pathlib import Path

RELEASES = "https://github.com/omnicaliber/omnicaliber/releases"
TARGETS = {
    ("Linux", "X64"): "x86_64-unknown-linux-gnu",
    ("Linux", "ARM64"): "aarch64-unknown-linux-gnu",
    ("macOS", "ARM64"): "aarch64-apple-darwin",
    ("Windows", "X64"): "x86_64-pc-windows-msvc",
}


def download(version: str, filename: str) -> bytes:
    url = f"{RELEASES}/download/v{version}/{filename}"
    try:
        with urllib.request.urlopen(url, timeout=60) as response:  # noqa: S310
            return response.read()
    except OSError as error:
        raise SystemExit(
            f"Cannot download {url}: {error}. Check assets at {RELEASES}"
        ) from error


def install(version: str, system: str, arch: str) -> None:
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version):
        raise SystemExit("Set version to an exact CLI version such as 0.12.0")
    target = TARGETS.get((system, arch))
    if not target:
        supported = ", ".join(f"{s}/{a}" for s, a in TARGETS)
        raise SystemExit(f"Unsupported runner {system}/{arch}. Use one of {supported}")

    windows = system == "Windows"
    stem = f"omnicaliber-{version}-{target}"
    filename = stem + (".zip" if windows else ".tar.gz")
    sums = download(version, "SHA256SUMS").decode()
    matches = re.findall(
        rf"^([a-fA-F0-9]{{64}}) [ *]{re.escape(filename)}$", sums, re.M
    )
    if len(matches) != 1:
        raise SystemExit(f"Expected one checksum for {filename} in SHA256SUMS")
    data = download(version, filename)
    if hashlib.sha256(data).hexdigest() != matches[0].lower():
        raise SystemExit(f"Checksum mismatch for {filename}")

    binary = "omnicaliber.exe" if windows else "omnicaliber"
    member = f"{stem}/{binary}"
    if windows:
        with zipfile.ZipFile(io.BytesIO(data)) as archive:
            contents = archive.read(member)
    else:
        with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as bundle:
            entry = bundle.getmember(member)
            stream = bundle.extractfile(entry) if entry.isfile() else None
            if stream is None:
                raise SystemExit(f"Expected a regular file at {member}")
            contents = stream.read()

    directory = Path(
        tempfile.mkdtemp(prefix="omnicaliber-", dir=os.environ["RUNNER_TEMP"])
    )
    executable = directory / binary
    executable.write_bytes(contents)
    executable.chmod(0o755)
    with Path(os.environ["GITHUB_PATH"]).open("a", encoding="utf-8") as path:
        path.write(f"{directory}\n")


if __name__ == "__main__":
    install(
        os.environ["CLI_VERSION"], os.environ["RUNNER_OS"], os.environ["RUNNER_ARCH"]
    )
