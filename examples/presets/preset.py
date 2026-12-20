"""Bundle and review documentation policies. Run with Python 3.11+ and a trusted CLI."""

import argparse
import difflib
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path
from tempfile import NamedTemporaryFile, TemporaryDirectory

LOCK = Path("preset.lock.json")
PLUGIN = "omnicaliber.plugins.lock"
SAFE = {
    "omnicaliber/heading-increment",
    "omnicaliber/no-em-dash",
    "omnicaliber/em-dash-frequency",
}
COMPONENT = "notes-phrases/avoid"


def encode(value: object) -> str:
    return json.dumps(value, sort_keys=True, indent=2, allow_nan=False) + "\n"


def unique(items: list) -> dict:
    result = dict(items)
    if len(items) != len(result):
        raise ValueError("duplicate JSON key")
    return result


def read(path: Path) -> str:
    with path.open("rb") as stream:
        data = stream.read(1048577)
    if len(data) > 1048576:
        raise ValueError(f"{path} exceeds 1 MiB")
    return data.decode()


def fields(value: dict, allowed: str) -> None:
    if not isinstance(value, dict) or value.keys() - set(allowed.split()):
        raise ValueError(f"expected only {allowed}, got {encode(value)}")


def ordered(layers: list, errors: list[str]) -> list:
    index = {}
    for layer in layers:
        fields(
            layer,
            "id author source description engine extends component rules overrides",
        )
        key = layer["id"]
        if not re.fullmatch(r"[\w.-]+@[1-9][0-9]*", key, re.ASCII):
            raise ValueError(f"invalid preset ID {key!r}")
        for name in ("author", "source", "description"):
            if not isinstance(layer[name], str) or not layer[name].strip():
                raise ValueError(f"{key} needs {name}")
        if key in index and encode(index[key]) != encode(layer):
            raise ValueError(f"conflicting definitions for {key}")
        index[key] = layer

    pending: set[str] = set()
    seen: dict[str, str] = {}
    result = []

    def visit(key: str) -> None:
        name = key.split("@")[0]
        if key in pending:
            raise ValueError(f"cycle at {key}")
        if name in seen:
            if seen[name] != key:
                raise ValueError(f"conflicting versions of {name}")
            return
        if key not in index:
            errors.append(f"missing dependency {key}")
            return
        pending.add(key)
        layer = index[key]
        deps = layer.get("extends", [])
        if not isinstance(deps, list):
            raise ValueError("extends must be an array")
        for dep in deps:
            visit(dep)
        pending.remove(key)
        if name in seen:
            raise ValueError(f"conflicting versions of {name}")
        result.append(layer)
        seen[name] = key

    if not layers:
        raise ValueError("empty bundle")
    for layer in layers:
        visit(layer["id"])
    return result


def validate(rule: str, settings: dict) -> None:
    fields(settings, "enabled severity options")
    if type(settings.get("enabled", True)) is not bool:
        raise ValueError("expected boolean enabled")
    if settings.get("severity", "info") not in ("info", "warning", "error"):
        raise ValueError("unknown severity")
    if "options" in settings:
        options = settings["options"]
        if rule != "omnicaliber/em-dash-frequency":
            raise ValueError(f"no options supported for {rule}")
        fields(options, "max_per_1000_words")
        if type(options["max_per_1000_words"]) not in (int, float):
            raise ValueError("expected numeric maximum")


def compose(layers: list) -> tuple[dict, dict, list, dict | None]:
    rules: dict = {}
    owners: dict = {}
    overrides = []
    sources = []
    errors = []
    component = None
    for layer in layers:
        key = layer["id"]
        if layer["engine"] != "0.12.0":
            errors.append(f"{key}: incompatible engine")
            continue
        if "component" in layer:
            request = layer["component"]
            fields(request, "repository tag version rule input")
            if (
                request["rule"] != COMPONENT
                or request["input"] != "decoded prose and snapshot"
                or not all(
                    isinstance(request[k], str) and request[k]
                    for k in ("repository", "tag", "version")
                )
                or (component and request != component)
            ):
                raise ValueError("unsupported or conflicting component")
            component = request
        for rule, settings in layer["rules"].items():
            if rule not in SAFE:
                errors.append(f"{key}: unavailable {rule}")
                continue
            validate(rule, settings)
            rules.setdefault(rule, {"enabled": True}).update(settings)
            origin = owners.setdefault(rule, {"enabled": key})
            origin.update(dict.fromkeys(settings, key))
        if not isinstance(layer.get("overrides", []), list):
            raise ValueError("overrides must be an array")
        for entry in layer.get("overrides", []):
            fields(entry, "files exclude rules")
            scoped = {}
            for rule, settings in entry["rules"].items():
                if rule not in SAFE:
                    errors.append(f"{key}: unavailable {rule}")
                    continue
                validate(rule, settings)
                scoped[rule] = settings
            sources.append(key)
            overrides.append({**entry, "rules": scoped})
    return (
        {"rules": rules, "overrides": overrides},
        {"base": owners, "overrides": sources},
        errors,
        component,
    )


def check_host_paths() -> None:
    """The CLI checks its isolated lock directory. Also protect the consumer root."""
    value = os.environ.get("OMNICALIBER_PLUGIN_POLICY")
    if value is None:
        return

    def external(path: Path) -> None:
        root = Path.cwd()
        if (
            not path.is_absolute()
            or path.is_relative_to(root)
            or path.resolve().is_relative_to(root)
        ):
            raise ValueError("host trust paths must be outside the checkout")

    policy = Path(value)
    external(policy)
    settings = json.loads(read(policy), object_pairs_hook=unique)
    external(Path(settings["cache"]))
    if settings.get("trusted_root") is not None:
        external(Path(settings["trusted_root"]))


