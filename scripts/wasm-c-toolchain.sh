# Source before building omnicaliber-core for wasm32-unknown-unknown.
#
# The linked tree-sitter grammars are C (ADR 0051). That target has no libc, so
# grammar sources need tree-sitter-language's libc headers, and the archiver
# must index wasm objects. Apple's ar silently omits them, leaving unresolved
# `env` imports, so an LLVM archiver is required.
# shellcheck shell=bash

# Debian and Ubuntu install LLVM tools with a version suffix, such as llvm-ar-18.
newest_versioned_llvm_ar() {
  local name
  name=$(compgen -c llvm-ar- | grep -E '^llvm-ar-[0-9]+$' | sort -t- -k3 -n | tail -n 1)
  [[ -n "$name" ]] && command -v "$name"
  return 0
}

wasm_c_toolchain() {
  if [[ -z "${CFLAGS_wasm32_unknown_unknown:-}" ]]; then
    local headers
    headers=$(cargo metadata --locked --format-version 1 | python3 -c '
import json, os, sys
packages = json.load(sys.stdin)["packages"]
paths = [os.path.dirname(p["manifest_path"]) for p in packages if p["name"] == "tree-sitter-language"]
if len(paths) != 1:
    sys.exit("expected exactly one tree-sitter-language package")
print(os.path.join(paths[0], "wasm", "include"))
') || return 1
    export CFLAGS_wasm32_unknown_unknown="-I${headers}"
  fi
  # cc-rs compiles wasm32 C with clang unless CC_wasm32_unknown_unknown is set.
  if ! command -v "${CC_wasm32_unknown_unknown:-clang}" >/dev/null; then
    echo "No C compiler for wasm32: install clang or set CC_wasm32_unknown_unknown." >&2
    return 1
  fi
  if [[ -z "${AR_wasm32_unknown_unknown:-}" ]]; then
    local candidate
    for candidate in \
      "$(command -v llvm-ar || true)" \
      "$(newest_versioned_llvm_ar)" \
      "$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | sed -n 's/^host: //p')/bin/llvm-ar" \
      "$(brew --prefix llvm 2>/dev/null || true)/bin/llvm-ar"; do
      if [[ -n "$candidate" && -x "$candidate" ]]; then
        export AR_wasm32_unknown_unknown="$candidate"
        return 0
      fi
    done
    echo "No llvm-ar found for wasm32 archives. Install LLVM, run 'rustup component add llvm-tools', or set AR_wasm32_unknown_unknown." >&2
    return 1
  fi
}

wasm_c_toolchain
