"""GitHub Actions policy and transfer for OmniCaliber decision snapshots."""

import hashlib
import json
import os
import re
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path
from typing import Any
from urllib.parse import urlencode

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "scripts"))
import decision_snapshot as snap

Record = dict[str, Any]
MAX_ARCHIVE = snap.MAX_BYTES + 1024 * 1024
RUN_LIMIT = 10


def api(endpoint: str, *args: str) -> bytes:
    return subprocess.check_output(  # noqa: S603 - fixed gh api command
        ["gh", "api", "--hostname", "github.com", endpoint, *args],  # noqa: S607 - runner CLI
        env={
            "HOME": os.environ["HOME"],
            "PATH": os.environ["PATH"],
            "GH_TOKEN": os.environ["INPUT_TOKEN"],
        },
        timeout=30,
    )


def access(
    event: Record, kind: str, ref: str, public: bool, publish: bool
) -> tuple[bool, bool]:
    repo = event["repository"]
    if repo["fork"] or (not repo["private"] and not public):
        return False, False
    if kind == "pull_request":
        head = event["pull_request"]["head"]["repo"] or {}
        return head.get("id") == repo["id"], False
    if kind != "push" or not ref.startswith("refs/heads/") or event.get("deleted"):
        return False, False
    return True, publish and ref == "refs/heads/" + repo["default_branch"]


def trusted_push(run: Record, branch: str) -> bool:
    """REST gives tags and branches the same short name. Verify the full ref."""
    query = """
        query($suite: ID!, $sha: String!) {
          node(id: $suite) {
            ... on CheckSuite {
              branch { prefix name compare(headRef: $sha) { status } }
            }
          }
        }
    """
    response = json.loads(
        api(
            "graphql",
            "-f",
            f"query={query}",
            "-f",
            f"suite={run['check_suite_node_id']}",
            "-f",
            f"sha={run['head_sha']}",
        )
    )
    ref = response["data"]["node"]["branch"]
    # Compare the producer commit against the current branch tip.
    return bool(
        ref
        and ref["prefix"] == "refs/heads/"
        and ref["name"] == branch
        and ref["compare"]
        and ref["compare"]["status"] in ("BEHIND", "IDENTICAL")
    )


def latest(repo: Record, workflow: str, name: str) -> Record | None:
    base = f"repos/{repo['full_name']}/actions"
    branch = repo["default_branch"]
    query = urlencode(
        {"branch": branch, "event": "push", "status": "success", "per_page": RUN_LIMIT}
    )
    current = json.loads(api(f"{base}/runs/{os.environ['GITHUB_RUN_ID']}"))
    workflow_id = current["workflow_id"]
    runs = json.loads(api(f"{base}/workflows/{workflow_id}/runs?{query}"))[
        "workflow_runs"
    ]
    for run in sorted(runs, key=lambda r: r["run_number"], reverse=True):
        if not (
            run["event"] == "push"
            and run["conclusion"] == "success"
            and run["head_repository"]["id"] == repo["id"]
            and run["repository"]["id"] == repo["id"]
            and run["head_branch"] == branch
            and run["path"] == f".github/workflows/{workflow}"
        ):
            continue
        result = json.loads(api(f"{base}/runs/{run['id']}/artifacts?name={name}"))
        matches = [
            a for a in result["artifacts"] if a["name"] == name and not a["expired"]
        ]
        if matches and trusted_push(run, branch):
            snap.require(len(matches) == 1, "ambiguous snapshot")
            return matches[0]
    return None


def unpack(archive: Path, artifact: Record) -> tuple[Path, str]:
    snap.require(archive.stat().st_size <= MAX_ARCHIVE, "oversized archive")
    with archive.open("rb") as stream:
        sha = hashlib.file_digest(stream, "sha256").hexdigest()
    snap.require(
        artifact["digest"] == "sha256:" + sha, "GitHub archive digest mismatch"
    )
    with zipfile.ZipFile(archive) as bundle:
        snap.require(len(bundle.infolist()) == 1, "unexpected archive contents")
        entry = bundle.infolist()[0]
        snap.require(
            entry.file_size <= snap.MAX_BYTES
            and re.fullmatch(r"[a-f0-9]{64}\.jsonl", entry.filename) is not None,
            "invalid snapshot member",
        )
        snapshot = archive.with_name("restored.jsonl")
        snapshot.write_bytes(bundle.read(entry))
        return snapshot, entry.filename.removesuffix(".jsonl")