def invoke(directory: Path, *args: str, quiet: bool = False) -> int:
    cli = shutil.which("omnicaliber")
    if not cli:
        raise ValueError("put the trusted omnicaliber binary on PATH")
    result = subprocess.run(  # noqa: S603 - trusted CLI, fixed argument structure
        [Path(cli).resolve(), *args],
        cwd=directory,
        stdout=subprocess.DEVNULL if quiet else None,
        timeout=300,
        check=False,
    )
    return result.returncode if result.returncode in (0, 1) else 2


def install(directory: Path, request: dict, raw: str) -> None:
    lock = json.loads(raw, object_pairs_hook=unique)
    source, manifest = lock["source"], lock["manifest"]
    if (
        any(source[k] != request[k] for k in ("repository", "tag"))
        or manifest["version"] != request["version"]
        or manifest["id"] != "notes-phrases"
        or lock["approved"] != ["avoid"]
        or not any(
            e["role"] == "prose-rule" and e["name"] == "avoid"
            for e in manifest["exports"]
        )
    ):
        raise ValueError("plugin lock differs from the requested release or grants")
    (directory / PLUGIN).write_bytes(raw.encode())


def run(args: argparse.Namespace) -> int:
    snapshot: dict
    if args.action == "check":
        if args.bundles or args.plugin_lock or args.approve:
            raise ValueError("check reads only the approved snapshot")
        snapshot = json.loads(read(LOCK), object_pairs_hook=unique)
        fields(snapshot, "layers plugin")
    else:
        layers = []
        for path in args.bundles:
            bundle = json.loads(read(path), object_pairs_hook=unique)
            if not isinstance(bundle, list):
                raise ValueError("expected an array of presets")
            layers.extend(bundle)
        snapshot = {
            "layers": layers,
            "plugin": read(args.plugin_lock) if args.plugin_lock else None,
        }
    missing: list[str] = []
    layers = ordered(snapshot["layers"], missing)
    snapshot["layers"] = layers
    config, origins, errors, request = compose(layers)
    errors.extend(missing)
    packing = args.action == "pack"
    if packing and (errors or args.plugin_lock):
        raise ValueError(errors or "never publish an approval")
    data = encode(snapshot)
    if len(data.encode()) > 1048576:
        raise ValueError("snapshot exceeds 1 MiB")
    digest = hashlib.sha256(data.encode()).hexdigest()
    if args.action == "inspect":
        old = read(LOCK) if LOCK.exists() else ""
        sys.stdout.writelines(
            difflib.unified_diff(
                old.splitlines(True), data.splitlines(True), "approved", "candidate"
            )
        )
        sys.stdout.write(
            encode({"sha256": digest, "origins": origins, "config": config})
        )
        sys.stdout.flush()
    elif args.action == "check":
        if args.pin != digest:
            raise ValueError("snapshot differs from --pin")
    elif args.action == "adopt" and args.approve != digest:
        raise ValueError("inspect first and supply the exact --approve digest")
    if args.action in ("try", "check") and not args.file:
        raise ValueError("supply --file")
    check_host_paths()
    paths = [str(p.absolute()) for p in args.file]
    with (
        TemporaryDirectory() as temp,
        NamedTemporaryFile(dir=".", suffix=".json", mode="w") as output,
    ):
        directory = Path(temp)
        if request and not packing:
            if not snapshot["plugin"] or args.action == "try":
                errors.append("component unavailable in data-only mode")
            else:
                try:
                    install(directory, request, snapshot["plugin"])
                except (ValueError, KeyError, TypeError) as exc:
                    errors.append(str(exc))
                else:
                    if invoke(directory, "plugin", "inspect"):
                        errors.append("plugin verification failed")
                        # Keep the pin so core can report cache failures.
        elif snapshot["plugin"] is not None:
            raise ValueError("unexpected plugin lock")
        for error in errors:
            sys.stderr.write(f"{error!r}\n")
        output.write(encode(config))
        output.flush()
        if args.action in ("pack", "inspect", "adopt"):
            status = invoke(
                directory,
                "describe",
                "--output-format",
                "json",
                "--config",
                output.name,
                "--",
                *paths,
                quiet=packing,
            )
        else:
            status = invoke(
                directory,
                "check",
                "--no-env-file",
                "--sandbox-only",
                "--config",
                output.name,
                "--",
                *paths,
            )
    if errors or status:
        return 2 if errors else status
    if packing:
        sys.stdout.write(encode(layers))
    elif args.action == "adopt":
        with NamedTemporaryFile(dir=".", delete=False) as staged:
            staged.write(data.encode())
        Path(staged.name).replace(LOCK)
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["pack", "inspect", "try", "adopt", "check"])
    parser.add_argument("bundles", type=Path, nargs="*")
    parser.add_argument("--file", type=Path, action="append", default=[])
    parser.add_argument("--plugin-lock", type=Path)
    parser.add_argument("--approve")
    parser.add_argument("--pin")
    try:
        return run(parser.parse_args())
    except (
        ValueError,
        KeyError,
        TypeError,
        AttributeError,
        RecursionError,
        OSError,
        subprocess.TimeoutExpired,
    ) as exc:
        sys.stderr.write(f"preset: {exc!r}\n")
        return 2


if __name__ == "__main__":
    sys.exit(main())
