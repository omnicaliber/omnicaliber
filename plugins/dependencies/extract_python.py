"""Resolve imports from host captures; never import the inspected packages."""

import ast
import importlib
import importlib.metadata
import json
import sys
import tempfile
from pathlib import Path

import grimp


def module_name(path: str) -> str:
    parts = path.removesuffix(".py").split("/")
    if parts[-1] == "__init__":
        parts.pop()
    if not parts or any(not part.isidentifier() for part in parts):
        raise ValueError(f"unsupported Python module path: {path}")
    return ".".join(parts)


def imports(tree: ast.AST) -> list[tuple[ast.Import | ast.ImportFrom, str]]:
    result: list[tuple[ast.Import | ast.ImportFrom, str]] = []
    guards: set[str] = set()
    typing_names: set[str] = set()
    for node in ast.walk(tree):
        if isinstance(node, ast.ImportFrom) and node.module == "typing":
            guards.update(
                a.asname or a.name for a in node.names if a.name == "TYPE_CHECKING"
            )
        if isinstance(node, ast.Import):
            typing_names.update(
                a.asname or a.name for a in node.names if a.name == "typing"
            )

    # Rebound or shadowed guards cannot establish a type-only dependency.
    rebound = {
        node.id
        for node in ast.walk(tree)
        if isinstance(node, ast.Name) and isinstance(node.ctx, (ast.Store, ast.Del))
    }
    rebound.update(node.arg for node in ast.walk(tree) if isinstance(node, ast.arg))
    for node in ast.walk(tree):
        if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
            rebound.add(node.name)
        elif isinstance(node, (ast.MatchAs, ast.MatchStar, ast.ExceptHandler)):
            if node.name:
                rebound.add(node.name)
        elif isinstance(node, ast.MatchMapping):
            if node.rest:
                rebound.add(node.rest)
        elif isinstance(node, ast.ImportFrom):
            rebound.update(
                alias.asname or alias.name
                for alias in node.names
                if node.module != "typing" or alias.name != "TYPE_CHECKING"
            )
        elif isinstance(node, ast.Import):
            rebound.update(
                alias.asname or alias.name.split(".")[0]
                for alias in node.names
                if alias.name != "typing"
            )
        elif (
            isinstance(node, ast.Attribute)
            and isinstance(node.ctx, ast.Store)
            and isinstance(node.value, ast.Name)
            and node.attr == "TYPE_CHECKING"
        ):
            rebound.add(node.value.id)
    guards.difference_update(rebound)
    typing_names.difference_update(rebound)

    def visit(node: ast.AST, kind: str) -> None:
        if isinstance(node, (ast.Import, ast.ImportFrom)):
            result.append((node, kind))
        if isinstance(node, ast.If):
            test = node.test
            guarded = (isinstance(test, ast.Name) and test.id in guards) or (
                isinstance(test, ast.Attribute)
                and isinstance(test.value, ast.Name)
                and test.value.id in typing_names
                and test.attr == "TYPE_CHECKING"
            )
            for child in node.body:
                visit(child, "type-only" if guarded else kind)
            for child in node.orelse:
                visit(child, kind)
        else:
            for child in ast.iter_child_nodes(node):
                visit(child, kind)

    visit(tree, "runtime")
    return result


def static_exports(tree: ast.Module) -> dict[str, int]:
    """Unconditional bindings distinguish symbols from uncaptured submodules."""
    names: dict[str, int] = {}
    for node in tree.body:
        if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
            names[node.name] = node.lineno
        elif isinstance(node, ast.Import):
            names.update(
                (alias.asname or alias.name.split(".")[0], node.lineno)
                for alias in node.names
            )
        elif isinstance(node, (ast.Assign, ast.AnnAssign)):
            if isinstance(node, ast.AnnAssign) and node.value is None:
                continue
            targets = node.targets if isinstance(node, ast.Assign) else [node.target]
            names.update(
                (target.id, node.lineno)
                for root in targets
                for target in ast.walk(root)
                if isinstance(target, ast.Name) and isinstance(target.ctx, ast.Store)
            )
    # Later deletion or conditional rebinding can make a module attribute absent.
    for node in ast.walk(tree):
        if isinstance(node, ast.Name) and isinstance(node.ctx, ast.Del):
            names.pop(node.id, None)
    return names


