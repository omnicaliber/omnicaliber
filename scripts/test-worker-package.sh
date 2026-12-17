#!/usr/bin/env bash
# Exercise only installed packages, with the same CLI that users download.
set -euo pipefail
cd "$(dirname "$0")/.."
root=$PWD
cli=$(realpath "${1:-target/debug/omnicaliber}")
version=$("$cli" --version)
[[ $version == 'omnicaliber '* ]]
version=${version#omnicaliber }
version=${version/-rc./rc}
dist=$root/dist/worker
package="omnicaliber-worker==$version"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
unset PYTHONPATH VIRTUAL_ENV
export PYTHONNOUSERSITE=1
base_path=$PATH
cp -R examples/docs/python-worker "$tmp/document"
cp -R examples/file-sets "$tmp/sets"
cd "$tmp"

check_document() (
  cd document
  status=0
  "$cli" check --config policy.json notes.md > actual.txt || status=$?
  test "$status" = 1
  diff -u output.txt actual.txt
)

# Install both formats independently. An sdist install must actually rebuild.
for file in "$dist/omnicaliber_worker-$version"{-py3-none-any.whl,.tar.gz}; do
  (
    uv venv --seed --python 3.14 env
    export PATH="$tmp/env/bin:$base_path"
    (
      export PATH="$tmp/env/bin"
      if command -v cargo || command -v rustc; then exit 1; fi
      python -m pip install --no-cache-dir "$file"
    )
    python -I - "$version" <<'PY'
import sys
from importlib.metadata import distribution
from importlib.util import find_spec
from omnicaliber_worker import DocumentRule, FileSetRule, Worker

worker = distribution("omnicaliber-worker")
assert worker.version == sys.argv[1]
assert len(worker.requires or []) == 1
assert "extra ==" in worker.requires[0] and "msgpack" in worker.requires[0]
assert find_spec("omnicaliber") is None and find_spec("msgpack") is None
PY
    check_document
    (cd sets && "$cli" plugin test-suite rules.cases.json)
    python -m pip install --find-links "$dist" "omnicaliber-worker[msgpack]==$version"
    if [[ $file == *.whl ]]; then
      python -m pip download --only-binary=:all: -d wheels "${file}[msgpack]"
    fi
    cp document/project-msgpack.json document/project.json
    check_document
    cp "$root/examples/docs/python-worker/project.json" document/
    rm -rf env
  )
done

# Resolve the documented pins against the candidate wheel before it is on PyPI.
export UV_FIND_LINKS="$tmp/wheels" UV_NO_INDEX=1 UV_PYTHON=3.14
uv init --bare --python 3.14
uv add "$package"
PATH="$tmp/.venv/bin:$base_path" check_document
check_script() {
  {
    printf '# /// script\n# requires-python = ">=3.14"\n# dependencies = ["%s"]\n# ///\n' "$1"
    cat "$root/examples/docs/python-worker/no_todo.py"
  } > document/no_todo.py
  jq '.command = ["uv", "run", "--script", "./no_todo.py"]' \
    "$root/examples/docs/python-worker/$2" > document/project.json
  check_document
}
check_script "$package" project.json
check_script "omnicaliber-worker[msgpack]==$version" project-msgpack.json