def emit(channel: str, key: str, value: str) -> None:
    snap.require(not any(c in value for c in "\r\n\0"), "invalid workflow value")
    with Path(os.environ["GITHUB_" + channel]).open("a", encoding="utf-8") as output:
        output.write(f"{key}={value}\n")


def flag(name: str) -> bool:
    value = os.environ["INPUT_" + name].lower()
    snap.require(value in ("true", "false"), "expected a boolean action input")
    return value == "true"


def setup() -> None:
    env = os.environ
    event = json.loads(Path(env["GITHUB_EVENT_PATH"]).read_bytes())
    read, publish = access(
        event,
        env["GITHUB_EVENT_NAME"],
        env["GITHUB_REF"],
        flag("ALLOW-PUBLIC"),
        flag("PUBLISH"),
    )
    if not read:
        sys.stdout.write(
            "Decision snapshot sharing disabled for this event or repository.\n"
        )
        emit("OUTPUT", "cache-hit", "false")
        return
    repo = event["repository"]
    snap.require(
        env["GITHUB_SERVER_URL"] == "https://github.com"
        and env["GITHUB_REPOSITORY"] == repo["full_name"],
        "unsupported repository",
    )
    namespace = env["INPUT_NAMESPACE"]
    snap.require(
        bool(namespace.strip()) and not any(c in namespace for c in "\r\n\0"),
        "invalid namespace",
    )
    workflow = env["GITHUB_WORKFLOW_REF"].split("@", 1)[0].split("/")[-1]
    snap.require(
        re.fullmatch(r"[\w.-]+\.ya?ml", workflow) is not None, "invalid workflow path"
    )
    scope = f"{repo['id']}/{workflow}/{env['GITHUB_JOB']}"
    name = "omnicaliber-1-" + snap.digest(json.dumps([scope, namespace]))
    root = Path(tempfile.mkdtemp(dir=env["RUNNER_TEMP"]))
    cache = root / "cache"
    artifact = latest(repo, workflow, name)
    if artifact:
        snap.require(
            0 < artifact["size_in_bytes"] <= MAX_ARCHIVE, "invalid archive size"
        )
        archive = root / "snapshot.zip"
        archive.write_bytes(
            api(f"repos/{repo['full_name']}/actions/artifacts/{artifact['id']}/zip")
        )
        snapshot, sha = unpack(archive, artifact)
        try:
            result = snap.restore(snapshot, cache, scope, namespace, sha, ttl=snap.YEAR)
        except snap.EmptySnapshot:
            artifact = None
            sys.stdout.write("All decisions expired. Starting cold.\n")
        else:
            sys.stdout.write(f"Restored {result['restored']} decisions.\n")
    else:
        sys.stdout.write(
            f"No snapshot in the last {RUN_LIMIT} successful pushes. Starting cold.\n"
        )
    emit("ENV", "OMNICALIBER_CACHE_DIR", str(cache))
    emit("ENV", "OMNICALIBER_CACHE_NAMESPACE", namespace)
    emit("OUTPUT", "cache-dir", str(cache))
    emit("OUTPUT", "cache-hit", "true" if artifact else "false")
    if publish:
        for key, value in (
            ("SCOPE", scope),
            ("NAME", name),
            ("NAMESPACE", namespace),
            ("PUBLISHER", str(root)),
        ):
            emit("STATE", key, value)


def export() -> None:
    root = Path(os.environ["STATE_PUBLISHER"])
    cache = root / "cache"
    if not (cache / snap.DATABASE).exists():
        return
    target = root / "new.jsonl"
    try:
        result = snap.capture(
            cache, target, os.environ["STATE_SCOPE"], os.environ["STATE_NAMESPACE"]
        )
    except snap.EmptySnapshot:
        return
    sys.stdout.write(str(target.rename(root / (result["sha256"] + ".jsonl"))))


if __name__ == "__main__":
    try:
        if sys.argv[1] == "setup":
            setup()
        elif sys.argv[1] == "export":
            export()
        else:
            raise ValueError("unexpected action phase")
    except Exception as error:
        sys.exit(
            f"Decision cache action failed ({type(error).__name__}): {error}"
            if type(error) is ValueError
            else f"Decision cache action failed ({type(error).__name__})"
        )
