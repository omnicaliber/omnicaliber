"""Package the debug component for local tests with the OmniCaliber CLI."""

import hashlib
import json
import tomllib
from pathlib import Path

package = tomllib.loads(Path("Cargo.toml").read_text())["package"]
component = Path("target/wasm32-wasip2/debug/guest.wasm").read_bytes()
manifest = {
    "id": package["name"],
    "version": package["version"],
    "world": "omnicaliber:plugin/worker@1.0.0",
    "protocol": 2,
    "sha256": hashlib.sha256(component).hexdigest(),
    "limits": {"memory_mib": 64, "fuel": 50000000, "deadline_ms": 5000},
    "exports": [{"name": "no-todo", "role": "prose-rule", "options": {}}],
}
dist = Path("target/dist")
dist.mkdir(exist_ok=True)
(dist / "guest.wasm").write_bytes(component)
(dist / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