def extract(request: dict) -> dict:
    files = request["files"]
    terminals = set(request["terminals"])
    nodes: dict[str, dict] = {}
    parsed: dict[str, list] = {}
    exports: dict[str, dict[str, int]] = {}
    outcomes: list[dict] = []
    edges: list[dict] = []

    def issue(target: str, reason: str) -> None:
        outcomes.append({"target": target, "status": "inconclusive", "reason": reason})

    for path, capture in files.items():
        if not path.endswith(".py"):
            raise ValueError("Grimp adapter accepts only .py captures")
        module = module_name(path)
        if module in nodes:
            raise ValueError(f"duplicate Python module: {module}")
        nodes[module] = {"id": module, "file": path, "kind": "module"}
        try:
            tree = ast.parse(capture["source"], filename=path)
        except SyntaxError as error:
            issue(module, f"Python parse failure: {error}")
            parsed[path] = []
            continue
        parsed[path] = imports(tree)
        exports[module] = static_exports(tree)
        for node in ast.walk(tree):
            if isinstance(node, ast.Name) and node.id == "__import__":
                issue(module, "dynamic import reference requires runtime analysis")
            if isinstance(node, ast.Call):
                function = node.func
                if (
                    isinstance(function, ast.Name)
                    and function.id in {"__import__", "eval", "exec"}
                ) or (
                    isinstance(function, ast.Attribute)
                    and function.attr
                    in {"import_module", "load_module", "exec_module", "CDLL", "PyDLL"}
                ):
                    issue(
                        module,
                        f"dynamic loader on line {node.lineno} needs runtime analysis",
                    )
            if isinstance(node, (ast.Import, ast.ImportFrom)):
                names = (
                    [a.name for a in node.names]
                    if isinstance(node, ast.Import)
                    else [node.module or ""]
                )
                if any(name.split(".")[0] in {"importlib", "ctypes"} for name in names):
                    issue(
                        module,
                        (
                            "dynamic loading API requires explicit runtime"
                            " connection analysis"
                        ),
                    )
                if any(a.name == "*" for a in node.names):
                    issue(module, "star import requires symbol/export resolution")

    packages = sorted({module.split(".")[0] for module in nodes})
    with tempfile.TemporaryDirectory(prefix="omnicaliber-grimp-") as directory:
        root = Path(directory)
        for path, capture in files.items():
            destination = root / path
            destination.parent.mkdir(parents=True, exist_ok=True)
            # Grimp can still resolve siblings when one captured module failed parsing.
            valid = not any(
                o["target"] == module_name(path) and "parse failure" in o["reason"]
                for o in outcomes
            )
            destination.write_text(capture["source"] if valid else "", encoding="utf-8")
        for package in packages:
            if f"{package}/__init__.py" not in files:
                raise ValueError(
                    f"regular package initializer required: {package}/__init__.py"
                )
        sys.path.insert(0, directory)
        importlib.invalidate_caches()
        try:
            graph = grimp.build_graph(
                *packages, include_external_packages=True, cache_dir=None
            )
        finally:
            sys.path.remove(directory)
            importlib.invalidate_caches()
        for module, node in list(nodes.items()):
            path = node["file"]
            source = files[path]["source"]
            offsets = [0]
            for line in source.splitlines(keepends=True):
                offsets.append(offsets[-1] + len(line.encode("utf-8")))
            by_line = {}
            for item, kind in parsed[path]:
                by_line.setdefault(item.lineno, []).append((item, kind))
            accounted: set[int] = set()
            for target in sorted(graph.find_modules_directly_imported_by(module)):
                if target not in nodes:
                    kind = (
                        "stdlib"
                        if target.split(".")[0] in sys.stdlib_module_names
                        else "terminal"
                        if target in terminals
                        else "unresolved"
                    )
                    nodes[target] = {"id": target, "kind": kind}
                for detail in graph.get_import_details(
                    importer=module, imported=target
                ):
                    line = detail["line_number"]
                    if line not in by_line:
                        issue(
                            module, f"import at line {line} lacks original AST evidence"
                        )
                        continue
                    statements = by_line[line]
                    kind = (
                        "runtime"
                        if any(kind == "runtime" for _, kind in statements)
                        else "type-only"
                    )
                    accounted.add(line)
                    span = {
                        "start": min(
                            offsets[item.lineno - 1] + item.col_offset
                            for item, _ in statements
                        ),
                        "end": max(
                            offsets[item.end_lineno - 1] + item.end_col_offset
                            for item, _ in statements
                        ),
                    }
                    targets = [target]
                    # Submodule imports initialize captured parent packages.
                    parts = target.split(".")
                    targets.extend(
                        ".".join(parts[:index])
                        for index in range(1, len(parts))
                        if ".".join(parts[:index]) in nodes
                    )
                    edges.extend(
                        {
                            "source": module,
                            "target": destination,
                            "file": path,
                            "span": span,
                            "kind": kind,
                        }
                        for destination in dict.fromkeys(targets)
                    )
            for statement, _kind in parsed[path]:
                if statement.lineno not in accounted:
                    issue(
                        module,
                        f"import on line {statement.lineno} is absent from Grimp",
                    )
                if isinstance(statement, ast.ImportFrom):
                    package = (
                        module
                        if path.endswith("/__init__.py")
                        else module.rpartition(".")[0]
                    )
                    if statement.level:
                        parents = package.split(".")
                        base = ".".join(parents[: len(parents) - statement.level + 1])
                        base = ".".join(filter(None, [base, statement.module]))
                    else:
                        base = statement.module or ""
                    if base.split(".")[0] in packages:
                        if base not in nodes:
                            issue(module, f"uncaptured local module: {base}")
                        else:
                            for alias in statement.names:
                                target = f"{base}.{alias.name}"
                                defined = exports.get(base, {}).get(alias.name)
                                known = defined is not None and (
                                    base != module or defined < statement.lineno
                                )
                                if (
                                    alias.name != "*"
                                    and target not in nodes
                                    and not known
                                ):
                                    issue(module, f"unresolved local import: {target}")
    return {
        "request_identity": request["request_identity"],
        "producer": (
            f"grimp/{importlib.metadata.version('grimp')};"
            f"python/{sys.version_info.major}.{sys.version_info.minor}"
        ),
        "scanned": sorted(files),
        "nodes": list(nodes.values()),
        "imports": edges,
        "outcomes": outcomes,
    }


def main() -> None:
    for line in sys.stdin:
        request = json.loads(line)
        response = {
            "protocol": 2,
            "request": request["request"],
            "export": request["export"],
            "id": "grimp",
            "version": "1.0.0",
        }
        try:
            if request["operation"] != "extract-dependencies@1":
                raise ValueError("unsupported dependency operation")
            response["result"] = extract(request)
        except Exception as error:
            response["error"] = str(error)
        sys.stdout.write(json.dumps(response) + "\n")
        sys.stdout.flush()


if __name__ == "__main__":
    main()
